//! Export and import: `.skyc` (Skybrush) and one CSV per drone.
//!
//! Trajectories are exchanged as the same cubic segments the drones fly
//! onboard: our Hermite keyframes become cubic Bezier segments one-to-one,
//! and imported Bezier segments up to degree 3 become Hermite keyframes
//! exactly. Higher degrees are refitted to 1 cm.

use crate::choreo::bake::{Segment, Show};
use crate::model::{Limits, V3, Venue};
use show_core::{Source, Track, Tracks};
use std::sync::Arc;
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::io::{Cursor, Read, Write};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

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

/// Track of drone `d`, fitted to 2 cm, pinned at segment boundaries.
pub fn track_of(show: &Show, d: usize, tol: f64) -> (Track, f64) {
    Track::fit(|t| show.sample(t, d), |t| show.color(t, d), show.duration(), &show.breaks(), tol)
}

/// Skybrush light program from colour keys; time unit 1/50 s.
fn light_program(tr: &Track) -> Vec<u8> {
    let first = tr.c.first().copied().unwrap_or([0; 3]);
    let mut out = vec![0x04, first[0], first[1], first[2], 0];
    // Ticks from absolute times so rounding never accumulates.
    let tick = |t: f32| (t as f64 * 50.0).round() as u64;
    for k in 1..tr.ct.len() {
        let dur = tick(tr.ct[k]) - tick(tr.ct[k - 1]);
        if tr.c[k] == tr.c[k - 1] {
            out.push(0x02);
        } else {
            out.extend([0x08, tr.c[k][0], tr.c[k][1], tr.c[k][2]]);
        }
        varint(&mut out, dur);
    }
    out.push(0);
    out
}

/// Hermite keys as Skybrush points `[t, end, [c1, c2]]` (cubic Bezier).
fn bezier_points(tr: &Track) -> Vec<Value> {
    let p = |k: usize| tr.p[k].map(|x| x as f64);
    let v = |k: usize| tr.v[k].map(|x| x as f64);
    let mut out = vec![json!([r3(tr.t[0] as f64), p(0).map(r3), []])];
    for k in 1..tr.t.len() {
        let h = (tr.t[k] - tr.t[k - 1]) as f64;
        if h <= 0.0 {
            continue;
        }
        let c1: V3 = std::array::from_fn(|a| p(k - 1)[a] + v(k - 1)[a] * h / 3.0);
        let c2: V3 = std::array::from_fn(|a| p(k)[a] - v(k)[a] * h / 3.0);
        out.push(json!([r3(tr.t[k] as f64), p(k).map(r3), [c1.map(r3), c2.map(r3)]]));
    }
    out
}

