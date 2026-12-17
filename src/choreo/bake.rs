//! Turns a project into a flyable show: formations, the assignment of drones
//! to formation points, and timed pieces of motion between them. The result
//! is a [`show_core::Plan`], evaluated analytically wherever positions are
//! needed; nothing is pre-sampled per frame.

use super::{assign::assign_checked, closest_pair, font, shapes::{self, Formation}};
use crate::model::*;
use rayon::prelude::*;
use serde::Serialize;
use show_core::{Piece, PieceKind, Plan, Source, Stage, light::{LightKind as CoreLight, Painter}, math::{cruise, lerp3}, motion::{Motion as CoreMotion, MotionKind as CoreKind}};
use std::sync::Arc;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    /// takeoff | transition | hold | return | landing
    pub kind: &'static str,
    pub name: String,
    pub start: f64,
    pub end: f64,
    pub scene: Option<usize>,
}

/// A compiled show. `source` is the single truth for positions and colours.
#[derive(Clone, Debug)]
pub struct Show {
    pub name: String,
    pub n: usize,
    /// Rate at which validation and exports sample the show.
    pub rate: f64,
    pub source: Arc<Source>,
    pub segments: Vec<Segment>,
    pub notes: Vec<String>,
    pub limits: Limits,
    pub venue: Venue,
    pub music: Option<Music>,
}

impl Show {
    pub fn duration(&self) -> f64 {
        self.source.duration()
    }
    pub fn sample(&self, t: f64, i: usize) -> V3 {
        self.source.pos(t, i)
    }
    pub fn velocity(&self, t: f64, i: usize) -> V3 {
        self.source.velocity(t, i)
    }
    pub fn color(&self, t: f64, i: usize) -> [u8; 3] {
        self.source.color(t, i)
    }
    pub fn home(&self, i: usize) -> V3 {
        self.source.pos(0.0, i)
    }
    /// Number of samples at `rate` covering the whole show.
    pub fn frames(&self) -> usize {
        (self.duration() * self.rate).ceil() as usize + 1
    }
    pub fn segment_at(&self, t: f64) -> Option<&Segment> {
        self.segments.iter().find(|s| t < s.end).or(self.segments.last())
    }
    /// Times where the motion law changes; onboard keyframes are pinned here.
    pub fn breaks(&self) -> Vec<f64> {
        self.segments.iter().flat_map(|s| [s.start, s.end]).collect()
    }
}

pub fn core_motion(m: &Motion) -> CoreMotion {
    let kind = match m.kind {
        MotionKind::Still => CoreKind::Still,
        MotionKind::Spin => CoreKind::Spin,
        MotionKind::Wave => CoreKind::Wave,
        MotionKind::Breathe => CoreKind::Breathe,
        MotionKind::Drift => CoreKind::Drift,
    };
    CoreMotion { kind, amount: m.amount, cycles: m.cycles }
}

pub fn painter(l: &Light) -> Painter {
    let kind = match l.kind {
        LightKind::Solid => CoreLight::Solid,
        LightKind::Vertical => CoreLight::Vertical,
        LightKind::Horizontal => CoreLight::Horizontal,
        LightKind::Radial => CoreLight::Radial,
        LightKind::Rainbow => CoreLight::Rainbow,
        LightKind::Twinkle => CoreLight::Twinkle,
        LightKind::Pulse => CoreLight::Pulse,
        LightKind::Chase => CoreLight::Chase,
        LightKind::Image => CoreLight::Image,
    };
    Painter { kind, a: parse_color(&l.a), b: parse_color(&l.b), speed: l.speed }
}

/// Shortest time in which `path(drone, u)`, `u` in 0..1, stays within the
/// speed and acceleration limits.
pub fn min_time(n: usize, l: &Limits, path: impl Fn(usize, f64) -> V3 + Sync) -> f64 {
    // Fewer probes per drone for huge fleets; the validator still checks
    // the result at full rate afterwards.
    let k: usize = if n > 5000 { 64 } else { 160 };
    let h = 1.0 / k as f64;
    let t = (0..n)
        .into_par_iter()
        .map(|i| {
            let p: Vec<V3> = (0..=k).map(|j| path(i, j as f64 * h)).collect();
            let mut t = 0.0f64;
            for j in 0..k {
                let v: V3 = std::array::from_fn(|a| (p[j + 1][a] - p[j][a]) / h);
                t = t.max(v[0].hypot(v[1]) / l.max_speed_xy);
                t = t.max(if v[2] > 0.0 { v[2] / l.max_speed_up } else { -v[2] / l.max_speed_down });
                if j > 0 {
                    let a2: f64 = (0..3).map(|a| ((p[j + 1][a] - 2.0 * p[j][a] + p[j - 1][a]) / (h * h)).powi(2)).sum();
                    t = t.max((a2.sqrt() / l.max_acceleration).sqrt());
                }
            }
            t
        })
        .reduce(|| 0.0, f64::max);
    (t * 1.04).max(1.0)
}

