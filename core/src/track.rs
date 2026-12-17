//! Per-drone keyframes, and the file a drone flies by itself.
//!
//! Positions are cubic Hermite splines (time, position, velocity at each
//! key); colours fade linearly between keys. The same arithmetic runs in the
//! ArduPilot Lua player (`onboard/show_player.lua`); the contract test in the
//! main crate checks that both give the same answer.

use crate::math::V3;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub t: Vec<f32>,
    pub p: Vec<[f32; 3]>,
    pub v: Vec<[f32; 3]>,
    /// Colour keys: time and colour. Two keys at the same time make a step.
    pub ct: Vec<f32>,
    pub c: Vec<[u8; 3]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tracks {
    pub tracks: Vec<Track>,
}

impl Tracks {
    pub fn duration(&self) -> f64 {
        self.tracks.iter().map(|t| t.duration()).fold(0.0, f64::max)
    }
}

/// Last index `i` with `keys[i] <= t`, clamped to the valid range.
fn seek(keys: &[f32], t: f64) -> usize {
    keys.partition_point(|&k| (k as f64) <= t).saturating_sub(1)
}

/// Hermite interpolation of one axis between keys at `t0` and `t1`.
pub fn hermite(t0: f64, p0: f64, v0: f64, t1: f64, p1: f64, v1: f64, t: f64) -> f64 {
    let h = t1 - t0;
    if h <= 0.0 {
        return p1;
    }
    let s = ((t - t0) / h).clamp(0.0, 1.0);
    let (s2, s3) = (s * s, s * s * s);
    (2.0 * s3 - 3.0 * s2 + 1.0) * p0 + (s3 - 2.0 * s2 + s) * h * v0 + (-2.0 * s3 + 3.0 * s2) * p1 + (s3 - s2) * h * v1
}

impl Track {
    pub fn duration(&self) -> f64 {
        let a = self.t.last().copied().unwrap_or(0.0);
        let b = self.ct.last().copied().unwrap_or(0.0);
        a.max(b) as f64
    }

    pub fn pos(&self, t: f64) -> V3 {
        if self.t.is_empty() {
            return [0.0; 3];
        }
        let i = seek(&self.t, t);
        if i + 1 >= self.t.len() || t <= self.t[0] as f64 {
            return self.p[i].map(|x| x as f64);
        }
        let (t0, t1) = (self.t[i] as f64, self.t[i + 1] as f64);
        std::array::from_fn(|a| {
            hermite(t0, self.p[i][a] as f64, self.v[i][a] as f64, t1, self.p[i + 1][a] as f64, self.v[i + 1][a] as f64, t)
        })
    }

    /// Largest jerk along the spline, horizontal and vertical, m/s³. A cubic
    /// has constant jerk within each segment; this is what a player that
    /// flies the keys (with acceleration fed forward) asks of the autopilot.
    pub fn max_jerk(&self) -> [f64; 2] {
        let mut out = [0.0f64; 2];
        for i in 1..self.t.len() {
            let h = (self.t[i] - self.t[i - 1]) as f64;
            if h <= 0.0 {
                continue;
            }
            let j: [f64; 3] = std::array::from_fn(|a| {
                let (p0, p1) = (self.p[i - 1][a] as f64, self.p[i][a] as f64);
                let (v0, v1) = (self.v[i - 1][a] as f64, self.v[i][a] as f64);
                (12.0 * (p0 - p1) + 6.0 * h * (v0 + v1)) / (h * h * h)
            });
            out[0] = out[0].max(j[0].hypot(j[1]));
            out[1] = out[1].max(j[2].abs());
        }
        out
    }

    pub fn color(&self, t: f64) -> [u8; 3] {
        if self.ct.is_empty() {
            return [0; 3];
        }
        let i = seek(&self.ct, t);
        if i + 1 >= self.ct.len() || t <= self.ct[0] as f64 {
            return self.c[i];
        }
        let (t0, t1) = (self.ct[i] as f64, self.ct[i + 1] as f64);
        if t1 <= t0 {
            return self.c[i + 1];
        }
        let s = (t - t0) / (t1 - t0);
        std::array::from_fn(|k| (self.c[i][k] as f64 + (self.c[i + 1][k] as f64 - self.c[i][k] as f64) * s).round() as u8)
    }

