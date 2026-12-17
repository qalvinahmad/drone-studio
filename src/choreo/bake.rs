//! Mengubah proyek menjadi pertunjukan siap terbang: posisi dan warna setiap
//! drone pada laju cuplik tetap.

use super::{assign::assign, closest_pair, cruise, ease, font, lerp3, light::{Painter, Rgb, mix}, shapes::{self, Formation, rotate_z}};
use crate::model::*;
use rayon::prelude::*;
use serde::Serialize;
use std::f64::consts::{PI, TAU};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    /// takeoff | transition | hold | return | landing | show
    pub kind: &'static str,
    pub name: String,
    pub start: f64,
    pub end: f64,
    pub scene: Option<usize>,
}

/// Pertunjukan hasil kompilasi. Data disusun per bingkai, lalu per drone.
#[derive(Clone, Debug)]
pub struct Show {
    pub name: String,
    pub n: usize,
    pub rate: f64,
    pub frames: usize,
    pub pos: Vec<f32>,
    pub col: Vec<u8>,
    pub segments: Vec<Segment>,
    pub notes: Vec<String>,
    pub limits: Limits,
    pub venue: Venue,
    pub music: Option<Music>,
}

impl Show {
    pub fn duration(&self) -> f64 {
        self.frames.saturating_sub(1) as f64 / self.rate
    }
    pub fn frame_pos(&self, f: usize, i: usize) -> V3 {
        let k = (f * self.n + i) * 3;
        [self.pos[k] as f64, self.pos[k + 1] as f64, self.pos[k + 2] as f64]
    }
    fn frame_col(&self, f: usize, i: usize) -> Rgb {
        let k = (f * self.n + i) * 3;
        [self.col[k] as f64, self.col[k + 1] as f64, self.col[k + 2] as f64]
    }
    fn at(&self, t: f64) -> (usize, usize, f64) {
        let x = (t * self.rate).clamp(0.0, (self.frames - 1) as f64);
        let f = x.floor() as usize;
        (f, (f + 1).min(self.frames - 1), x.fract())
    }
    pub fn sample(&self, t: f64, i: usize) -> V3 {
        let (a, b, s) = self.at(t);
        lerp3(&self.frame_pos(a, i), &self.frame_pos(b, i), s)
    }
    pub fn velocity(&self, t: f64, i: usize) -> V3 {
        let h = 1.0 / self.rate;
        if t <= 0.0 || t >= self.duration() {
            return [0.0; 3];
        }
        let (a, b) = (self.sample(t - h / 2.0, i), self.sample(t + h / 2.0, i));
        std::array::from_fn(|k| (b[k] - a[k]) / h)
    }
    pub fn color(&self, t: f64, i: usize) -> [u8; 3] {
        let (a, b, s) = self.at(t);
        mix(self.frame_col(a, i), self.frame_col(b, i), s).map(|v| v.round() as u8)
    }
    pub fn home(&self, i: usize) -> V3 {
        self.frame_pos(0, i)
    }
    pub fn segment_at(&self, t: f64) -> Option<&Segment> {
        self.segments.iter().find(|s| t < s.end).or(self.segments.last())
    }
}

/// Waktu tersingkat agar lintasan `path(drone, u)` dengan `u` 0..1 tidak
/// melewati batas kecepatan dan percepatan.
pub fn min_time(n: usize, l: &Limits, path: impl Fn(usize, f64) -> V3 + Sync) -> f64 {
    const K: usize = 160;
    let h = 1.0 / K as f64;
    let t = (0..n)
        .into_par_iter()
        .map(|i| {
            let p: Vec<V3> = (0..=K).map(|k| path(i, k as f64 * h)).collect();
            let mut t = 0.0f64;
            for k in 0..K {
                let v: V3 = std::array::from_fn(|a| (p[k + 1][a] - p[k][a]) / h);
                t = t.max(v[0].hypot(v[1]) / l.max_speed_xy);
                t = t.max(if v[2] > 0.0 { v[2] / l.max_speed_up } else { -v[2] / l.max_speed_down });
                if k > 0 {
                    let a2: f64 =
                        (0..3).map(|a| ((p[k + 1][a] - 2.0 * p[k][a] + p[k - 1][a]) / (h * h)).powi(2)).sum();
                    t = t.max((a2.sqrt() / l.max_acceleration).sqrt());
                }
            }
            t
        })
        .reduce(|| 0.0, f64::max);
    (t * 1.04).max(1.0)
}

