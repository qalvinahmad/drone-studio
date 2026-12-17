//! The single definition of where every drone is and what colour it shows at
//! any time.
//!
//! A show has one of two sources:
//! - [`Plan`]: a designed show, stored as formations and the pieces of motion
//!   between them, evaluated analytically. Memory grows with drones times
//!   scenes, not with drones times frames, so 56 000 drones fit.
//! - [`Tracks`]: per-drone keyframes (cubic Hermite positions and linear
//!   colour fades), used for imported shows and for the files flown onboard.
//!
//! Everything that needs positions (validation, simulation, export, onboard
//! files, the viewer through WebAssembly) calls [`Source::pos`] and
//! [`Source::color`]. There is no second implementation to drift apart.

pub mod codec;
pub mod grid;
pub mod light;
pub mod math;
pub mod motion;
pub mod plan;
pub mod track;

pub use math::V3;
pub use plan::{Piece, PieceKind, Plan, Stage};
pub use track::{Track, Tracks};

/// Colour drones show on the ground and while climbing out: warm white.
pub const WARM: [f64; 3] = [255.0, 214.0, 150.0];

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Plan(Plan),
    Tracks(Tracks),
}

impl Source {
    pub fn n(&self) -> usize {
        match self {
            Source::Plan(p) => p.n,
            Source::Tracks(t) => t.tracks.len(),
        }
    }
    pub fn duration(&self) -> f64 {
        match self {
            Source::Plan(p) => p.duration(),
            Source::Tracks(t) => t.duration(),
        }
    }
    pub fn pos(&self, t: f64, d: usize) -> V3 {
        match self {
            Source::Plan(p) => p.pos(t, d),
            Source::Tracks(k) => k.tracks[d].pos(t),
        }
    }
    pub fn color(&self, t: f64, d: usize) -> [u8; 3] {
        match self {
            Source::Plan(p) => p.color(t, d),
            Source::Tracks(k) => k.tracks[d].color(t),
        }
    }
    /// Central-difference velocity. Exact for the piecewise polynomials used
    /// here up to O(h^2); `h` is 10 ms.
    pub fn velocity(&self, t: f64, d: usize) -> V3 {
        const H: f64 = 0.01;
        let (a, b) = (self.pos((t - H).max(0.0), d), self.pos((t + H).min(self.duration()), d));
        let span = (t + H).min(self.duration()) - (t - H).max(0.0);
        if span <= 0.0 {
            return [0.0; 3];
        }
        std::array::from_fn(|k| (b[k] - a[k]) / span)
    }
    /// Writes every drone's position (x, y, z as f32) and colour (r, g, b) at `t`.
    pub fn fill(&self, t: f64, pos: &mut [f32], col: &mut [u8]) {
        let n = self.n();
        assert!(pos.len() >= n * 3 && col.len() >= n * 3);
        match self {
            Source::Plan(p) => p.fill(t, pos, col),
            Source::Tracks(k) => {
                for (d, tr) in k.tracks.iter().enumerate() {
                    let (q, c) = (tr.pos(t), tr.color(t));
                    for a in 0..3 {
                        pos[d * 3 + a] = q[a] as f32;
                        col[d * 3 + a] = c[a];
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use light::{LightKind, Painter};
    use motion::{Motion, MotionKind};

    pub fn tiny() -> Plan {
        let n = 3;
        let pads: Vec<[f32; 3]> = (0..n).map(|i| [i as f32 * 4.0, 0.0, 0.0]).collect();
        let air = pads.iter().map(|p| [p[0], p[1], 10.0]).collect();
        let stage = Stage {
            center: [4.0, 0.0, 30.0],
            size: 10.0,
            motion: Motion { kind: MotionKind::Spin, amount: 0.5, cycles: 1.0 },
            painter: Painter { kind: LightKind::Twinkle, a: [255.0, 0.0, 0.0], b: [0.0, 0.0, 255.0], speed: 1.0 },
            points: vec![[0.0, 0.0, 30.0], [4.0, 0.0, 34.0], [8.0, 0.0, 30.0]],
            norm: vec![[-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]],
            colors: None,
            slot: vec![2, 0, 1],
        };
        let p = |kind, start, end| Piece { kind, start, end, r: 0.3, scene: 0, swirl: 0.0, dark: false };
        Plan {
            n,
            pads,
            air,
            land: vec![1, 2, 0],
            stages: vec![stage],
            pieces: vec![
                p(PieceKind::Takeoff, 0.0, 5.0),
                Piece { swirl: 1.0, dark: true, ..p(PieceKind::Travel, 5.0, 15.0) },
                p(PieceKind::Hold, 15.0, 25.0),
                p(PieceKind::Return, 25.0, 35.0),
                p(PieceKind::Landing, 35.0, 40.0),
            ],
        }
    }

    #[test]
    fn plan_round_trips_and_evaluates_identically() {
        let src = Source::Plan(tiny());
        let back = codec::decode(&codec::encode(&src)).unwrap();
        assert_eq!(back, src);
        let (mut a, mut b) = (vec![0f32; 9], vec![0u8; 9]);
        for k in 0..400 {
            let t = k as f64 * 0.1;
            back.fill(t, &mut a, &mut b);
            for d in 0..3 {
                assert_eq!(src.pos(t, d).map(|x| x as f32), [a[d * 3], a[d * 3 + 1], a[d * 3 + 2]]);
                assert_eq!(src.color(t, d), [b[d * 3], b[d * 3 + 1], b[d * 3 + 2]]);
            }
        }
        // Starts on its pad, ends on the pad it was assigned to land on.
        assert_eq!(src.pos(0.0, 0), [0.0, 0.0, 0.0]);
        assert_eq!(src.pos(40.0, 0), [4.0, 0.0, 0.0]);
    }

    #[test]
    fn decoder_refuses_damage_without_panicking() {
        let bytes = codec::encode(&Source::Plan(tiny()));
        for cut in [0, 3, 9, 40, bytes.len() - 1] {
            assert!(codec::decode(&bytes[..cut]).is_err());
        }
        for i in (8..bytes.len()).step_by(7) {
            let mut b = bytes.clone();
            b[i] = 0xff;
            let _ = codec::decode(&b);
        }
    }
}