    /// Keyframes reproducing `pos`/`color` on `[0, end]` to within `tol`
    /// metres (checked at three points inside every key interval) and 3
    /// colour units. Keys are always placed at `breaks` (where the motion
    /// law changes). Returns the track and the largest error measured.
    pub fn fit(pos: impl Fn(f64) -> V3, color: impl Fn(f64) -> [u8; 3], end: f64, breaks: &[f64], tol: f64) -> (Track, f64) {
        let vel = |t: f64| {
            let h = 1e-3;
            let (a, b) = ((t - h).max(0.0), (t + h).min(end));
            let (p, q) = (pos(a), pos(b));
            std::array::from_fn::<f64, 3, _>(|k| if b > a { (q[k] - p[k]) / (b - a) } else { 0.0 })
        };
        let mut cuts: Vec<f64> = breaks.iter().copied().filter(|&b| b > 0.0 && b < end).collect();
        cuts.push(0.0);
        cuts.push(end);
        cuts.sort_by(f64::total_cmp);
        cuts.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
        // Start with keys at most 1 s apart, then split where the error is too big.
        let mut keys = vec![];
        for w in cuts.windows(2) {
            let k = ((w[1] - w[0]) / 1.0).ceil().max(1.0) as usize;
            for j in 0..k {
                keys.push(w[0] + (w[1] - w[0]) * j as f64 / k as f64);
            }
        }
        keys.push(end);
        let mut tr = Track::default();
        let key = |t: f64| (t as f32, pos(t).map(|x| x as f32), vel(t).map(|x| x as f32));
        let mut worst = 0.0f64;
        let mut i = 0;
        let mut ks: Vec<(f32, [f32; 3], [f32; 3])> = keys.iter().map(|&t| key(t)).collect();
        while i + 1 < ks.len() {
            let (a, b) = (ks[i], ks[i + 1]);
            let (t0, t1) = (a.0 as f64, b.0 as f64);
            let mut err = 0.0f64;
            for s in [0.25, 0.5, 0.75] {
                let t = t0 + (t1 - t0) * s;
                let want = pos(t);
                let e = (0..3)
                    .map(|k| (hermite(t0, a.1[k] as f64, a.2[k] as f64, t1, b.1[k] as f64, b.2[k] as f64, t) - want[k]).powi(2))
                    .sum::<f64>()
                    .sqrt();
                err = err.max(e);
            }
            if err > tol && t1 - t0 > 0.02 {
                ks.insert(i + 1, key((t0 + t1) / 2.0));
                continue;
            }
            worst = worst.max(err);
            i += 1;
        }
        for (t, p, v) in ks {
            tr.t.push(t);
            tr.p.push(p);
            tr.v.push(v);
        }
        // Colours: 20 Hz samples, refined wherever a straight fade between
        // neighbours misses the middle by more than 3 units, down to 2 ms, so
        // hard edges (chase, cuts) are found. Then keep a key only where a
        // straight fade from the last kept key would be off by more than 3.
        let off = |a: &(f64, [u8; 3]), b: &(f64, [u8; 3]), m: &(f64, [u8; 3])| {
            let s = (m.0 - a.0) / (b.0 - a.0);
            (0..3).map(|k| ((a.1[k] as f64 + (b.1[k] as f64 - a.1[k] as f64) * s) - m.1[k] as f64).abs()).fold(0.0, f64::max)
        };
        let n = (end * 20.0).ceil().max(1.0) as usize;
        let mut samples: Vec<(f64, [u8; 3])> = vec![(0.0, color(0.0))];
        for k in 1..=n {
            let b = end * k as f64 / n as f64;
            let mut stack = vec![(*samples.last().unwrap(), (b, color(b)))];
            while let Some((x, y)) = stack.pop() {
                let mt = (x.0 + y.0) / 2.0;
                let m = (mt, color(mt));
                if y.0 - x.0 > 0.002 && (off(&x, &y, &m) > 3.0 || x.1.iter().zip(&y.1).any(|(p, q)| p.abs_diff(*q) > 24)) {
                    stack.push((m, y));
                    stack.push((x, m));
                } else {
                    samples.push(y);
                }
            }
        }
        let mut kept = vec![0usize];
        let mut j = 1;
        while j < samples.len() {
            let a = samples[*kept.last().unwrap()];
            let fits = |e: usize| {
                let b = samples[e];
                b.0 > a.0 && samples[*kept.last().unwrap() + 1..e].iter().all(|m| off(&a, &b, m) <= 3.0)
            };
            if j + 1 < samples.len() && fits(j + 1) {
                j += 1;
            } else {
                kept.push(j);
                j += 1;
            }
        }
        if *kept.last().unwrap() != samples.len() - 1 {
            kept.push(samples.len() - 1);
        }
        for k in kept {
            tr.ct.push(samples[k].0 as f32);
            tr.c.push(samples[k].1);
        }
        (tr, worst)
    }
}

