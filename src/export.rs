//! Ekspor dan impor: `.skyc` (Skybrush), CSV per drone.

use crate::choreo::bake::{Segment, Show};
use crate::model::{Limits, V3, Venue};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::io::{Cursor, Read, Write};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

/// Memilih titik kunci sehingga interpolasi linear meleset paling banyak `eps`.
fn keyframes<const N: usize>(v: &[[f64; N]], eps: f64) -> Vec<usize> {
    let mut keep = vec![false; v.len()];
    let last = v.len() - 1;
    (keep[0], keep[last]) = (true, true);
    let mut stack = vec![(0, last)];
    while let Some((a, b)) = stack.pop() {
        let mut worst = (eps, 0);
        for i in a + 1..b {
            let s = (i - a) as f64 / (b - a) as f64;
            let e = (0..N).map(|k| (v[a][k] + (v[b][k] - v[a][k]) * s - v[i][k]).powi(2)).sum::<f64>().sqrt();
            if e > worst.0 {
                worst = (e, i);
            }
        }
        if worst.1 > 0 {
            keep[worst.1] = true;
            stack.extend([(a, worst.1), (worst.1, b)]);
        }
    }
    (0..v.len()).filter(|&i| keep[i]).collect()
}

fn r3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 128 {
        out.push(v as u8 | 128);
        v >>= 7;
    }
    out.push(v as u8);
}

/// Program lampu Skybrush: satuan waktu 1/50 detik.
fn light_program(show: &Show, d: usize) -> Vec<u8> {
    let c: Vec<[f64; 3]> = (0..show.frames)
        .map(|f| std::array::from_fn(|k| show.col[(f * show.n + d) * 3 + k] as f64))
        .collect();
    let keys = keyframes(&c, 8.0);
    let mut out = vec![0x04, c[0][0] as u8, c[0][1] as u8, c[0][2] as u8, 0];
    for w in keys.windows(2) {
        // Dihitung dari waktu absolut agar pembulatan tidak menumpuk.
        let tick = |f: usize| (f as f64 / show.rate * 50.0).round() as u64;
        let dur = tick(w[1]) - tick(w[0]);
        let (a, b) = (c[w[0]], c[w[1]]);
        if a == b {
            out.push(0x02);
        } else {
            out.extend([0x08, b[0] as u8, b[1] as u8, b[2] as u8]);
        }
        varint(&mut out, dur);
    }
    out.push(0);
    out
}

