//! Safety check of a finished show, independent of how it was made.
//!
//! Every limit in [`Limits`] is a hard limit: breaking one is an `error`
//! and blocks authorization. Positions are sampled at `show.rate`; between
//! two samples the path may bow away from the straight chord by at most
//! `a * dt^2 / 8` (a = peak acceleration), so distances are checked against
//! the limit plus twice that bound. Close pairs are found with a spatial
//! hash, so the check stays linear in the number of drones.

use super::bake::Show;
use crate::model::V3;
use show_core::grid::Grid;
use rayon::prelude::*;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub kind: &'static str,
    /// `error` blocks authorization; `warning` is advice only.
    pub severity: &'static str,
    pub message: String,
    pub start: f64,
    pub end: f64,
    /// Waktu saat pelanggaran terparah.
    pub at: f64,
    pub worst: f64,
    pub limit: f64,
    pub drones: Vec<usize>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Series {
    pub t: Vec<f64>,
    pub distance: Vec<Option<f64>>,
    pub altitude: Vec<f64>,
    pub speed_xy: Vec<f64>,
    pub speed_z: Vec<f64>,
    pub acceleration: Vec<f64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub safe: bool,
    pub issues: Vec<Issue>,
    pub series: Series,
    pub min_distance: Option<f64>,
    pub max_altitude: f64,
    pub max_speed_xy: f64,
    pub max_speed_z: f64,
    pub max_acceleration: f64,
    /// Largest rate of change of acceleration, m/s³. ArduCopter's position
    /// controller is jerk-limited (PSC_*_JERK); below this it falls behind.
    pub max_jerk: f64,
    pub max_radius: f64,
    /// Samples per second used for this check.
    pub checked_rate: f64,
    /// Extra distance added between samples (interpolation bound), metres.
    pub interp_margin: f64,
    /// Distances above this were not measured exactly (reported as "more than").
    pub search_radius: f64,
}

#[derive(Clone, Copy, Default)]
struct Peak {
    v: f64,
    who: usize,
}
impl Peak {
    fn max(&mut self, v: f64, who: usize) {
        if v > self.v {
            *self = Peak { v, who };
        }
    }
}

#[derive(Clone, Copy)]
struct Frame {
    near: Option<(f64, usize, usize)>,
    alt: Peak,
    low: Option<Peak>,
    xy: Peak,
    up: Peak,
    down: Peak,
    acc: Peak,
    jerk: Peak,
    rad: Peak,
}

/// Closest approach of every pair along the straight chords from `a` to
/// `b`, among pairs that could come within `radius`. Pairs where both drones
/// stay on the ground are ignored.
fn closest_moving(a: &[V3], b: &[V3], radius: f64) -> Option<(f64, usize, usize)> {
    let step = a.iter().zip(b).map(|(p, q)| super::dist2(p, q).sqrt()).fold(0.0, f64::max);
    // A pair closer than `radius` somewhere on the chord is closer than
    // `radius + 2 * step` at its start.
    let reach = radius + 2.0 * step;
    let grid = Grid::new(reach, a);
    let mut best: Option<(f64, usize, usize)> = None;
    grid.pairs(a, reach, |i, j, _| {
        if a[i][2].max(b[i][2]) < 1.0 && a[j][2].max(b[j][2]) < 1.0 {
            return;
        }
        let r: V3 = std::array::from_fn(|c| a[j][c] - a[i][c]);
        let v: V3 = std::array::from_fn(|c| b[j][c] - b[i][c] - r[c]);
        let vv: f64 = v.iter().map(|x| x * x).sum();
        let rv: f64 = r.iter().zip(&v).map(|(x, y)| x * y).sum();
        let s = if vv > 1e-12 { (-rv / vv).clamp(0.0, 1.0) } else { 0.0 };
        let d = (0..3).map(|c| (r[c] + v[c] * s).powi(2)).sum::<f64>().sqrt();
        if d < radius && best.is_none_or(|q| d < q.0) {
            best = Some((d, i, j));
        }
    });
    best
}

fn row(show: &Show, f: usize) -> Vec<V3> {
    let t = f as f64 / show.rate;
    (0..show.n).map(|i| show.sample(t, i)).collect()
}