/// Picks the quickest cruise profile for `make(r)`.
pub fn quickest<F: Fn(usize, f64) -> V3 + Sync>(n: usize, l: &Limits, make: impl Fn(f64) -> F) -> (f64, f64) {
    [0.5, 0.35, 0.22, 0.12]
        .map(|r| (min_time(n, l, make(r)), r))
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap()
}

/// Shrinks a wave that would bring drones closer than allowed.
fn tame(s: &Scene, f: &Formation, l: &Limits, notes: &mut Vec<String>) -> CoreMotion {
    let mut m = core_motion(&s.motion);
    if m.kind != CoreKind::Wave {
        return m;
    }
    let want = l.min_distance * 1.02;
    let ok = |amount: f64| {
        let m = CoreMotion { amount, ..m };
        (0..=40).into_par_iter().all(|k| {
            let pts: Vec<V3> = f.points.iter().map(|p| m.apply(*p, &f.center, f.size, k as f64 / 40.0)).collect();
            closest_pair(&pts).is_none_or(|c| c.0 >= want)
        })
    };
    if !ok(m.amount) && ok(0.0) {
        let (mut lo, mut hi) = (0.0, m.amount);
        for _ in 0..12 {
            let mid = (lo + hi) / 2.0;
            if ok(mid) { lo = mid } else { hi = mid }
        }
        notes.push(format!("Babak \"{}\": gelombang {:.1} m dikecilkan menjadi {lo:.1} m agar jarak drone aman", s.name, m.amount));
        m.amount = lo;
    }
    m
}

fn f32x3(v: &V3) -> [f32; 3] {
    v.map(|x| x as f32)
}