pub fn skyc(show: &Show) -> anyhow::Result<Vec<u8>> {
    let files: Vec<(Value, String, String)> = (0..show.n)
        .into_par_iter()
        .map(|d| {
            let p: Vec<V3> = (0..show.frames).map(|f| show.frame_pos(f, d)).collect();
            let pts: Vec<Value> = keyframes(&p, 0.02)
                .into_iter()
                .map(|f| json!([r3(f as f64 / show.rate), p[f].map(r3), []]))
                .collect();
            let name = format!("drone_{:04}", d + 1);
            let dir = format!("./drones/{name}");
            let entry = json!({ "type": "generic", "settings": {
                "name": name,
                "home": p[0].map(r3),
                "landAt": p[show.frames - 1].map(r3),
                "trajectory": { "$ref": format!("{dir}/trajectory.json#") },
                "lights": { "$ref": format!("{dir}/lights.json#") },
            }});
            let traj = json!({ "version": 1, "points": pts, "takeoffTime": 0 });
            let lights = json!({ "version": 1, "data": B64.encode(light_program(show, d)) });
            (entry, traj.to_string(), lights.to_string())
        })
        .collect();
    let l = &show.limits;
    let mut env = json!({ "type": "outdoor" });
    if show.venue.is_set() {
        // Skybrush mengacu ke sumbu X, kita ke sumbu Y (90 derajat lebih kecil).
        env["location"] = json!({
            "origin": [show.venue.lon, show.venue.lat],
            "orientation": (show.venue.heading + 90.0).rem_euclid(360.0),
        });
    }
    let spec = json!({
        "version": 1,
        "settings": {
            "cues": { "version": 1, "items": show.segments.iter()
                .map(|s| json!({ "time": r3(s.start), "name": s.name })).collect::<Vec<_>>() },
            "validation": {
                "maxAltitude": l.max_altitude, "maxVelocityXY": l.max_speed_xy,
                "maxVelocityZ": l.max_speed_down, "maxVelocityZUp": l.max_speed_up,
                "maxAccelerationXY": l.max_acceleration, "maxAccelerationZ": l.max_acceleration,
                "minDistance": l.min_distance, "minNavAltitude": l.min_altitude.min(2.5),
            },
        },
        "swarm": { "drones": files.iter().map(|f| f.0.clone()).collect::<Vec<_>>() },
        "environment": env,
        "meta": { "title": show.name },
        "media": {},
    });
    let mut zip = ZipWriter::new(Cursor::new(vec![]));
    let opt = SimpleFileOptions::default();
    zip.start_file("show.json", opt)?;
    zip.write_all(spec.to_string().as_bytes())?;
    for (d, (_, t, l)) in files.iter().enumerate() {
        for (name, body) in [("trajectory", t), ("lights", l)] {
            zip.start_file(format!("drones/drone_{:04}/{name}.json", d + 1), opt)?;
            zip.write_all(body.as_bytes())?;
        }
    }
    Ok(zip.finish()?.into_inner())
}

/// Satu CSV per drone: waktu, posisi ENU pertunjukan, kecepatan, GPS, warna.
pub fn csv(show: &Show) -> anyhow::Result<Vec<u8>> {
    let gps = show.venue.is_set();
    let files: Vec<String> = (0..show.n)
        .into_par_iter()
        .map(|d| {
            let mut s = String::from("t,x,y,z,vx,vy,vz,lat,lon,red,green,blue\n");
            for f in 0..show.frames {
                let t = f as f64 / show.rate;
                let (p, v, c) = (show.frame_pos(f, d), show.velocity(t, d), show.color(t, d));
                let g = if gps {
                    let (a, b) = show.venue.to_gps(p[0], p[1]);
                    format!("{a:.8},{b:.8}")
                } else {
                    ",".into()
                };
                s += &format!(
                    "{t:.2},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{g},{},{},{}\n",
                    p[0], p[1], p[2], v[0], v[1], v[2], c[0], c[1], c[2]
                );
            }
            s
        })
        .collect();
    let mut zip = ZipWriter::new(Cursor::new(vec![]));
    for (d, f) in files.iter().enumerate() {
        zip.start_file(format!("drone_{:04}.csv", d + 1), SimpleFileOptions::default())?;
        zip.write_all(f.as_bytes())?;
    }
    Ok(zip.finish()?.into_inner())
}

// --------------------------------------------------------------------- impor

const MAX_ENTRY: u64 = 64 << 20;
const MAX_TOTAL: u64 = 1 << 30;

struct Pack {
    zip: ZipArchive<Cursor<Vec<u8>>>,
    read: u64,
}

impl Pack {
    fn json(&mut self, path: &str) -> Result<Value, String> {
        let name = path.trim_start_matches("./").trim_end_matches('#');
        let f = self.zip.by_name(name).map_err(|_| format!("Berkas {name} tidak ada di dalam .skyc"))?;
        let mut buf = vec![];
        f.take(MAX_ENTRY + 1).read_to_end(&mut buf).map_err(|e| format!("{name} rusak: {e}"))?;
        self.read += buf.len() as u64;
        if buf.len() as u64 > MAX_ENTRY || self.read > MAX_TOTAL {
            return Err("Isi berkas terlalu besar".into());
        }
        serde_json::from_slice(&buf).map_err(|e| format!("{name} rusak: {e}"))
    }
    fn resolve(&mut self, v: &Value) -> Result<Value, String> {
        match v.get("$ref").and_then(Value::as_str) {
            Some(r) => self.json(r),
            None => Ok(v.clone()),
        }
    }
}