/// Memilih profil gerak yang paling singkat untuk lintasan `path(s)`.
pub fn quickest<F: Fn(usize, f64) -> V3 + Sync>(n: usize, l: &Limits, make: impl Fn(f64) -> F) -> (f64, f64) {
    [0.5, 0.35, 0.22, 0.12]
        .map(|r| (min_time(n, l, make(r)), r))
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap()
}

/// Mengecilkan gelombang yang akan merapatkan drone melewati batas.
fn tame(s: &Scene, f: &Formation, l: &Limits, notes: &mut Vec<String>) -> Motion {
    let mut m = s.motion.clone();
    if m.kind != MotionKind::Wave {
        return m;
    }
    let want = l.min_distance * 1.02;
    let ok = |amount: f64| {
        let m = Motion { amount, ..m.clone() };
        (0..=40).into_par_iter().all(|k| {
            let pts: Vec<V3> = (0..f.points.len()).map(|i| moved(&m, f, i, k as f64 / 40.0)).collect();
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

fn moved(m: &Motion, f: &Formation, i: usize, u: f64) -> V3 {
    let p = f.points[i];
    let cycles = m.cycles.round().max(1.0);
    match m.kind {
        MotionKind::Still => p,
        MotionKind::Spin => {
            let q = rotate_z(&[p[0] - f.center[0], p[1] - f.center[1], 0.0], TAU * m.amount * ease(u));
            [q[0] + f.center[0], q[1] + f.center[1], p[2]]
        }
        MotionKind::Wave => {
            let env = (PI * u).sin().powi(2);
            let phase = (p[0] - f.center[0]) / f.size.max(1.0) * 1.5 * TAU - TAU * cycles * u;
            [p[0], p[1], p[2] + m.amount * env * phase.sin()]
        }
        MotionKind::Breathe => {
            let k = 1.0 + m.amount.abs() / 100.0 * (PI * cycles * u).sin().powi(2);
            std::array::from_fn(|a| f.center[a] + (p[a] - f.center[a]) * k)
        }
        MotionKind::Drift => {
            let a = TAU * cycles * ease(u);
            [p[0] + m.amount * a.sin(), p[1], p[2] + m.amount.abs() * 0.5 * (1.0 - a.cos())]
        }
    }
}

struct Stage<'a> {
    formation: &'a Formation,
    motion: &'a Motion,
    painter: Painter,
    /// Titik formasi milik setiap drone.
    slot: Vec<usize>,
}

impl Stage<'_> {
    fn pos(&self, d: usize, u: f64) -> V3 {
        moved(self.motion, self.formation, self.slot[d], u)
    }
    fn color(&self, d: usize, t: f64) -> Rgb {
        let i = self.slot[d];
        self.painter.at(i, &self.formation.norm[i], self.formation.colors.as_ref().map(|c| c[i]), t)
    }
}

type PosFn<'a> = Box<dyn Fn(usize, f64) -> V3 + Sync + 'a>;
type ColFn<'a> = Box<dyn Fn(usize, f64, f64) -> Rgb + Sync + 'a>;

struct Piece<'a> {
    seg: Segment,
    pos: PosFn<'a>,
    /// (drone, kemajuan 0..1, waktu absolut)
    col: ColFn<'a>,
}

pub fn bake(p: &Project) -> Show {
    let n = p.drones;
    let l = &p.limits;
    let mut notes = vec![];
    let pads = p.pads();
    let air: Vec<V3> = pads.iter().map(|q| [q[0], q[1], p.pad.takeoff_altitude]).collect();

    let built: Vec<(Formation, Motion, Vec<String>)> = p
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
    let forms: Vec<&Formation> = built.iter().map(|b| &b.0).collect();

    // Pemasangan antar formasi tidak saling bergantung, jadi bisa paralel.
    // Elemen terakhir: pulang ke landasan.
    let maps: Vec<Vec<usize>> = (0..=forms.len())
        .into_par_iter()
        .map(|k| {
            let from: Vec<V3> = if k == 0 {
                air.clone()
            } else {
                (0..n).map(|i| moved(&built[k - 1].1, forms[k - 1], i, 1.0)).collect()
            };
            if k < forms.len() { assign(&from, &forms[k].points) } else { assign(&from, &air) }
        })
        .collect();

    let mut slots: Vec<usize> = (0..n).collect();
    let mut stages = vec![];
    for (k, s) in p.scenes.iter().enumerate() {
        slots = slots.iter().map(|&i| maps[k][i]).collect();
        stages.push(Stage { formation: forms[k], motion: &built[k].1, painter: Painter::new(&s.light), slot: slots.clone() });
    }
    let land: Vec<usize> = slots.iter().map(|&i| maps[forms.len()][i]).collect();

    const WARM: Rgb = [255.0, 214.0, 150.0];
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

    let mut pieces: Vec<Piece> = vec![];
    let mut t = 0.0;
    let (pads, air, stages) = (&pads, &air, &stages);

    let rise = move |r: f64| move |d: usize, u: f64| lerp3(&pads[d], &air[d], cruise(r, u));
    let (dur, r) = quickest(n, l, rise);
    let end = t + dur;
    pieces.push(Piece {
        seg: Segment { kind: "takeoff", name: "Lepas landas".into(), start: t, end, scene: None },
        pos: Box::new(rise(r)),
        col: Box::new(move |_, u, _| mix([0.0; 3], WARM, ease((u - 0.2) / 0.5))),
    });
    t = end;

    for (k, s) in p.scenes.iter().enumerate() {
        let st = &stages[k];
        let swirl = s.swirl.round() * TAU;
        let travel = move |r: f64| move |d: usize, u: f64| {
            let from = if k == 0 { air[d] } else { stages[k - 1].pos(d, 1.0) };
            let e = cruise(r, u);
            let q = lerp3(&from, &st.pos(d, 0.0), e);
            if swirl == 0.0 {
                return q;
            }
            // Rotasi bersama mengelilingi poros yang ikut berpindah: gerak kaku,
            // jadi jarak antar drone tidak berubah.
            let c0 = if k == 0 { [0.0; 3] } else { stages[k - 1].formation.center };
            let c = lerp3(&c0, &st.formation.center, e);
            let w = rotate_z(&[q[0] - c[0], q[1] - c[1], 0.0], swirl * e);
            [w[0] + c[0], w[1] + c[1], q[2]]
        };
        let (need, r) = quickest(n, l, travel);
        let mut dur = s.transition.unwrap_or(need);
        if dur < need {
            notes.push(format!(
                "Babak \"{}\": transisi {dur:.1} dtk terlalu cepat, diperpanjang menjadi {need:.1} dtk",
                s.name
            ));
            dur = need;
        }
        let end = snap(t + dur);
        let dark = s.blackout;
        pieces.push(Piece {
            seg: Segment { kind: "transition", name: format!("Menuju {}", s.name), start: t, end, scene: Some(k) },
            pos: Box::new(travel(r)),
            col: Box::new(move |d, u, t| {
                let a = if k == 0 { WARM } else { stages[k - 1].color(d, t) };
                let b = st.color(d, t);
                if dark {
                    let off = [0.0; 3];
                    if u < 0.5 { mix(a, off, ease(u / 0.15)) } else { mix(off, b, ease((u - 0.85) / 0.15)) }
                } else {
                    mix(a, b, ease(u))
                }
            }),
        });
        t = end;

        let dance = move |d: usize, u: f64| st.pos(d, u);
        let mut dur = s.hold;
        if s.motion.kind != MotionKind::Still {
            let need = min_time(n, l, dance);
            if dur < need - 0.1 {
                notes.push(format!(
                    "Babak \"{}\": durasi {dur:.1} dtk diperpanjang menjadi {need:.1} dtk agar gerakannya aman",
                    s.name
                ));
            }
            dur = dur.max(need);
        }
        if dur > 0.0 {
            let end = snap(t + dur);
            pieces.push(Piece {
                seg: Segment { kind: "hold", name: s.name.clone(), start: t, end, scene: Some(k) },
                pos: Box::new(dance),
                col: Box::new(move |d, _, t| st.color(d, t)),
            });
            t = end;
        }
    }

    let land = &land;
    if let Some(last) = stages.last() {
        let back = move |r: f64| move |d: usize, u: f64| lerp3(&last.pos(d, 1.0), &air[land[d]], cruise(r, u));
        let (dur, r) = quickest(n, l, back);
        let end = t + dur;
        pieces.push(Piece {
            seg: Segment { kind: "return", name: "Pulang".into(), start: t, end, scene: None },
            pos: Box::new(back(r)),
            col: Box::new(move |d, u, t| mix(last.color(d, t), WARM, ease(u))),
        });
        t = end;
    } else {
        let end = t + 5.0;
        pieces.push(Piece {
            seg: Segment { kind: "hold", name: "Melayang".into(), start: t, end, scene: None },
            pos: Box::new(move |d, _| air[d]),
            col: Box::new(|_, _, _| WARM),
        });
        t = end;
    }
    let gentle = Limits { max_speed_down: l.max_speed_down.min(1.8), ..l.clone() };
    let down = move |r: f64| move |d: usize, u: f64| lerp3(&air[land[d]], &pads[land[d]], cruise(r, u));
    let (dur, r) = quickest(n, &gentle, down);
    let end = t + dur;
    pieces.push(Piece {
        seg: Segment { kind: "landing", name: "Mendarat".into(), start: t, end, scene: None },
        pos: Box::new(down(r)),
        col: Box::new(|_, u, _| mix(WARM, [0.0; 3], ease((u - 0.7) / 0.3))),
    });

    // Armada besar dicuplik lebih jarang agar memori tetap wajar; galat
    // interpolasi linear pada 5 Hz dan 4 m/dtk² hanya 2 cm.
    let rate = if n <= 500 { 10.0 } else { 5.0 };
    let frames = (end * rate).ceil() as usize + 1;
    let mut pos = vec![0f32; frames * n * 3];
    let mut col = vec![0u8; frames * n * 3];
    pos.par_chunks_mut(n * 3).zip(col.par_chunks_mut(n * 3)).enumerate().for_each(|(f, (fp, fc))| {
        let t = f as f64 / rate;
        let pc = pieces.iter().find(|p| t < p.seg.end).unwrap_or(&pieces[pieces.len() - 1]);
        let u = ((t - pc.seg.start) / (pc.seg.end - pc.seg.start)).clamp(0.0, 1.0);
        for d in 0..n {
            let (q, c) = ((pc.pos)(d, u), (pc.col)(d, u, t));
            for k in 0..3 {
                fp[d * 3 + k] = q[k] as f32;
                fc[d * 3 + k] = c[k].clamp(0.0, 255.0).round() as u8;
            }
        }
    });

    Show {
        name: p.name.clone(),
        n,
        rate,
        frames,
        pos,
        col,
        segments: pieces.iter().map(|p| p.seg.clone()).collect(),
        notes,
        limits: l.clone(),
        venue: p.venue.clone(),
        music: p.music.clone(),
    }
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
                let (a, b) = (show.frame_pos(0, i), show.frame_pos(show.frames - 1, i));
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
