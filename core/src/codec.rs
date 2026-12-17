//! Binary form of a [`Source`], sent once to the viewer's WebAssembly
//! evaluator. Little endian, versioned; any change here must bump `VERSION`
//! and the decoder in `wasm/`.

use crate::Source;
use crate::light::{LightKind, Painter};
use crate::motion::{Motion, MotionKind};
use crate::plan::{Piece, PieceKind, Plan, Stage};
use crate::track::{Track, Tracks};

pub const MAGIC: &[u8; 4] = b"DSHW";
pub const VERSION: u32 = 1;

struct W(Vec<u8>);
impl W {
    fn u8(&mut self, v: u8) { self.0.push(v) }
    fn u16(&mut self, v: u16) { self.0.extend(v.to_le_bytes()) }
    fn u32(&mut self, v: u32) { self.0.extend(v.to_le_bytes()) }
    fn f32(&mut self, v: f32) { self.0.extend(v.to_le_bytes()) }
    fn f64(&mut self, v: f64) { self.0.extend(v.to_le_bytes()) }
    fn v3(&mut self, v: &[f32; 3]) { v.iter().for_each(|x| self.f32(*x)) }
    fn d3(&mut self, v: &[f64; 3]) { v.iter().for_each(|x| self.f64(*x)) }
    fn len(&mut self, n: usize) { self.u32(n as u32) }
}

struct R<'a>(&'a [u8], usize);
impl R<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let s = self.0.get(self.1..self.1 + n).ok_or("show data ends early")?;
        self.1 += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> { Ok(self.take(1)?[0]) }
    fn u16(&mut self) -> Result<u16, String> { Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap())) }
    fn u32(&mut self) -> Result<u32, String> { Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap())) }
    fn f32(&mut self) -> Result<f32, String> { Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap())) }
    fn f64(&mut self) -> Result<f64, String> { Ok(f64::from_le_bytes(self.take(8)?.try_into().unwrap())) }
    fn v3(&mut self) -> Result<[f32; 3], String> { Ok([self.f32()?, self.f32()?, self.f32()?]) }
    fn d3(&mut self) -> Result<[f64; 3], String> { Ok([self.f64()?, self.f64()?, self.f64()?]) }
    /// A count, refused when it cannot fit in what is left.
    fn len(&mut self, unit: usize) -> Result<usize, String> {
        let n = self.u32()? as usize;
        if n.saturating_mul(unit) > self.0.len() - self.1 {
            return Err("show data count is larger than the data".into());
        }
        Ok(n)
    }
    fn many<T>(&mut self, unit: usize, mut f: impl FnMut(&mut Self) -> Result<T, String>) -> Result<Vec<T>, String> {
        let n = self.len(unit)?;
        (0..n).map(|_| f(self)).collect()
    }
}

pub fn encode(src: &Source) -> Vec<u8> {
    let mut w = W(Vec::new());
    w.0.extend(MAGIC);
    w.u32(VERSION);
    match src {
        Source::Plan(p) => {
            w.u8(0);
            w.len(p.n);
            w.len(p.pads.len());
            p.pads.iter().for_each(|v| w.v3(v));
            w.len(p.air.len());
            p.air.iter().for_each(|v| w.v3(v));
            w.len(p.land.len());
            p.land.iter().for_each(|v| w.u32(*v));
            w.len(p.stages.len());
            for s in &p.stages {
                w.d3(&s.center);
                w.f64(s.size);
                w.u8(s.motion.kind as u8);
                w.f64(s.motion.amount);
                w.f64(s.motion.cycles);
                w.u8(s.painter.kind as u8);
                w.d3(&s.painter.a);
                w.d3(&s.painter.b);
                w.f64(s.painter.speed);
                w.len(s.points.len());
                s.points.iter().for_each(|v| w.v3(v));
                w.len(s.norm.len());
                s.norm.iter().for_each(|v| w.v3(v));
                match &s.colors {
                    Some(c) => {
                        w.u8(1);
                        w.len(c.len());
                        c.iter().for_each(|v| w.0.extend(v));
                    }
                    None => w.u8(0),
                }
                w.len(s.slot.len());
                s.slot.iter().for_each(|v| w.u32(*v));
            }
            w.len(p.pieces.len());
            for c in &p.pieces {
                w.u8(c.kind as u8);
                w.u16(c.scene);
                w.f64(c.start);
                w.f64(c.end);
                w.f64(c.r);
                w.f64(c.swirl);
                w.u8(c.dark as u8);
            }
        }
        Source::Tracks(t) => {
            w.u8(1);
            w.len(t.tracks.len());
            for tr in &t.tracks {
                w.len(tr.t.len());
                for k in 0..tr.t.len() {
                    w.f32(tr.t[k]);
                    w.v3(&tr.p[k]);
                    w.v3(&tr.v[k]);
                }
                w.len(tr.ct.len());
                for k in 0..tr.ct.len() {
                    w.f32(tr.ct[k]);
                    w.0.extend(tr.c[k]);
                }
            }
        }
    }
    w.0
}