/// CRC-32 exactly as ArduPilot computes it for MAVFTP `CalcFileCRC32`
/// (`AP_Filesystem::crc32`: reflected polynomial 0xEDB88320, initial value
/// 0, no final XOR).
pub fn crc32_ardupilot(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in data {
        let mut c = (crc ^ b as u32) & 0xff;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        crc = c ^ (crc >> 8);
    }
    crc
}

/// Where a show's coordinate frame sits on Earth, for the onboard player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    /// Show origin, degrees * 1e7.
    pub lat_e7: i32,
    pub lon_e7: i32,
    /// Compass azimuth of the show's +y axis, degrees.
    pub heading: f32,
}

pub const ONBOARD_MAGIC: &[u8; 4] = b"DSTR";
pub const ONBOARD_VERSION: u16 = 1;
pub const ONBOARD_HEADER: usize = 40;
pub const ONBOARD_KEY: usize = 28;
pub const ONBOARD_COLOR: usize = 8;

/// Onboard file, little endian, read by `onboard/show_player.lua`:
///
/// ```text
/// 0  "DSTR"   4  u16 version   6  u16 flags (0)
/// 8  u32 drone index           12 u32 key count K
/// 16 u32 colour key count C    20 f32 duration (s)
/// 24 i32 origin lat * 1e7      28 i32 origin lon * 1e7
/// 32 f32 heading of +y (deg)   36 f32 pad x, unused (0)
/// 40 K x (f32 t, f32 x, y, z, f32 vx, vy, vz)    28 bytes each
///    C x (f32 t, u8 r, g, b, u8 0)                8 bytes each
///    u32 CRC-32 (ArduPilot variant) of all bytes before it
/// ```
/// Positions are in the show frame: x right of the audience, y away from
/// it, z up, metres from the origin at ground level.
pub fn encode_onboard(index: u32, anchor: &Anchor, tr: &Track) -> Vec<u8> {
    let mut o = Vec::with_capacity(ONBOARD_HEADER + tr.t.len() * ONBOARD_KEY + tr.ct.len() * ONBOARD_COLOR + 4);
    o.extend(ONBOARD_MAGIC);
    o.extend(ONBOARD_VERSION.to_le_bytes());
    o.extend(0u16.to_le_bytes());
    o.extend(index.to_le_bytes());
    o.extend((tr.t.len() as u32).to_le_bytes());
    o.extend((tr.ct.len() as u32).to_le_bytes());
    o.extend((tr.duration() as f32).to_le_bytes());
    o.extend(anchor.lat_e7.to_le_bytes());
    o.extend(anchor.lon_e7.to_le_bytes());
    o.extend(anchor.heading.to_le_bytes());
    o.extend(0f32.to_le_bytes());
    for k in 0..tr.t.len() {
        o.extend(tr.t[k].to_le_bytes());
        for x in tr.p[k].iter().chain(&tr.v[k]) {
            o.extend(x.to_le_bytes());
        }
    }
    for k in 0..tr.ct.len() {
        o.extend(tr.ct[k].to_le_bytes());
        o.extend(tr.c[k]);
        o.push(0);
    }
    let crc = crc32_ardupilot(&o);
    o.extend(crc.to_le_bytes());
    o
}

