//! Flies a small show in ArduPilot SITL with onboard playback: the operator
//! engine uploads each drone's track over MAVFTP, `onboard/show_player.lua`
//! runs inside real ArduCopter firmware, and the station only starts it.
//!
//! Build SITL first (`./waf configure --board sitl && ./waf copter` in an
//! ArduPilot checkout), then:
//!
//!   AP_ROOT=/path/to/ardupilot cargo run --release --no-default-features --example sitl -- 3
//!
//! Exits non-zero if any stage fails or a drone strays more than 1.5 m
//! (measured: 0.9 m worst with the parameters in `MOTION`).

use drone_studio::{
    choreo::{bake::bake, validate::validate},
    live::{BackendKind, CHECKLIST, Command, Exec, Live, Phase},
    model::*,
};
use std::{
    path::PathBuf,
    process::{Child, Command as Proc, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

struct Fleet(Vec<Child>);
impl Drop for Fleet {
    fn drop(&mut self) {
        for c in &mut self.0 {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// GUIDED limits above the show's (up 3, down 2.5 m/s, 4 m/s², and the
/// uploaded keys' jerk, about 10 m/s³). ArduCopter's defaults (2.5, 1.5 m/s,
/// 1 m/s² vertical, 5 m/s³) fail the station's preflight; with jerk 5 the
/// worst deviation was 3.6 m, with 20 it was 1.1 m.
/// Override with DS_PARAMS="NAME value;NAME value". DS_SIM adds simulator
/// conditions on top, for example wind and GPS error:
/// DS_SIM="SIM_WIND_SPD 6;SIM_WIND_TURB 2;SIM_GPS1_HNSE 0.5;SIM_GPS1_NOISE 0.5".
/// The station only sees each drone's own estimate of where it is; for the
/// true position, run scripts/sitl_truth.py on the logs this prints.
const MOTION: &str = "WP_SPD_UP 4;WP_SPD_DN 3.5;WP_ACC 5;WP_ACC_Z 5;PSC_NE_JERK 20;PSC_D_JERK 20";

fn project(n: usize) -> Project {
    let light = |kind, a: &str, b: &str| Light { kind, a: a.into(), b: b.into(), speed: 0.3 };
    Project {
        id: "sitl".into(),
        name: format!("SITL {n}"),
        drones: n,
        // CMAC, ArduPilot's SITL default location.
        venue: Venue { name: "SITL".into(), lat: -35.363261, lon: 149.165230, heading: 30.0, radius: 150.0 },
        scenes: vec![
            Scene {
                id: "a".into(), name: "Cincin".into(), shape: Shape::Ring, altitude: 15.0, hold: 6.0,
                light: light(LightKind::Chase, "#38d6ff", "#2340ff"), ..Default::default()
            },
            Scene {
                id: "b".into(), name: "Kisi".into(), shape: Shape::Grid, altitude: 20.0, x: 6.0, hold: 6.0,
                light: light(LightKind::Solid, "#ff2b55", "#ff2b55"), ..Default::default()
            },
        ],
        ..Default::default()
    }
}

fn main() {
    let n: usize = std::env::args().nth(1).and_then(|v| v.parse().ok()).unwrap_or(3);
    let root = PathBuf::from(std::env::var("AP_ROOT").expect("AP_ROOT: an ArduPilot checkout with a SITL build"));
    let bin = root.join("build/sitl/bin/arducopter");
    let player = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("onboard/show_player.lua");
    let work = std::env::temp_dir().join(format!("ds-sitl-{}", std::process::id()));

    let p = project(n);
    let show = Arc::new(bake(&p));
    let report = validate(&show);
    println!("pertunjukan: {} drone, {:.1} dtk, aman={}", show.n, show.duration(), report.safe);
    assert!(report.safe, "{:?}", report.issues.first().map(|i| &i.message));

    let mut fleet = Fleet(vec![]);
    for s in 0..n {
        let h = show.home(s);
        let (lat, lon) = show.venue.to_gps(h[0], h[1]);
        let dir = work.join(format!("{s}"));
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::create_dir_all(dir.join("APM")).unwrap();
        std::fs::copy(&player, dir.join("scripts/show_player.lua")).unwrap();
        std::fs::write(
            dir.join("drone.parm"),
            format!(
                "MAV_SYSID {0}\nSYSID_THISMAV {0}\nSCR_ENABLE 1\nSCR_HEAP_SIZE 300000\nNTF_LED_OVERRIDE 1\nFS_GCS_ENABLE 1\n{1}\n{2}",
                s + 1,
                std::env::var("DS_PARAMS").unwrap_or_else(|_| MOTION.into()).replace(';', "\n"),
                std::env::var("DS_SIM").unwrap_or_default().replace(';', "\n"),
            ),
        )
        .unwrap();
        let defaults = format!("{},drone.parm", root.join("Tools/autotest/default_params/copter.parm").display());
        let log = std::fs::File::create(dir.join("sitl.log")).unwrap();
        let child = Proc::new(&bin)
            .current_dir(&dir)
            .args(["--model", "quad", "--speedup", "1", "-I", &s.to_string(), "--defaults", &defaults])
            .args(["--home", &format!("{lat:.8},{lon:.8},584,0"), "--serial0", "udpclient:127.0.0.1:14550"])
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .expect("start arducopter");
        fleet.0.push(child);
    }
    println!("{n} SITL berjalan di {}", work.display());

    let mut live = Live::new();
    live.load(show.clone(), &report, 1).unwrap();
    live.command(Command::Backend { kind: BackendKind::Mavlink, bind: "127.0.0.1:14550".into(), exec: Exec::Onboard }).unwrap();
    live.command(Command::ApproveVenue { ok: true }).unwrap();

    let t0 = Instant::now();
    let dt = 0.02;
    let mut step = 0;
    let mut last_print = -10.0;
    let mut worst = 0.0f64;
    let mut ran = false;
    let mut last_try = -10.0;
    let mut seen_alert = 0u64;
    let mut track: Vec<(usize, f64, [f64; 3])> = vec![];
    let mut last_problem: Option<String> = None;
    let fail = |why: String, live: &Live| -> ! {
        eprintln!("GAGAL: {why}");
        for s in live.stages() {
            eprintln!("  {:10} {:6} {}", s.id, s.status, s.detail);
        }
        if let Some(a) = live.snapshot()["alerts"].as_array() {
            for a in a.iter().take(12) {
                eprintln!("  ! {}", a["text"].as_str().unwrap_or(""));
            }
        }
        std::process::exit(1);
    };
    let mut prev = 0.0;
    loop {
        let now = t0.elapsed().as_secs_f64();
        // Measured step, as the server does.
        live.tick((now - prev).min(0.1));
        prev = now;
        let stage = |id: &str| live.stages().into_iter().find(|s| s.id == id).map(|s| s.status).unwrap_or("");
        match step {
            // Wait for every drone to report a GNSS position, then pair and upload.
            0 if now - last_try > 3.0 => {
                last_try = now;
                match live.command(Command::Upload) {
                    Ok(()) => {
                        println!("[{now:5.1}] unggah dimulai; jam GPS armada - jam komputer = {:?} dtk", live.snapshot()["clockOffset"]);
                        step = 1;
                    }
                    Err(e) if now > 240.0 => fail(format!("unggah tidak bisa dimulai: {e}"), &live),
                    Err(_) => {}
                }
            }
            1 if stage("upload") == "ok" => {
                println!("[{now:5.1}] unggahan terverifikasi CRC di semua drone");
                for (id, _) in CHECKLIST {
                    live.command(Command::Check { id: id.into(), ok: true }).unwrap();
                }
                step = 2;
            }
            1 if stage("upload") == "error" || now > 400.0 => fail("unggahan gagal".into(), &live),
            2 if stage("preflight") == "ok" => {
                println!("[{now:5.1}] pemutar onboard siap (SHOW_STATE=READY)");
                live.command(Command::Authorize { ok: true }).unwrap_or_else(|e| fail(e, &live));
                live.command(Command::Start { countdown: 15.0 }).unwrap_or_else(|e| fail(e, &live));
                step = 3;
            }
            2 if now > 600.0 => fail("pemeriksaan onboard tidak pernah lolos".into(), &live),
            3 => {
                let ph = live.phase();
                if ph == Phase::Running {
                    ran = true;
                    // Binary frame: clock f32, then per connected unit (not per
                    // slot) x, y, z f32 + 5 bytes; the snapshot gives each unit's slot.
                    let f = live.frame();
                    let clock = f32::from_le_bytes(f[0..4].try_into().unwrap()) as f64;
                    let snap = live.snapshot();
                    for (u, unit) in snap["units"].as_array().into_iter().flatten().enumerate() {
                        let Some(s) = unit["slot"].as_u64() else { continue };
                        let o = 4 + u * 17;
                        let v = |k: usize| f32::from_le_bytes(f[o + k * 4..o + k * 4 + 4].try_into().unwrap()) as f64;
                        track.push((s as usize - 1, clock, [v(0), v(1), v(2)]));
                    }
                    if let Some(us) = live.snapshot()["units"].as_array() {
                        for u in us {
                            worst = worst.max(u["deviation"].as_f64().unwrap_or(0.0));
                        }
                    }
                }
                if ran && ph == Phase::Finished {
                    let snap = live.snapshot();
                    let landed = snap["units"].as_array().unwrap().iter().all(|u| !u["armed"].as_bool().unwrap_or(true));
                    if landed {
                        println!("[{now:5.1}] semua drone mendarat dan motor mati");
                        break;
                    }
                }
                if now > 900.0 {
                    fail("pertunjukan tidak selesai".into(), &live);
                }
            }
            _ => {}
        }
        if let Some(al) = live.snapshot()["alerts"].as_array() {
            for a in al.iter().rev() {
                let id = a["id"].as_u64().unwrap_or(0);
                if id > seen_alert {
                    seen_alert = id;
                    println!("[{now:5.1}] ! {} {}", a["level"].as_str().unwrap_or(""), a["text"].as_str().unwrap_or(""));
                }
            }
        }
        for u in live.snapshot()["units"].as_array().into_iter().flatten() {
            if let Some(p) = u["problem"].as_str() {
                if last_problem.as_deref() != Some(p) {
                    println!("[{now:5.1}] masalah {}: {p}", u["id"].as_str().unwrap_or("?"));
                    last_problem = Some(p.to_string());
                }
            }
        }
        if now - last_print >= 5.0 {
            last_print = now;
            let snap = live.snapshot();
            let us: Vec<String> = snap["units"]
                .as_array()
                .unwrap()
                .iter()
                .map(|u| {
                    format!(
                        "{}:{}{} {}m d{}",
                        u["id"].as_str().unwrap_or("?"),
                        u["mode"].as_str().unwrap_or("-"),
                        if u["armed"].as_bool() == Some(true) { "*" } else { "" },
                        u["alt"],
                        u["deviation"]
                    )
                })
                .collect();
            println!("[{now:5.1}] {:?} jam {:.1}  {}", live.phase(), snap["clock"].as_f64().unwrap_or(0.0), us.join("  "));
        }
        std::thread::sleep(Duration::from_secs_f64(dt));
    }
    println!("simpangan terbesar terhadap lintasan rancangan: {worst:.2} m");
    if std::env::var("DS_TRACE").is_ok() {
        let mut next = 0.0;
        for &(s, t, p) in &track {
            if s == 0 && t >= next {
                next = t + 1.0;
                let q = show.sample(t, 0);
                println!("t {t:5.1}  rancangan {:6.1} {:6.1} {:6.1}  terbang {:6.1} {:6.1} {:6.1}  galat {:+5.1} {:+5.1} {:+5.1}",
                    q[0], q[1], q[2], p[0], p[1], p[2], p[0] - q[0], p[1] - q[1], p[2] - q[2]);
            }
        }
    }
    // Is the error a time lag or a position offset? Try shifting time.
    let err = |shift: f64, from: f64| -> (f64, f64) {
        let (mut sum, mut max, mut k) = (0.0, 0.0f64, 0);
        for &(s, t, p) in track.iter().filter(|x| x.1 >= from) {
            let q = show.sample((t - shift).max(0.0), s);
            let e = ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt();
            sum += e * e;
            max = max.max(e);
            k += 1;
        }
        ((sum / k.max(1) as f64).sqrt(), max)
    };
    for from in [0.0, 8.0] {
        let best = (-30..=30).map(|i| i as f64 * 0.1).min_by(|a, b| err(*a, from).0.total_cmp(&err(*b, from).0)).unwrap();
        let (r0, m0) = err(0.0, from);
        let (rb, mb) = err(best, from);
        println!("sejak t={from:>3.0}: RMS {r0:.2} m (maks {m0:.2}) tanpa geser; terbaik geser {best:+.1} dtk -> RMS {rb:.2} m (maks {mb:.2})");
    }
    drop(fleet);
    if worst > 1.5 {
        eprintln!("GAGAL: simpangan melebihi 1,5 m");
        std::process::exit(1);
    }
    println!("LULUS");
}
