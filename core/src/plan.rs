//! A designed show: formations plus the pieces of motion that join them.

use crate::WARM;
use crate::light::{Painter, Rgb, mix, to_u8};
use crate::math::{V3, cruise, ease, f64x3, lerp3, rotate_z};
use crate::motion::Motion;
use std::f64::consts::TAU;

/// One formation and how drones are seated in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    pub center: V3,
    pub size: f64,
    pub motion: Motion,
    pub painter: Painter,
    /// Formation points, in formation order.
    pub points: Vec<[f32; 3]>,
    /// Points normalised to -1..1, for light effects.
    pub norm: Vec<[f32; 3]>,
    /// Per-point colour from an image, if the formation came from one.
    pub colors: Option<Vec<[u8; 3]>>,
    /// `slot[d]` is the formation point drone `d` occupies.
    pub slot: Vec<u32>,
}

impl Stage {
    pub fn pos(&self, d: usize, u: f64) -> V3 {
        let i = self.slot[d] as usize;
        self.motion.apply(f64x3(&self.points[i]), &self.center, self.size, u)
    }
    pub fn color(&self, d: usize, t: f64) -> Rgb {
        let i = self.slot[d] as usize;
        let own = self.colors.as_ref().map(|c| c[i].map(|v| v as f64));
        self.painter.at(i, &f64x3(&self.norm[i]), own, t)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PieceKind {
    /// Straight up from the pad to takeoff altitude.
    Takeoff = 0,
    /// From the previous formation (or the takeoff altitude) to `scene`.
    Travel = 1,
    /// Holding formation `scene`, with its motion.
    Hold = 2,
    /// From the last formation back above a landing pad.
    Return = 3,
    /// Hovering at takeoff altitude (a show with no formations).
    Hover = 4,
    /// Straight down onto the landing pad.
    Landing = 5,
}

impl PieceKind {
    pub fn from_u8(v: u8) -> Option<Self> {
        use PieceKind::*;
        [Takeoff, Travel, Hold, Return, Hover, Landing].get(v as usize).copied()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub kind: PieceKind,
    pub start: f64,
    pub end: f64,
    /// Ramp width of the cruise profile.
    pub r: f64,
    /// Formation index for `Travel` and `Hold`.
    pub scene: u16,
    /// Whole turns of rigid rotation during a `Travel`.
    pub swirl: f64,
    /// Lights go dark in the middle of a `Travel`.
    pub dark: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub n: usize,
    /// Takeoff pad of each drone.
    pub pads: Vec<[f32; 3]>,
    /// Point above each pad at takeoff altitude.
    pub air: Vec<[f32; 3]>,
    /// Pad each drone lands on (an index into `pads`).
    pub land: Vec<u32>,
    pub stages: Vec<Stage>,
    pub pieces: Vec<Piece>,
}

impl Plan {
    pub fn duration(&self) -> f64 {
        self.pieces.last().map_or(0.0, |p| p.end)
    }

    /// The piece playing at `t` (the first or last one outside the show).
    pub fn piece_at(&self, t: f64) -> &Piece {
        let k = self.pieces.partition_point(|p| p.end <= t);
        &self.pieces[k.min(self.pieces.len() - 1)]
    }

    fn progress(p: &Piece, t: f64) -> f64 {
        if p.end > p.start { ((t - p.start) / (p.end - p.start)).clamp(0.0, 1.0) } else { 1.0 }
    }

    /// Position of drone `d` at progress `u` of piece `p`.
    pub fn piece_pos(&self, p: &Piece, d: usize, u: f64) -> V3 {
        let air = |i: usize| f64x3(&self.air[i]);
        let pad = |i: usize| f64x3(&self.pads[i]);
        let last = || self.stages.last().expect("return needs a formation");
        match p.kind {
            PieceKind::Takeoff => lerp3(&pad(d), &air(d), cruise(p.r, u)),
            PieceKind::Travel => {
                let k = p.scene as usize;
                let st = &self.stages[k];
                let from = if k == 0 { air(d) } else { self.stages[k - 1].pos(d, 1.0) };
                let e = cruise(p.r, u);
                let q = lerp3(&from, &st.pos(d, 0.0), e);
                if p.swirl == 0.0 {
                    return q;
                }
                // Rigid rotation about an axis that moves along: distances
                // between drones do not change.
                let c0 = if k == 0 { [0.0; 3] } else { self.stages[k - 1].center };
                let c = lerp3(&c0, &st.center, e);
                let w = rotate_z(&[q[0] - c[0], q[1] - c[1], 0.0], p.swirl * TAU * e);
                [w[0] + c[0], w[1] + c[1], q[2]]
            }
            PieceKind::Hold => self.stages[p.scene as usize].pos(d, u),
            PieceKind::Return => lerp3(&last().pos(d, 1.0), &air(self.land[d] as usize), cruise(p.r, u)),
            PieceKind::Hover => air(d),
            PieceKind::Landing => {
                let l = self.land[d] as usize;
                lerp3(&air(l), &pad(l), cruise(p.r, u))
            }
        }
    }

    pub fn piece_color(&self, p: &Piece, d: usize, u: f64, t: f64) -> Rgb {
        let off = [0.0; 3];
        match p.kind {
            PieceKind::Takeoff => mix(off, WARM, ease((u - 0.2) / 0.5)),
            PieceKind::Travel => {
                let k = p.scene as usize;
                let a = if k == 0 { WARM } else { self.stages[k - 1].color(d, t) };
                let b = self.stages[k].color(d, t);
                if p.dark {
                    if u < 0.5 { mix(a, off, ease(u / 0.15)) } else { mix(off, b, ease((u - 0.85) / 0.15)) }
                } else {
                    mix(a, b, ease(u))
                }
            }
            PieceKind::Hold => self.stages[p.scene as usize].color(d, t),
            PieceKind::Return => mix(self.stages.last().map_or(WARM, |s| s.color(d, t)), WARM, ease(u)),
            PieceKind::Hover => WARM,
            PieceKind::Landing => mix(WARM, off, ease((u - 0.7) / 0.3)),
        }
    }

    pub fn pos(&self, t: f64, d: usize) -> V3 {
        let p = self.piece_at(t);
        self.piece_pos(p, d, Self::progress(p, t))
    }

    pub fn color(&self, t: f64, d: usize) -> [u8; 3] {
        let p = self.piece_at(t);
        to_u8(self.piece_color(p, d, Self::progress(p, t), t))
    }

    pub fn fill(&self, t: f64, pos: &mut [f32], col: &mut [u8]) {
        let p = self.piece_at(t);
        let u = Self::progress(p, t);
        for d in 0..self.n {
            let q = self.piece_pos(p, d, u);
            let c = to_u8(self.piece_color(p, d, u, t));
            for a in 0..3 {
                pos[d * 3 + a] = q[a] as f32;
                col[d * 3 + a] = c[a];
            }
        }
    }
}
