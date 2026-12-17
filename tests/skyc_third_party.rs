//! Impor `.skyc` buatan pihak lain, bukan buatan eksportir kita sendiri.
//!
//! Sumber: `assets/shows/demo.skyc` di arsip Skybrush Live (`../live-main.zip`).
//! Berkas tidak disalin ke repo (lisensi GPL); uji dilewati hanya bila arsip
//! itu tidak ada. `DS_SKYC_ZIP` bisa menunjuk arsip lain.
//!
//! Lintasan dibandingkan dengan evaluasi Bezier yang ditulis ulang di sini dari
//! semantik skybrush-server (`TrajectorySpecification.iter_segments` dengan
//! `absolute=True`): waktu titik relatif terhadap `takeoffTime`, posisi rumah
//! ditahan sebelum lepas landas, tiap segmen = [awal, kontrol…, akhir].

use drone_studio::{choreo::validate::validate, export::import_skyc};
use serde_json::Value;
use std::io::Read;

type P = [f64; 3];

fn bezier(c: &[P], u: f64) -> P {
    let mut p = c.to_vec();
    while p.len() > 1 {
        p = p.windows(2).map(|w| std::array::from_fn(|k| w[0][k] + (w[1][k] - w[0][k]) * u)).collect();
    }
    p[0]
}

fn v3(v: &Value) -> P {
    std::array::from_fn(|k| v[k].as_f64().unwrap())
}

/// Posisi rujukan pada waktu mutlak `t`.
fn reference(traj: &Value, home: P, t: f64) -> P {
    let off = traj["takeoffTime"].as_f64().unwrap_or(0.0);
    let pts = traj["points"].as_array().unwrap();
    let t = t - off;
    if t <= pts[0][0].as_f64().unwrap() {
        return if off > 0.0 { home } else { v3(&pts[0][1]) };
    }
    for w in pts.windows(2) {
        let (t0, t1) = (w[0][0].as_f64().unwrap(), w[1][0].as_f64().unwrap());
        if t <= t1 {
            let mut c = vec![v3(&w[0][1])];
            c.extend(w[1][2].as_array().unwrap().iter().map(v3));
            c.push(v3(&w[1][1]));
            let u = if t1 > t0 { (t - t0) / (t1 - t0) } else { 1.0 };
            return bezier(&c, u);
        }
    }
    v3(&pts[pts.len() - 1][1])
}

#[test]
fn skybrush_live_demo_imports_with_matching_trajectories() {
    let path = std::env::var("DS_SKYC_ZIP")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../live-main.zip"));
    let Ok(f) = std::fs::File::open(&path) else {
        eprintln!("DILEWATI: {} tidak ada", path.display());
        return;
    };
    let mut outer = zip::ZipArchive::new(f).unwrap();
    let mut skyc = vec![];
    outer.by_name("live-main/assets/shows/demo.skyc").unwrap().read_to_end(&mut skyc).unwrap();

    // Baca berkas aslinya sendiri untuk rujukan.
    let mut pack = zip::ZipArchive::new(std::io::Cursor::new(skyc.clone())).unwrap();
    let mut read = |name: &str| -> Value {
        let mut s = String::new();
        pack.by_name(name.trim_start_matches("./").trim_end_matches('#')).unwrap().read_to_string(&mut s).unwrap();
        serde_json::from_str(&s).unwrap()
    };
    let spec = read("show.json");
    let drones = spec["swarm"]["drones"].as_array().unwrap().clone();
    let trajs: Vec<(Value, P)> = drones
        .iter()
        .map(|d| (read(d["settings"]["trajectory"]["$ref"].as_str().unwrap()), v3(&d["settings"]["home"])))
        .collect();

    let show = import_skyc(skyc).expect("impor berkas Skybrush Live");
    assert_eq!(show.n, drones.len());
    let end = trajs.iter().map(|(t, _)| t["takeoffTime"].as_f64().unwrap_or(0.0) + t["points"].as_array().unwrap().last().unwrap()[0].as_f64().unwrap()).fold(0.0, f64::max);
    assert!((show.duration() - end).abs() < 0.05, "durasi {} vs rujukan {end}", show.duration());

    let mut worst = 0.0f64;
    let mut samples = 0;
    for (i, (traj, home)) in trajs.iter().enumerate() {
        let mut t = 0.0;
        while t <= end {
            let a = show.sample(t, i);
            let b = reference(traj, *home, t);
            let e = (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt();
            worst = worst.max(e);
            samples += 1;
            t += 0.05;
        }
    }
    eprintln!("{samples} sampel, galat terbesar {:.4} m", worst);
    assert!(worst < 0.02, "posisi impor menyimpang {worst:.3} m dari rujukan Skybrush");

    // Lampu: program bytecode terbaca, bukan hitam semua.
    let lit = (0..show.n).filter(|&i| (0..(end as usize)).any(|s| show.source.color(s as f64, i) != [0, 0, 0])).count();
    assert!(lit * 2 >= show.n, "hanya {lit} dari {} drone yang menyala", show.n);

    let report = validate(&show);
    eprintln!("validasi: aman={} jarak terdekat={:?} pelanggaran={}", report.safe, report.min_distance, report.issues.len());
    for i in report.issues.iter().take(5) {
        eprintln!("  {} {}: {}", i.severity, i.kind, i.message);
    }
}

/// Validator kita dibandingkan dengan pencarian kasar per 0,01 dtk pada data
/// pihak ketiga. Berkas demo ini memang melanggar `minDistance` 5 m miliknya
/// sendiri (dua drone bertumpuk 3,78 m pada detik 12,4); validator harus
/// menemukannya dengan angka yang sama.
#[test]
fn validator_agrees_with_brute_force_on_third_party_show() {
    let path = std::env::var("DS_SKYC_ZIP")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../live-main.zip"));
    let Ok(f) = std::fs::File::open(&path) else {
        eprintln!("DILEWATI: {} tidak ada", path.display());
        return;
    };
    let mut outer = zip::ZipArchive::new(f).unwrap();
    let mut skyc = vec![];
    outer.by_name("live-main/assets/shows/demo.skyc").unwrap().read_to_end(&mut skyc).unwrap();
    let show = import_skyc(skyc).unwrap();
    let r = validate(&show);
    let mut best = f64::MAX;
    let mut t = 0.0;
    while t < show.duration() {
        let p: Vec<P> = (0..show.n).map(|i| show.sample(t, i)).collect();
        for a in 0..show.n {
            for b in a + 1..show.n {
                if p[a][2].max(p[b][2]) < 1.0 {
                    continue;
                }
                best = best.min((0..3).map(|k| (p[a][k] - p[b][k]).powi(2)).sum::<f64>().sqrt());
            }
        }
        t += 0.01;
    }
    // Validator memeriksa tali busur antar-cuplikan 10 Hz lalu menambah
    // `interp_margin` ke batas; jadi "aman menurut validator" berarti
    // jarak sebenarnya > batas.
    let found = r.issues.iter().filter(|i| i.kind == "distance").map(|i| i.worst).fold(f64::MAX, f64::min);
    eprintln!("validator {found:.4} m (+{} m margin), pencarian kasar {best:.4} m", r.interp_margin);
    assert!(found - r.interp_margin <= best, "validator melewatkan pendekatan lebih dekat: {found} vs {best}");
    assert!((best - found).abs() < 0.05, "validator meleset: {found} vs {best}");
    assert!(!r.safe && r.issues.iter().any(|i| i.kind == "distance"));
    assert!(!r.issues.iter().any(|i| i.kind == "lowAltitude"), ".skyc tidak punya batas ketinggian minimum");
}