fn v3(v: &Value) -> Option<V3> {
    let a = v.as_array()?;
    let p = [a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?];
    p.iter().all(|c| c.abs() < 1e5).then_some(p)
}

/// (waktu akhir, titik kendali Bezier termasuk awal dan akhir)
type Curve = Vec<(f64, Vec<V3>)>;

fn parse_curve(v: &Value) -> Option<Curve> {
    let mut out: Curve = vec![];
    let offset = v.get("takeoffTime").and_then(Value::as_f64).unwrap_or(0.0);
    for k in v.get("points")?.as_array()? {
        let k = k.as_array()?;
        let (t, p) = (k.first()?.as_f64()? + offset, v3(k.get(1)?)?);
        let mut c = vec![out.last().map_or(p, |o| o.1[o.1.len() - 1])];
        for q in k.get(2).and_then(Value::as_array).into_iter().flatten() {
            c.push(v3(q)?);
        }
        c.push(p);
        if c.len() > 9 || out.last().is_some_and(|o| t < o.0) {
            return None;
        }
        out.push((t, c));
    }
    (!out.is_empty()).then_some(out)
}

fn bezier(c: &[V3], u: f64) -> V3 {
    let mut p = c.to_vec();
    while p.len() > 1 {
        p = p.windows(2).map(|w| crate::choreo::lerp3(&w[0], &w[1], u)).collect();
    }
    p[0]
}

fn sample_curve(c: &Curve, rate: f64, frames: usize) -> Vec<V3> {
    let mut i = 0;
    (0..frames)
        .map(|f| {
            let t = f as f64 / rate;
            while i < c.len() - 1 && c[i].0 < t {
                i += 1;
            }
            let end = c[i].0;
            let start = if i == 0 { end } else { c[i - 1].0 };
            let u = if end > start { ((t - start) / (end - start)).clamp(0.0, 1.0) } else { 1.0 };
            bezier(&c[i].1, u)
        })
        .collect()
}

/// Menjalankan program lampu Skybrush menjadi daftar (waktu, warna) linear.
fn run_lights(code: &[u8], until: f64) -> Vec<(f64, [f64; 3])> {
    let mut out = vec![(0.0, [0.0; 3])];
    let (mut pc, mut t, mut steps) = (0usize, 0.0f64, 0u32);
    let mut loops: Vec<(usize, u32)> = vec![];
    let byte = |pc: &mut usize| -> Option<u8> {
        let b = *code.get(*pc)?;
        *pc += 1;
        Some(b)
    };
    let duration = |pc: &mut usize| -> Option<f64> {
        let (mut v, mut shift) = (0u64, 0);
        loop {
            let b = byte(pc)?;
            v |= ((b & 127) as u64) << shift;
            shift += 7;
            if b < 128 {
                return Some(v as f64 / 50.0);
            }
            if shift > 35 {
                return None;
            }
        }
    };
    while t <= until && steps < 500_000 {
        steps += 1;
        let Some(op) = byte(&mut pc) else { break };
        let last = out[out.len() - 1].1;
        let mut go = || -> Option<bool> {
            match op {
                0x01 => {}
                0x02 => {
                    t += duration(&mut pc)?;
                    out.push((t, last));
                }
                0x03 => {
                    t = t.max(duration(&mut pc)?);
                    out.push((t, last));
                }
                0x04..=0x0B => {
                    let c = match op {
                        0x04 | 0x08 => [byte(&mut pc)? as f64, byte(&mut pc)? as f64, byte(&mut pc)? as f64],
                        0x05 | 0x09 => [byte(&mut pc)? as f64; 3],
                        0x06 | 0x0A => [0.0; 3],
                        _ => [255.0; 3],
                    };
                    let d = duration(&mut pc)?;
                    if op < 0x08 {
                        out.push((t, c));
                    }
                    t += d;
                    out.push((t, c));
                }
                0x0C => {
                    let n = byte(&mut pc)?;
                    loops.push((pc, if n == 0 { u32::MAX } else { n as u32 }));
                }
                0x0D => {
                    let l = loops.last_mut()?;
                    l.1 -= 1;
                    if l.1 > 0 {
                        pc = l.0;
                    } else {
                        loops.pop();
                    }
                }
                0x0E => {
                    t = 0.0;
                    out.push((t, last));
                }
                // 0x00 selesai; kode lain (piro, pemicu) tidak menyangkut warna.
                _ => return Some(false),
            }
            Some(true)
        };
        if go() != Some(true) {
            break;
        }
    }
    out
}