pub fn bake(p: &Project) -> Show {
    let n = p.drones;
    let l = &p.limits;
    let mut notes = vec![];
    let pads = p.pads();
    let air: Vec<V3> = pads.iter().map(|q| [q[0], q[1], p.pad.takeoff_altitude]).collect();

    let built: Vec<(Formation, CoreMotion, Vec<String>)> = p
        .scenes
        .par_iter()
        .map(|s| {
            let mut notes = vec![];
            let f = shapes::build(s, n, l, &mut notes);
            let m = tame(s, &f, l, &mut notes);
            (f, m, notes)
        })
        .collect();
    for (s, (_, _, v)) in p.scenes.iter().zip(&built) {
        notes.extend(v.iter().cloned());
        if let Shape::Text { value } = &s.shape {
            let bad = font::unsupported(value);
            if !bad.is_empty() {
                notes.push(format!("Babak \"{}\": karakter {:?} belum didukung dan dilewati", s.name, bad));
            }
        }
    }

    // Formation-to-formation assignments are independent, so run them in
    // parallel. The last one goes back above the pads.
    let checked: Vec<(Vec<usize>, bool)> = (0..=built.len())
        .into_par_iter()
        .map(|k| {
            let from: Vec<V3> = if k == 0 {
                air.clone()
            } else {
                let (f, m, _) = &built[k - 1];
                f.points.iter().map(|q| m.apply(*q, &f.center, f.size, 1.0)).collect()
            };
            if k < built.len() { assign_checked(&from, &built[k].0.points) } else { assign_checked(&from, &air) }
        })
        .collect();
    for (k, (_, done)) in checked.iter().enumerate() {
        if !done {
            let to = p.scenes.get(k).map_or("landasan".to_string(), |s| format!("\"{}\"", s.name));
            notes.push(format!("Pemasangan drone menuju {to} belum bebas silang; lihat temuan jarak di Keselamatan"));
        }
    }
    let maps: Vec<Vec<usize>> = checked.into_iter().map(|c| c.0).collect();

    let mut slots: Vec<usize> = (0..n).collect();
    let mut stages = vec![];
    for (k, s) in p.scenes.iter().enumerate() {
        slots = slots.iter().map(|&i| maps[k][i]).collect();
        let (f, m, _) = &built[k];
        stages.push(Stage {
            center: f.center,
            size: f.size,
            motion: *m,
            painter: painter(&s.light),
            points: f.points.iter().map(f32x3).collect(),
            norm: f.norm.iter().map(f32x3).collect(),
            colors: f.colors.as_ref().map(|c| c.iter().map(|c| c.map(|v| v.clamp(0.0, 255.0).round() as u8)).collect()),
            slot: slots.iter().map(|&i| i as u32).collect(),
        });
    }
    let land: Vec<u32> = if stages.is_empty() { (0..n as u32).collect() } else { slots.iter().map(|&i| maps[built.len()][i] as u32).collect() };
    drop(built);

    let mut plan = Plan {
        n,
        pads: pads.iter().map(f32x3).collect(),
        air: air.iter().map(f32x3).collect(),
        land,
        stages,
        pieces: vec![],
    };

    let snap = |t: f64| {
        let beats = match p.beat.snap {
            _ if p.beat.bpm <= 0.0 => return t,
            Snap::Off => return t,
            Snap::Beat => 1.0,
            Snap::Bar => 4.0,
        };
        let step = 60.0 / p.beat.bpm * beats;
        p.beat.offset + ((t - p.beat.offset) / step - 1e-6).ceil() * step
    };
    let piece = |kind, scene: usize| Piece { kind, start: 0.0, end: 0.0, r: 0.5, scene: scene as u16, swirl: 0.0, dark: false };
    // Duration and ramp of the quickest safe version of `c`.
    let fastest = |plan: &Plan, c: Piece, l: &Limits| {
        quickest(n, l, |r| {
            let c = Piece { r, ..c };
            move |d: usize, u: f64| plan.piece_pos(&c, d, u)
        })
    };
    let mut segments = vec![];
    let mut t = 0.0;

    let c = piece(PieceKind::Takeoff, 0);
    let (dur, r) = fastest(&plan, c, l);
    plan.pieces.push(Piece { r, start: t, end: t + dur, ..c });
    segments.push(Segment { kind: "takeoff", name: "Lepas landas".into(), start: t, end: t + dur, scene: None });
    t += dur;

    for (k, s) in p.scenes.iter().enumerate() {
        let c = Piece { swirl: s.swirl.round(), dark: s.blackout, ..piece(PieceKind::Travel, k) };
        let (need, r) = fastest(&plan, c, l);
        let mut dur = s.transition.unwrap_or(need);
        if dur < need {
            notes.push(format!("Babak \"{}\": transisi {dur:.1} dtk terlalu cepat, diperpanjang menjadi {need:.1} dtk", s.name));
            dur = need;
        }
        let end = snap(t + dur);
        plan.pieces.push(Piece { r, start: t, end, ..c });
        segments.push(Segment { kind: "transition", name: format!("Menuju {}", s.name), start: t, end, scene: Some(k) });
        t = end;

        let c = piece(PieceKind::Hold, k);
        let mut dur = s.hold;
        if s.motion.kind != MotionKind::Still {
            let need = min_time(n, l, |d, u| plan.piece_pos(&c, d, u));
            if dur < need - 0.1 {
                notes.push(format!("Babak \"{}\": durasi {dur:.1} dtk diperpanjang menjadi {need:.1} dtk agar gerakannya aman", s.name));
            }
            dur = dur.max(need);
        }
        if dur > 0.0 {
            let end = snap(t + dur);
            plan.pieces.push(Piece { start: t, end, ..c });
            segments.push(Segment { kind: "hold", name: s.name.clone(), start: t, end, scene: Some(k) });
            t = end;
        }
    }

    if plan.stages.is_empty() {
        plan.pieces.push(Piece { start: t, end: t + 5.0, ..piece(PieceKind::Hover, 0) });
        segments.push(Segment { kind: "hold", name: "Melayang".into(), start: t, end: t + 5.0, scene: None });
        t += 5.0;
    } else {
        let c = piece(PieceKind::Return, 0);
        let (dur, r) = fastest(&plan, c, l);
        plan.pieces.push(Piece { r, start: t, end: t + dur, ..c });
        segments.push(Segment { kind: "return", name: "Pulang".into(), start: t, end: t + dur, scene: None });
        t += dur;
    }
    let gentle = Limits { max_speed_down: l.max_speed_down.min(1.8), ..l.clone() };
    let c = piece(PieceKind::Landing, 0);
    let (dur, r) = fastest(&plan, c, &gentle);
    plan.pieces.push(Piece { r, start: t, end: t + dur, ..c });
    segments.push(Segment { kind: "landing", name: "Mendarat".into(), start: t, end: t + dur, scene: None });

    Show {
        name: p.name.clone(),
        n,
        rate: 10.0,
        source: Arc::new(Source::Plan(plan)),
        segments,
        notes,
        limits: l.clone(),
        venue: p.venue.clone(),
        music: p.music.clone(),
    }
}