pub fn decode(b: &[u8]) -> Result<Source, String> {
    let mut r = R(b, 0);
    if r.take(4)? != MAGIC {
        return Err("not Drone Studio show data".into());
    }
    let v = r.u32()?;
    if v != VERSION {
        return Err(format!("show data version {v}, expected {VERSION}"));
    }
    let src = match r.u8()? {
        0 => {
            let n = r.u32()? as usize;
            let pads = r.many(12, |r| r.v3())?;
            let air = r.many(12, |r| r.v3())?;
            let land = r.many(4, |r| r.u32())?;
            let stages = r.many(80, |r| {
                let center = r.d3()?;
                let size = r.f64()?;
                let kind = MotionKind::from_u8(r.u8()?).ok_or("unknown motion")?;
                let motion = Motion { kind, amount: r.f64()?, cycles: r.f64()? };
                let lk = LightKind::from_u8(r.u8()?).ok_or("unknown light")?;
                let painter = Painter { kind: lk, a: r.d3()?, b: r.d3()?, speed: r.f64()? };
                let points = r.many(12, |r| r.v3())?;
                let norm = r.many(12, |r| r.v3())?;
                let colors = match r.u8()? {
                    0 => None,
                    _ => Some(r.many(3, |r| Ok([r.u8()?, r.u8()?, r.u8()?]))?),
                };
                let slot = r.many(4, |r| r.u32())?;
                Ok(Stage { center, size, motion, painter, points, norm, colors, slot })
            })?;
            let pieces = r.many(36, |r| {
                let kind = PieceKind::from_u8(r.u8()?).ok_or("unknown piece")?;
                Ok(Piece { kind, scene: r.u16()?, start: r.f64()?, end: r.f64()?, r: r.f64()?, swirl: r.f64()?, dark: r.u8()? != 0 })
            })?;
            let plan = Plan { n, pads, air, land, stages, pieces };
            check(&plan)?;
            Source::Plan(plan)
        }
        1 => Source::Tracks(Tracks {
            tracks: r.many(8, |r| {
                let mut tr = Track::default();
                for _ in 0..r.len(28)? {
                    tr.t.push(r.f32()?);
                    tr.p.push(r.v3()?);
                    tr.v.push(r.v3()?);
                }
                for _ in 0..r.len(7)? {
                    tr.ct.push(r.f32()?);
                    tr.c.push([r.u8()?, r.u8()?, r.u8()?]);
                }
                Ok(tr)
            })?,
        }),
        k => return Err(format!("unknown show source {k}")),
    };
    if r.1 != b.len() {
        return Err("trailing bytes after show data".into());
    }
    Ok(src)
}

/// Every index used during evaluation is in range, so a decoded plan can
/// never panic in the viewer.
fn check(p: &Plan) -> Result<(), String> {
    let n = p.n;
    if p.pads.len() != n || p.air.len() != n || p.land.len() != n || p.pieces.is_empty() {
        return Err("plan arrays do not match the drone count".into());
    }
    if p.land.iter().any(|&l| l as usize >= n) {
        return Err("landing pad out of range".into());
    }
    for s in &p.stages {
        let m = s.points.len();
        if s.norm.len() != m || s.slot.len() != n || s.colors.as_ref().is_some_and(|c| c.len() != m) {
            return Err("formation arrays do not match".into());
        }
        if s.slot.iter().any(|&i| i as usize >= m) {
            return Err("formation slot out of range".into());
        }
    }
    for c in &p.pieces {
        let needs = matches!(c.kind, PieceKind::Travel | PieceKind::Hold);
        if needs && c.scene as usize >= p.stages.len() || c.kind == PieceKind::Return && p.stages.is_empty() {
            return Err("piece refers to a missing formation".into());
        }
    }
    Ok(())
}
