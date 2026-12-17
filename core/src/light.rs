use crate::math::V3;
use std::f64::consts::{PI, TAU};

pub type Rgb = [f64; 3];

pub fn mix(a: Rgb, b: Rgb, s: f64) -> Rgb {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * s)
}

pub fn to_u8(c: Rgb) -> [u8; 3] {
    c.map(|v| v.clamp(0.0, 255.0).round() as u8)
}

fn hue(h: f64) -> Rgb {
    let h = h.rem_euclid(1.0) * 6.0;
    let f = |n: f64| {
        let k = (n + h).rem_euclid(6.0);
        255.0 * (1.0 - k.min(4.0 - k).clamp(0.0, 1.0))
    };
    [f(5.0), f(3.0), f(1.0)]
}

fn hash(a: u64, b: u64) -> f64 {
    let mut x = a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    x ^= x >> 29;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 32;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum LightKind {
    Solid = 0,
    Vertical = 1,
    Horizontal = 2,
    Radial = 3,
    Rainbow = 4,
    Twinkle = 5,
    Pulse = 6,
    Chase = 7,
    Image = 8,
}

impl LightKind {
    pub fn from_u8(v: u8) -> Option<Self> {
        use LightKind::*;
        [Solid, Vertical, Horizontal, Radial, Rainbow, Twinkle, Pulse, Chase, Image].get(v as usize).copied()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Painter {
    pub kind: LightKind,
    pub a: Rgb,
    pub b: Rgb,
    /// Cycles per second.
    pub speed: f64,
}

impl Painter {
    /// Colour of formation point `i` at time `t`; `q` is its position
    /// normalised to -1..1, `own` the colour an image gave it.
    pub fn at(&self, i: usize, q: &V3, own: Option<Rgb>, t: f64) -> Rgb {
        let cyc = t * self.speed;
        match self.kind {
            LightKind::Solid => self.a,
            LightKind::Vertical => mix(self.b, self.a, (q[2] + 1.0) / 2.0),
            LightKind::Horizontal => mix(self.a, self.b, (q[0] + 1.0) / 2.0),
            LightKind::Radial => {
                let r = ((q[0] * q[0] + q[1] * q[1] + q[2] * q[2]) / 1.5).sqrt().min(1.0);
                mix(self.a, self.b, 0.5 - 0.5 * ((r - cyc) * TAU).cos())
            }
            LightKind::Rainbow => hue(q[0] * 0.35 + q[2] * 0.15 - cyc),
            LightKind::Twinkle => {
                let slot = cyc * 2.0 + hash(i as u64, 7);
                let (k, f) = (slot.floor() as u64, slot.fract());
                let s = if hash(i as u64, k) > 0.55 { (f * PI).sin().powi(2) } else { 0.0 };
                mix(self.b, self.a, s)
            }
            LightKind::Pulse => mix(self.b, self.a, 0.5 + 0.5 * (cyc * TAU).cos()),
            LightKind::Chase => {
                let d = ((q[0] + 1.0) / 2.0 - cyc).rem_euclid(1.0);
                mix(self.b, self.a, (1.0 - d * 3.0).max(0.0))
            }
            LightKind::Image => own.unwrap_or(self.a),
        }
    }
}