/// Scans frames `range`, keeping three rows of positions in flight so each
/// position is evaluated once.
fn scan(show: &Show, range: std::ops::Range<usize>, radius: f64) -> Vec<Frame> {
    let last = show.frames() - 1;
    let mut pp = row(show, range.start.saturating_sub(2));
    let mut prev = row(show, range.start.saturating_sub(1));
    let mut p = row(show, range.start);
    let mut out = Vec::with_capacity(range.len());
    for f in range {
        let q = row(show, (f + 1).min(last));
        let t = f as f64 / show.rate;
        let flying = show.segment_at(t).is_none_or(|s| !matches!(s.kind, "takeoff" | "landing"));
        let mut r = Frame {
            near: closest_moving(&p, &q, radius),
            alt: Peak { v: f64::NEG_INFINITY, who: 0 },
            low: None,
            xy: Peak::default(),
            up: Peak::default(),
            down: Peak::default(),
            acc: Peak::default(),
            jerk: Peak::default(),
            rad: Peak::default(),
        };
        for i in 0..show.n {
            r.alt.max(p[i][2], i);
            r.rad.max(p[i][0].hypot(p[i][1]), i);
            if flying && r.low.is_none_or(|l| p[i][2] < l.v) {
                r.low = Some(Peak { v: p[i][2], who: i });
            }
            let v: V3 = std::array::from_fn(|c| (q[i][c] - p[i][c]) * show.rate);
            r.xy.max(v[0].hypot(v[1]), i);
            r.up.max(v[2], i);
            r.down.max(-v[2], i);
            if f > 0 && f < last {
                let a: f64 = (0..3).map(|c| ((q[i][c] - 2.0 * p[i][c] + prev[i][c]) * show.rate * show.rate).powi(2)).sum();
                r.acc.max(a.sqrt(), i);
            }
            if f > 1 && f < last {
                let r3 = show.rate * show.rate * show.rate;
                let j: f64 = (0..3).map(|c| ((q[i][c] - 3.0 * p[i][c] + 3.0 * prev[i][c] - pp[i][c]) * r3).powi(2)).sum();
                r.jerk.max(j.sqrt(), i);
            }
        }
        out.push(r);
        pp = std::mem::replace(&mut prev, std::mem::replace(&mut p, q));
    }
    out
}

