use crate::math::{V3, ease, rotate_z};
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum MotionKind {
    Still = 0,
    Spin = 1,
    Wave = 2,
    Breathe = 3,
    Drift = 4,
}

impl MotionKind {
    pub fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            0 => Self::Still,
            1 => Self::Spin,
            2 => Self::Wave,
            3 => Self::Breathe,
            4 => Self::Drift,
            _ => return None,
        })
    }
}

/// Motion of a formation while it is held. `amount` is turns for spin,
/// metres for wave and drift, percent for breathe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    pub kind: MotionKind,
    pub amount: f64,
    pub cycles: f64,
}

impl Motion {
    pub const STILL: Motion = Motion { kind: MotionKind::Still, amount: 0.0, cycles: 1.0 };

    /// Where formation point `p` is at progress `u` (0..1) of the hold.
    pub fn apply(&self, p: V3, center: &V3, size: f64, u: f64) -> V3 {
        let cycles = self.cycles.round().max(1.0);
        match self.kind {
            MotionKind::Still => p,
            MotionKind::Spin => {
                let q = rotate_z(&[p[0] - center[0], p[1] - center[1], 0.0], TAU * self.amount * ease(u));
                [q[0] + center[0], q[1] + center[1], p[2]]
            }
            MotionKind::Wave => {
                let env = (PI * u).sin().powi(2);
                let phase = (p[0] - center[0]) / size.max(1.0) * 1.5 * TAU - TAU * cycles * u;
                [p[0], p[1], p[2] + self.amount * env * phase.sin()]
            }
            MotionKind::Breathe => {
                let k = 1.0 + self.amount.abs() / 100.0 * (PI * cycles * u).sin().powi(2);
                std::array::from_fn(|a| center[a] + (p[a] - center[a]) * k)
            }
            MotionKind::Drift => {
                let a = TAU * cycles * ease(u);
                [p[0] + self.amount * a.sin(), p[1], p[2] + self.amount.abs() * 0.5 * (1.0 - a.cos())]
            }
        }
    }
}