pub fn import_skyc(bytes: Vec<u8>) -> Result<Show, String> {
    let zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| "Ini bukan berkas .skyc yang valid".to_string())?;
    let mut pack = Pack { zip, read: 0 };
    let spec = pack.json("show.json")?;
    if spec["version"].as_f64() != Some(1.0) {
        return Err("Hanya .skyc versi 1 yang didukung".into());
    }
    let drones = spec["swarm"]["drones"].as_array().filter(|d| !d.is_empty()).ok_or("Tidak ada drone di dalam berkas")?;
    if drones.len() > crate::model::MAX_DRONES {
        return Err(format!("Maksimal {} drone", crate::model::MAX_DRONES));
    }
    let n = drones.len();
    let mut curves = vec![];
    let mut programs = vec![];
    for (i, d) in drones.iter().enumerate() {
        let s = &d["settings"];
        let t = pack.resolve(&s["trajectory"])?;
        curves.push(parse_curve(&t).ok_or(format!("Lintasan drone {} tidak valid", i + 1))?);
        let l = pack.resolve(&s["lights"]).unwrap_or(Value::Null);
        programs.push(l["data"].as_str().and_then(|b| B64.decode(b).ok()).unwrap_or_default());
    }
    let end = curves.iter().map(|c| c[c.len() - 1].0).fold(0.0, f64::max);
    if !(1.0..=3600.0).contains(&end) {
        return Err("Durasi pertunjukan harus antara 1 detik dan 1 jam".into());
    }
    let rate = if n <= 500 { 10.0 } else { 5.0 };
    let frames = (end * rate).ceil() as usize + 1;
    let tracks: Vec<(Vec<V3>, Vec<[f64; 3]>)> = curves
        .par_iter()
        .zip(&programs)
        .map(|(c, code)| {
            let keys = run_lights(code, end);
            let mut i = 0;
            let col = (0..frames)
                .map(|f| {
                    let t = f as f64 / rate;
                    while i + 1 < keys.len() && keys[i + 1].0 <= t {
                        i += 1;
                    }
                    let a = keys[i];
                    let b = keys.get(i + 1).copied().unwrap_or(a);
                    let u = if b.0 > a.0 { (t - a.0) / (b.0 - a.0) } else { 0.0 };
                    crate::choreo::light::mix(a.1, b.1, u)
                })
                .collect();
            (sample_curve(c, rate, frames), col)
        })
        .collect();
    let (mut pos, mut col) = (Vec::with_capacity(frames * n * 3), Vec::with_capacity(frames * n * 3));
    for f in 0..frames {
        for (p, c) in &tracks {
            pos.extend(p[f].map(|v| v as f32));
            col.extend(c[f].map(|v| v.round() as u8));
        }
    }
    let v = &spec["settings"]["validation"];
    let base = Limits::default();
    let get = |k: &str, d: f64| v[k].as_f64().filter(|x| *x > 0.0).unwrap_or(d);
    let down = get("maxVelocityZ", base.max_speed_down);
    let limits = Limits {
        min_distance: get("minDistance", base.min_distance),
        max_altitude: get("maxAltitude", base.max_altitude),
        max_speed_xy: get("maxVelocityXY", base.max_speed_xy),
        max_speed_down: down,
        max_speed_up: get("maxVelocityZUp", down),
        max_acceleration: get("maxAccelerationXY", base.max_acceleration),
        ..base
    };
    let loc = &spec["environment"]["location"];
    let mut venue = Venue::default();
    if let (Some(lon), Some(lat)) = (loc["origin"][0].as_f64(), loc["origin"][1].as_f64()) {
        if lat.abs() <= 90.0 && lon.abs() <= 180.0 {
            (venue.lat, venue.lon) = (lat, lon);
            venue.heading = (loc["orientation"].as_f64().unwrap_or(0.0) - 90.0).rem_euclid(360.0);
        }
    }
    let cues = pack.resolve(&spec["settings"]["cues"]).unwrap_or(Value::Null);
    let mut marks: Vec<(f64, String)> = cues["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| Some((c["time"].as_f64()?, c["name"].as_str()?.to_string())))
        .filter(|c| (0.0..end).contains(&c.0))
        .collect();
    marks.sort_by(|a, b| a.0.total_cmp(&b.0));
    if marks.first().is_none_or(|m| m.0 > 0.0) {
        marks.insert(0, (0.0, "Pertunjukan".into()));
    }
    let segments = (0..marks.len())
        .map(|i| Segment {
            kind: "show",
            name: marks[i].1.clone(),
            start: marks[i].0,
            end: marks.get(i + 1).map_or(end, |m| m.0),
            scene: None,
        })
        .collect();
    Ok(Show {
        name: spec["meta"]["title"].as_str().unwrap_or("Pertunjukan impor").chars().take(120).collect(),
        n, rate, frames, pos, col, segments, notes: vec![], limits, venue, music: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{choreo::bake::bake, demo};

    #[test]
    fn skyc_round_trip_keeps_motion_and_light() {
        let mut p = demo::project();
        p.drones = 30;
        let a = bake(&p);
        let b = import_skyc(skyc(&a).unwrap()).unwrap();
        assert_eq!((a.n, a.frames, &a.name), (b.n, b.frames, &b.name));
        assert!((a.venue.lat - b.venue.lat).abs() < 1e-9 && a.venue.heading == b.venue.heading);
        for f in (0..a.frames).step_by(7) {
            for d in 0..a.n {
                let (p, q) = (a.frame_pos(f, d), b.frame_pos(f, d));
                assert!(crate::choreo::dist2(&p, &q).sqrt() < 0.03);
                let k = (f * a.n + d) * 3;
                let e = (0..3).map(|c| a.col[k + c].abs_diff(b.col[k + c])).max().unwrap();
                assert!(e <= 12, "warna meleset {e}");
            }
        }
    }

    #[test]
    fn rejects_garbage() {
        assert!(import_skyc(b"bukan zip".to_vec()).is_err());
        let mut z = ZipWriter::new(Cursor::new(vec![]));
        z.start_file("show.json", SimpleFileOptions::default()).unwrap();
        z.write_all(br#"{"version":1,"swarm":{"drones":[{"settings":{"trajectory":{"points":[[0,[0,0],[]]]}}}]}}"#).unwrap();
        assert!(import_skyc(z.finish().unwrap().into_inner()).is_err());
    }

    #[test]
    fn light_loops_end() {
        // Putaran tak berhingga tanpa durasi tidak boleh menggantung.
        assert!(run_lights(&[0x0C, 0, 0x01, 0x0D], 10.0).len() < 10);
        let k = run_lights(&[0x0C, 3, 0x07, 50, 0x06, 50, 0x0D, 0], 100.0);
        assert_eq!(k.last().unwrap().0, 6.0);
    }
}