pub fn validate(show: &Show) -> Report {
    let l = &show.limits;
    let frames = show.frames();
    let radius = (l.min_distance * 2.0).max(6.0);
    let chunk = frames.div_ceil(rayon::current_num_threads() * 4).max(8);
    let starts: Vec<usize> = (0..frames).step_by(chunk).collect();
    let fr: Vec<Frame> = starts
        .into_par_iter()
        .flat_map_iter(|s| scan(show, s..(s + chunk).min(frames), radius))
        .collect();
    let peak = |g: fn(&Frame) -> f64| fr.iter().map(g).fold(0.0, f64::max);
    let dt = 1.0 / show.rate;
    // Each drone may bow off its chord by a*dt^2/8; 1.5x for safety on the
    // sampled acceleration itself.
    let margin = 2.0 * 1.5 * peak(|f| f.acc.v).max(l.max_acceleration) * dt * dt / 8.0;
    let mut issues = vec![];

    // Group neighbouring bad frames into one finding.
    let mut rule = |kind, limit: f64, low_is_bad: bool, what: &str, unit: &str, get: &dyn Fn(&Frame) -> Option<(f64, Vec<usize>)>| {
        // Only float noise is tolerated; a breach of the limit is a breach.
        let slack = if low_is_bad { limit - 1e-6 } else { limit * (1.0 + 1e-6) };
        let gap = (show.rate * 3.0).ceil() as usize;
        let mut open: Option<(Issue, usize)> = None;
        for (f, frame) in fr.iter().enumerate() {
            let t = f as f64 / show.rate;
            if let Some((v, who)) = get(frame) {
                if (low_is_bad && v < slack) || (!low_is_bad && v > slack) {
                    match &mut open {
                        Some((is, last)) if f - *last <= gap => {
                            *last = f;
                            is.end = t;
                            if (v < is.worst) == low_is_bad && v != is.worst {
                                is.worst = v;
                                is.at = t;
                            }
                            for w in who {
                                if !is.drones.contains(&w) && is.drones.len() < 40 {
                                    is.drones.push(w);
                                }
                            }
                            continue;
                        }
                        _ => {
                            issues.extend(open.take().map(|o| o.0));
                            let is = Issue { kind, severity: "error", message: String::new(), start: t, end: t, at: t, worst: v, limit, drones: who };
                            open = Some((is, f));
                        }
                    }
                }
            }
        }
        issues.extend(open.map(|o| o.0));
        for is in issues.iter_mut().filter(|i| i.kind == kind) {
            is.message = format!("{what} {:.2} {unit}, batas {limit:.2} {unit}", is.worst);
        }
    };
    rule("distance", l.min_distance + margin, true, "Jarak antar drone (termasuk batas antar-cuplikan)", "m", &|f| {
        f.near.map(|(d, a, b)| (d, vec![a, b]))
    });
    rule("altitude", l.max_altitude, false, "Ketinggian", "m", &|f| Some((f.alt.v, vec![f.alt.who])));
    rule("geofence", show.venue.radius, false, "Jarak dari pusat", "m", &|f| Some((f.rad.v, vec![f.rad.who])));
    rule("speedXy", l.max_speed_xy, false, "Kecepatan mendatar", "m/dtk", &|f| Some((f.xy.v, vec![f.xy.who])));
    rule("speedUp", l.max_speed_up, false, "Kecepatan naik", "m/dtk", &|f| Some((f.up.v, vec![f.up.who])));
    rule("speedDown", l.max_speed_down, false, "Kecepatan turun", "m/dtk", &|f| Some((f.down.v, vec![f.down.who])));
    rule("acceleration", l.max_acceleration, false, "Percepatan", "m/dtk²", &|f| Some((f.acc.v, vec![f.acc.who])));
    rule("lowAltitude", l.min_altitude, true, "Terbang rendah di luar lepas landas dan mendarat", "m", &|f| {
        f.low.map(|p| (p.v, vec![p.who]))
    });
    let dur = show.duration();
    if dur > l.max_flight_time {
        issues.push(Issue {
            kind: "duration",
            severity: "error",
            message: format!("Lama terbang {dur:.0} dtk, batas {:.0} dtk", l.max_flight_time),
            start: l.max_flight_time,
            end: dur,
            at: l.max_flight_time,
            worst: dur,
            limit: l.max_flight_time,
            drones: vec![],
        });
    }
    issues.sort_by(|a, b| (a.severity, a.start).partial_cmp(&(b.severity, b.start)).unwrap());

    let bucket = fr.len().div_ceil(600).max(1);
    let col = |g: fn(&Frame) -> f64| -> Vec<f64> {
        fr.chunks(bucket).map(|c| round(c.iter().map(g).fold(f64::NEG_INFINITY, f64::max))).collect()
    };
    Report {
        safe: issues.iter().all(|i| i.severity != "error"),
        min_distance: fr.iter().filter_map(|f| f.near.map(|n| n.0)).reduce(f64::min).map(round),
        max_altitude: round(peak(|f| f.alt.v)),
        max_speed_xy: round(peak(|f| f.xy.v)),
        max_speed_z: round(peak(|f| f.up.v.max(f.down.v))),
        max_acceleration: round(peak(|f| f.acc.v)),
        max_jerk: round(peak(|f| f.jerk.v)),
        max_radius: round(peak(|f| f.rad.v)),
        checked_rate: show.rate,
        interp_margin: (margin * 1000.0).ceil() / 1000.0,
        search_radius: radius,
        series: Series {
            t: (0..fr.len()).step_by(bucket).map(|f| round(f as f64 / show.rate)).collect(),
            distance: fr.chunks(bucket).map(|c| c.iter().filter_map(|f| f.near.map(|n| n.0)).reduce(f64::min).map(round)).collect(),
            altitude: col(|f| f.alt.v),
            speed_xy: col(|f| f.xy.v),
            speed_z: col(|f| f.up.v.max(f.down.v)),
            acceleration: col(|f| f.acc.v),
        },
        issues,
    }
}

fn round(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;
    use show_core::Track;

    /// Two drones pass each other exactly between two samples.
    fn crossing(gap: f32) -> Show {
        let line = |y: f32, dir: f32| Track {
            t: vec![0.0, 19.0],
            p: vec![[-9.5 * dir, y, 30.0], [9.5 * dir, y, 30.0]],
            v: vec![[dir, 0.0, 0.0], [dir, 0.0, 0.0]],
            ct: vec![0.0],
            c: vec![[0; 3]],
        };
        Show {
            name: String::new(), n: 2, rate: 5.0,
            source: std::sync::Arc::new(show_core::Source::Tracks(show_core::Tracks { tracks: vec![line(0.0, 1.0), line(gap, -1.0)] })),
            segments: vec![], notes: vec![], limits: Limits::default(), venue: Venue::default(), music: None,
        }
    }

    #[test]
    fn catches_collision_between_samples() {
        let r = validate(&crossing(0.0));
        assert_eq!(r.min_distance, Some(0.0));
        assert!(!r.safe);
        assert!(validate(&crossing(3.5)).issues.iter().all(|i| i.kind != "distance"));
    }

    #[test]
    fn reports_altitude_geofence_and_duration() {
        let mut s = crossing(5.0);
        s.limits.max_altitude = 20.0;
        s.limits.max_flight_time = 2.0;
        s.venue.radius = 5.0;
        let kinds: Vec<_> = validate(&s).issues.iter().map(|i| i.kind).collect();
        for k in ["altitude", "geofence", "duration"] {
            assert!(kinds.contains(&k), "{k} hilang dari {kinds:?}");
        }
    }
}