/// Straight-line cruise used by the operator's return-home planner.
pub fn straight(from: &V3, to: &V3, r: f64, u: f64) -> V3 {
    lerp3(from, to, cruise(r, u))
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::choreo::validate::validate;

    #[test]
    fn demo_is_safe_for_many_fleet_sizes() {
        for n in [1, 3, 40, 150, 450] {
            let mut p = crate::demo::project();
            p.drones = n;
            p.limits.max_altitude = 150.0;
            let show = bake(&p);
            let r = validate(&show);
            let bad: Vec<_> = r.issues.iter().filter(|i| i.severity == "error").collect();
            assert!(bad.is_empty(), "n={n}: {bad:#?}");
            for i in 0..n {
                let (a, b) = (show.sample(0.0, i), show.sample(show.duration(), i));
                assert!(a[2].abs() < 1e-3 && b[2].abs() < 1e-3);
            }
        }
    }

    /// Janji utama Studio: babak berukuran otomatis aman dalam urutan apa pun.
    #[test]
    fn random_auto_shows_keep_distance_and_speed() {
        let mut seed = 81u64;
        let mut r = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        for round in 0..60 {
            let scenes = (0..3)
                .map(|_| Scene {
                    shape: match r(11) {
                        0 => Shape::Grid, 1 => Shape::Ring, 2 => Shape::Disc, 3 => Shape::Sphere, 4 => Shape::Cube,
                        5 => Shape::Helix, 6 => Shape::Heart { fill: r(2) == 0 }, 7 => Shape::Star { fill: r(2) == 0 },
                        8 => Shape::Wave, 9 => Shape::Text { value: ["HALO", "RI 81", "MERDEKA"][r(3)].into() },
                        _ => Shape::Text { value: "♥".into() },
                    },
                    altitude: 60.0 + r(30) as f64, yaw: r(8) as f64 * 45.0, tilt: r(3) as f64 * 45.0, swirl: r(3) as f64 - 1.0,
                    hold: 4.0, x: r(40) as f64 - 20.0,
                    motion: match r(5) {
                        0 => Motion { kind: MotionKind::Spin, amount: 0.75, cycles: 1.0 },
                        1 => Motion { kind: MotionKind::Wave, amount: 5.0, cycles: 2.0 },
                        2 => Motion { kind: MotionKind::Breathe, amount: 20.0, cycles: 2.0 },
                        3 => Motion { kind: MotionKind::Drift, amount: 8.0, cycles: 1.0 },
                        _ => Motion::default(),
                    },
                    ..Default::default()
                })
                .collect();
            let p = Project { drones: [7, 40, 120, 220][r(4)], scenes, ..Default::default() };
            let rep = validate(&bake(&p));
            let bad: Vec<_> = rep.issues.iter().filter(|i| i.severity == "error" && !["altitude", "geofence", "duration"].contains(&i.kind)).collect();
            assert!(bad.is_empty(), "putaran {round}, {} drone: {bad:#?} {:#?}", p.drones, p.scenes);
        }
    }

    #[test]
    fn arrivals_snap_to_bars() {
        let mut p = crate::demo::project();
        p.drones = 20;
        p.beat = Beat { bpm: 120.0, offset: 0.3, snap: Snap::Bar };
        for s in bake(&p).segments.iter().filter(|s| s.kind == "transition") {
            let bars = (s.end - 0.3) / 2.0;
            assert!((bars - bars.round()).abs() < 1e-6);
        }
    }

    #[test]
    fn swirl_and_every_motion_respect_limits() {
        for kind in [MotionKind::Spin, MotionKind::Wave, MotionKind::Breathe, MotionKind::Drift] {
            let amount = match kind { MotionKind::Breathe => 30.0, MotionKind::Spin => 2.0, _ => 5.0 };
            let scene = Scene {
                shape: Shape::Sphere, altitude: 50.0, hold: 1.0, swirl: 1.0,
                motion: Motion { kind, amount, cycles: 2.0 }, ..Default::default()
            };
            let p = Project { drones: 60, scenes: vec![scene.clone(), scene], ..Default::default() };
            let r = validate(&bake(&p));
            assert!(r.issues.iter().all(|i| i.severity != "error"), "{kind:?} {:#?}", r.issues);
        }
    }
}