pub fn skyc(show: &Show) -> anyhow::Result<Vec<u8>> {
    let files: Vec<(Value, String, String)> = (0..show.n)
        .into_par_iter()
        .map(|d| {
            let (tr, _) = track_of(show, d, 0.02);
            let name = format!("drone_{:04}", d + 1);
            let dir = format!("./drones/{name}");
            let entry = json!({ "type": "generic", "settings": {
                "name": name,
                "home": tr.p[0].map(|x| r3(x as f64)),
                "landAt": tr.p[tr.p.len() - 1].map(|x| r3(x as f64)),
                "trajectory": { "$ref": format!("{dir}/trajectory.json#") },
                "lights": { "$ref": format!("{dir}/lights.json#") },
            }});
            let traj = json!({ "version": 1, "points": bezier_points(&tr), "takeoffTime": 0 });
            let lights = json!({ "version": 1, "data": B64.encode(light_program(&tr)) });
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
            for f in 0..show.frames() {
                let t = (f as f64 / show.rate).min(show.duration());
                let (p, v, c) = (show.sample(t, d), show.velocity(t, d), show.color(t, d));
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

fn eval_curve(c: &Curve, t: f64) -> V3 {
    let i = c.partition_point(|s| s.0 < t).min(c.len() - 1);
    let end = c[i].0;
    let start = if i == 0 { end } else { c[i - 1].0 };
    let u = if end > start { ((t - start) / (end - start)).clamp(0.0, 1.0) } else { 1.0 };
    bezier(&c[i].1, u)
}

/// Exact Hermite keys for Bezier segments of degree <= 3; `None` otherwise.
/// A key is repeated at each joint so velocity may jump there, as it can in
/// the source.
fn curve_track(c: &Curve) -> Option<Track> {
    let mut tr = Track::default();
    let mut push = |t: f64, p: &V3, v: &V3| {
        tr.t.push(t as f32);
        tr.p.push(p.map(|x| x as f32));
        tr.v.push(v.map(|x| x as f32));
    };
    let first = &c[0];
    push(first.0, &first.1[first.1.len() - 1], &[0.0; 3]);
    for i in 1..c.len() {
        let (t0, t1) = (c[i - 1].0, c[i].0);
        let h = t1 - t0;
        let q = &c[i].1;
        let cubic: [V3; 4] = match q.len() {
            2 => [q[0], crate::choreo::lerp3(&q[0], &q[1], 1.0 / 3.0), crate::choreo::lerp3(&q[0], &q[1], 2.0 / 3.0), q[1]],
            3 => [q[0], crate::choreo::lerp3(&q[0], &q[1], 2.0 / 3.0), crate::choreo::lerp3(&q[2], &q[1], 2.0 / 3.0), q[2]],
            4 => [q[0], q[1], q[2], q[3]],
            _ => return None,
        };
        let (v0, v1): (V3, V3) = if h > 0.0 {
            (std::array::from_fn(|a| 3.0 * (cubic[1][a] - cubic[0][a]) / h), std::array::from_fn(|a| 3.0 * (cubic[3][a] - cubic[2][a]) / h))
        } else {
            ([0.0; 3], [0.0; 3])
        };
        push(t0, &cubic[0], &v0);
        push(t1, &cubic[3], &v1);
    }
    // Drop the zero-length interval in front of the first segment.
    if tr.t.len() > 2 && tr.t[0] == tr.t[1] && tr.p[0] == tr.p[1] {
        tr.t.remove(0);
        tr.p.remove(0);
        tr.v.remove(0);
    }
    Some(tr)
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

/// Program lampu boleh berjalan melewati akhir lintasan; pertunjukan tetap
/// berakhir saat drone terakhir selesai bergerak.
fn clip_lights(mut keys: Vec<(f64, [f64; 3])>, end: f64) -> Vec<(f64, [f64; 3])> {
    if let Some(k) = keys.iter().position(|c| c.0 > end).filter(|&k| k > 0) {
        let (a, b) = (keys[k - 1], keys[k]);
        let u = if b.0 > a.0 { (end - a.0) / (b.0 - a.0) } else { 1.0 };
        keys.truncate(k);
        keys.push((end, std::array::from_fn(|i| a.1[i] + (b.1[i] - a.1[i]) * u)));
    }
    keys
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
    let mut worst = 0.0f64;
    let fitted: Vec<(Track, f64)> = curves
        .par_iter()
        .zip(&programs)
        .map(|(c, code)| {
            let (mut tr, err) = match curve_track(c) {
                Some(tr) => (tr, 0.0),
                None => {
                    let breaks: Vec<f64> = c.iter().map(|s| s.0).collect();
                    Track::fit(|t| eval_curve(c, t), |_| [0; 3], end, &breaks, 0.01)
                }
            };
            let keys = clip_lights(run_lights(code, end), end);
            tr.ct = keys.iter().map(|k| k.0 as f32).collect();
            tr.c = keys.iter().map(|k| k.1.map(|v| v.clamp(0.0, 255.0).round() as u8)).collect();
            (tr, err)
        })
        .collect();
    let mut tracks = Vec::with_capacity(n);
    for (tr, e) in fitted {
        worst = worst.max(e);
        tracks.push(tr);
    }
    let mut notes = vec![];
    if worst > 0.0 {
        notes.push(format!("Lintasan berderajat lebih dari 3 disesuaikan ulang, galat terbesar {:.1} cm", worst * 100.0));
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
        // Format .skyc tidak mengenal batas ketinggian minimum; drone yang
        // menunggu giliran lepas landas berdiri di tanah dan itu sah.
        min_altitude: 0.0,
        ..base
    };
    let missing: Vec<String> = [
        ("minDistance", format!("jarak minimum {} m", base.min_distance)),
        ("maxAltitude", format!("ketinggian {} m", base.max_altitude)),
        ("maxVelocityXY", format!("kecepatan mendatar {} m/dtk", base.max_speed_xy)),
        ("maxVelocityZ", format!("kecepatan turun {} m/dtk", base.max_speed_down)),
        ("maxAccelerationXY", format!("percepatan {} m/dtk²", base.max_acceleration)),
    ]
    .into_iter()
    .filter(|(k, _)| v[*k].as_f64().filter(|x| *x > 0.0).is_none())
    .map(|(_, d)| d)
    .collect();
    if !missing.is_empty() {
        notes.push(format!("Berkas tidak menetapkan batas ini, dipakai bawaan Drone Studio: {}", missing.join(", ")));
    }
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
        n,
        rate: 10.0,
        source: Arc::new(Source::Tracks(Tracks { tracks })),
        segments,
        notes,
        limits,
        venue,
        music: None,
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
        assert_eq!((a.n, &a.name), (b.n, &b.name));
        assert!((a.duration() - b.duration()).abs() < 0.01);
        assert!((a.venue.lat - b.venue.lat).abs() < 1e-9 && a.venue.heading == b.venue.heading);
        for f in (0..a.frames()).step_by(7) {
            let t = (f as f64 / a.rate).min(a.duration());
            for d in 0..a.n {
                let (p, q) = (a.sample(t, d), b.sample(t, d));
                assert!(crate::choreo::dist2(&p, &q).sqrt() < 0.03, "t {t} drone {d}");
                // .skyc light timing is quantised to 1/50 s, so a hard edge
                // may move by up to 20 ms: compare against the original
                // within that window.
                let y = b.color(t, d);
                let e = [-0.02, -0.01, 0.0, 0.01, 0.02]
                    .map(|s| { let x = a.color((t + s).clamp(0.0, a.duration()), d); (0..3).map(|c| x[c].abs_diff(y[c])).max().unwrap() })
                    .into_iter()
                    .min()
                    .unwrap();
                assert!(e <= 8, "warna meleset {e} t {t} d {d}");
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
