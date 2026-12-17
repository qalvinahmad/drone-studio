//! Pemeriksaan keselamatan atas pertunjukan jadi, lepas dari cara ia dibuat.

use super::bake::Show;
use crate::model::V3;
use rayon::prelude::*;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub kind: &'static str,
    /// error menghalangi penerbangan, warning tidak.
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
    pub max_radius: f64,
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
    rad: Peak,
}

/// Jarak terdekat antar drone sepanjang gerak dari `a` ke `b`, bukan hanya pada
/// saat cuplikan. Pasangan yang sama-sama di darat diabaikan.
fn closest_moving(a: &[V3], b: &[V3]) -> Option<(f64, usize, usize)> {
    let n = a.len();
    let step = (0..n).map(|i| (b[i][0] - a[i][0]).abs()).fold(0.0, f64::max);
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&i, &j| a[i][0].total_cmp(&a[j][0]));
    let mut best: Option<(f64, usize, usize)> = None;
    for (k, &i) in order.iter().enumerate() {
        for &j in &order[k + 1..] {
            let dx = a[j][0] - a[i][0] - 2.0 * step;
            if best.is_some_and(|q| dx > 0.0 && dx * dx >= q.0) {
                break;
            }
            if a[i][2].max(b[i][2]) < 1.0 && a[j][2].max(b[j][2]) < 1.0 {
                continue;
            }
            let r: V3 = std::array::from_fn(|c| a[j][c] - a[i][c]);
            let v: V3 = std::array::from_fn(|c| b[j][c] - b[i][c] - r[c]);
            let vv: f64 = v.iter().map(|x| x * x).sum();
            let rv: f64 = r.iter().zip(&v).map(|(x, y)| x * y).sum();
            let s = if vv > 1e-12 { (-rv / vv).clamp(0.0, 1.0) } else { 0.0 };
            let d: f64 = (0..3).map(|c| (r[c] + v[c] * s).powi(2)).sum();
            if best.is_none_or(|q| d < q.0) {
                best = Some((d, i, j));
            }
        }
    }
    best.map(|(d, i, j)| (d.sqrt(), i, j))
}

fn scan(show: &Show, f: usize) -> Frame {
    let last = show.frames - 1;
    let row = |f: usize| -> Vec<V3> { (0..show.n).map(|i| show.frame_pos(f, i)).collect() };
    let (p, q) = (row(f), row((f + 1).min(last)));
    let prev = row(f.saturating_sub(1));
    let t = f as f64 / show.rate;
    let flying = show.segment_at(t).is_none_or(|s| !matches!(s.kind, "takeoff" | "landing" | "show"));
    let mut r = Frame {
        near: closest_moving(&p, &q),
        alt: Peak { v: f64::NEG_INFINITY, who: 0 },
        low: None,
        xy: Peak::default(),
        up: Peak::default(),
        down: Peak::default(),
        acc: Peak::default(),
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
    }
    r
}

pub fn validate(show: &Show) -> Report {
    let l = &show.limits;
    let fr: Vec<Frame> = (0..show.frames).into_par_iter().map(|f| scan(show, f)).collect();
    let mut issues = vec![];

    // Kelompokkan bingkai bermasalah yang berdekatan menjadi satu temuan.
    let mut rule = |kind, severity, limit: f64, low_is_bad: bool, what: &str, unit: &str,
                    get: &dyn Fn(&Frame) -> Option<(f64, Vec<usize>)>| {
        let slack = if low_is_bad { limit * 0.995 } else { limit * 1.02 };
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
                            let is = Issue {
                                kind, severity, message: String::new(), start: t, end: t, at: t,
                                worst: v, limit, drones: who,
                            };
                            open = Some((is, f));
                        }
                    }
                }
            }
        }
        issues.extend(open.map(|o| o.0));
        for is in issues.iter_mut().filter(|i| i.kind == kind) {
            is.message = format!("{what} {:.1} {unit}, batas {limit:.1} {unit}", is.worst);
        }
    };
    rule("distance", "error", l.min_distance, true, "Jarak antar drone", "m", &|f| {
        f.near.map(|(d, a, b)| (d, vec![a, b]))
    });
    rule("altitude", "error", l.max_altitude, false, "Ketinggian", "m", &|f| Some((f.alt.v, vec![f.alt.who])));
    rule("geofence", "error", show.venue.radius, false, "Jarak dari pusat", "m", &|f| {
        Some((f.rad.v, vec![f.rad.who]))
    });
    rule("speedXy", "error", l.max_speed_xy, false, "Kecepatan mendatar", "m/dtk", &|f| {
        Some((f.xy.v, vec![f.xy.who]))
    });
    rule("speedUp", "error", l.max_speed_up, false, "Kecepatan naik", "m/dtk", &|f| Some((f.up.v, vec![f.up.who])));
    rule("speedDown", "error", l.max_speed_down, false, "Kecepatan turun", "m/dtk", &|f| {
        Some((f.down.v, vec![f.down.who]))
    });
    rule("acceleration", "warning", l.max_acceleration, false, "Percepatan", "m/dtk²", &|f| {
        Some((f.acc.v, vec![f.acc.who]))
    });
    rule("lowAltitude", "warning", l.min_altitude, true, "Terbang rendah", "m", &|f| {
        f.low.map(|p| (p.v, vec![p.who]))
    });
    let dur = show.duration();
    if dur > l.max_flight_time {
        issues.push(Issue {
            kind: "duration", severity: "error",
            message: format!("Lama terbang {dur:.0} dtk, batas {:.0} dtk", l.max_flight_time),
            start: l.max_flight_time, end: dur, at: l.max_flight_time, worst: dur,
            limit: l.max_flight_time, drones: vec![],
        });
    }
    issues.sort_by(|a, b| (a.severity, a.start).partial_cmp(&(b.severity, b.start)).unwrap());

    let peak = |g: fn(&Frame) -> f64| fr.iter().map(g).fold(0.0, f64::max);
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
        max_radius: round(peak(|f| f.rad.v)),
        series: Series {
            t: (0..fr.len()).step_by(bucket).map(|f| round(f as f64 / show.rate)).collect(),
            distance: fr
                .chunks(bucket)
                .map(|c| c.iter().filter_map(|f| f.near.map(|n| n.0)).reduce(f64::min).map(round))
                .collect(),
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

    fn crossing(gap: f32) -> Show {
        // Dua drone berpapasan tepat di antara dua cuplikan.
        let mut pos = vec![];
        for f in 0..20 {
            let x = -9.5 + f as f32;
            pos.extend([x, 0.0, 30.0, -x, gap, 30.0]);
        }
        Show {
            name: String::new(), n: 2, rate: 5.0, frames: 20, pos, col: vec![0; 120], segments: vec![],
            notes: vec![], limits: Limits::default(), venue: Venue::default(), music: None,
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