pub fn decode_onboard(b: &[u8]) -> Result<(u32, Anchor, Track), String> {
    let r32 = |o: usize| -> Result<[u8; 4], String> { b.get(o..o + 4).map(|s| s.try_into().unwrap()).ok_or("file too short".into()) };
    let u = |o| r32(o).map(u32::from_le_bytes);
    let f = |o| r32(o).map(f32::from_le_bytes);
    if b.len() < ONBOARD_HEADER + 4 || &b[..4] != ONBOARD_MAGIC {
        return Err("not an onboard show file".into());
    }
    if u16::from_le_bytes([b[4], b[5]]) != ONBOARD_VERSION {
        return Err("unsupported onboard file version".into());
    }
    let (k, c) = (u(12)? as usize, u(16)? as usize);
    let body = ONBOARD_HEADER + k * ONBOARD_KEY + c * ONBOARD_COLOR;
    if b.len() != body + 4 {
        return Err("onboard file length does not match its counts".into());
    }
    if crc32_ardupilot(&b[..body]) != u(body)? {
        return Err("onboard file CRC mismatch".into());
    }
    let anchor = Anchor { lat_e7: u(24)? as i32, lon_e7: u(28)? as i32, heading: f(32)? };
    let mut tr = Track::default();
    for i in 0..k {
        let o = ONBOARD_HEADER + i * ONBOARD_KEY;
        tr.t.push(f(o)?);
        tr.p.push([f(o + 4)?, f(o + 8)?, f(o + 12)?]);
        tr.v.push([f(o + 16)?, f(o + 20)?, f(o + 24)?]);
    }
    for i in 0..c {
        let o = ONBOARD_HEADER + k * ONBOARD_KEY + i * ONBOARD_COLOR;
        tr.ct.push(f(o)?);
        tr.c.push([b[o + 4], b[o + 5], b[o + 6]]);
    }
    Ok((u(8)?, anchor, tr))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_ardupilot_table_variant() {
        // Reference value computed with ArduPilot's crc32_tab loop, crc = 0.
        assert_eq!(crc32_ardupilot(b""), 0);
        assert_eq!(crc32_ardupilot(b"123456789"), 0x2DFD2D88);
    }

    #[test]
    fn max_jerk_of_one_cubic_segment() {
        // Rest to rest over 1 m in 2 s: x = 3s² - 2s³ with s = t/2, so
        // x''' = -12 / 2³ = -1.5 m/s³ throughout.
        let tr = Track { t: vec![0.0, 2.0], p: vec![[0.0, 0.0, 0.0], [0.0, 0.0, 1.0]], v: vec![[0.0; 3]; 2], ..Default::default() };
        assert_eq!(tr.max_jerk(), [0.0, 1.5]);
        let tr = Track { t: vec![0.0, 2.0], p: vec![[0.0; 3], [0.6, 0.8, 0.0]], v: vec![[0.0; 3]; 2], ..Default::default() };
        assert!((tr.max_jerk()[0] - 1.5).abs() < 1e-6);
    }

    #[test]
    fn fit_reproduces_a_curved_path() {
        let pos = |t: f64| [10.0 * (t * 0.7).sin(), 3.0 * t, 20.0 + 5.0 * (t * 1.3).cos()];
        let col = |t: f64| [(t * 20.0) as u8, 0, 255];
        let (tr, worst) = Track::fit(pos, col, 10.0, &[3.0], 0.02);
        assert!(worst <= 0.02, "worst {worst}");
        for k in 0..=1000 {
            let t = k as f64 / 100.0;
            let (a, b) = (tr.pos(t), pos(t));
            let e = (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt();
            assert!(e < 0.03, "t {t}: {e}");
            assert!((tr.color(t)[0] as i32 - col(t)[0] as i32).abs() <= 4);
        }
        let file = encode_onboard(5, &Anchor { lat_e7: -62_000_000, lon_e7: 1_068_000_000, heading: 30.0 }, &tr);
        let (i, a, back) = decode_onboard(&file).unwrap();
        assert_eq!((i, a.heading), (5, 30.0));
        assert_eq!(back, tr);
        let mut bad = file.clone();
        bad[50] ^= 1;
        assert!(decode_onboard(&bad).is_err());
    }
}
