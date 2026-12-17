//! Times the operator engine flying a simulated fleet.
//! cargo run --release --no-default-features --example operator -- 56000
use drone_studio::{choreo::{bake::bake, validate::validate}, demo, live::{CHECKLIST, Command, Live, Phase}};
use std::{sync::Arc, time::Instant};

fn main() {
    let n: usize = std::env::args().nth(1).and_then(|v| v.parse().ok()).unwrap_or(5000);
    let t = Instant::now();
    let show = Arc::new(bake(&demo::mega(n)));
    let report = validate(&show);
    println!("bake+validate {:>8.2?}  safe={}", t.elapsed(), report.safe);
    let mut l = Live::new();
    l.load(show.clone(), &report, 1).unwrap();
    l.command(Command::ApproveVenue { ok: true }).unwrap();
    l.command(Command::Upload).unwrap();
    for (id, _) in CHECKLIST {
        l.command(Command::Check { id: id.into(), ok: true }).unwrap();
    }
    let dt = 0.02;
    for _ in 0..200 {
        l.tick(dt);
    }
    l.command(Command::Authorize { ok: true }).unwrap();
    l.command(Command::Start { countdown: 10.0 }).unwrap();
    for _ in 0..520 {
        l.tick(dt);
    }
    assert_eq!(l.phase(), Phase::Running);
    let t = Instant::now();
    let ticks = 500;
    for _ in 0..ticks {
        l.tick(dt);
    }
    let per = t.elapsed() / ticks;
    let t = Instant::now();
    let frame = l.frame();
    let tf = t.elapsed();
    let t = Instant::now();
    let snap = l.snapshot().to_string();
    let ts = t.elapsed();
    println!("tick       {per:>8.2?}  per 20 ms step ({:.0}% of real time)", per.as_secs_f64() / dt * 100.0);
    println!("frame      {tf:>8.2?}  {:.2} MB", frame.len() as f64 / 1e6);
    println!("snapshot   {ts:>8.2?}  {:.1} KB", snap.len() as f64 / 1e3);
}
