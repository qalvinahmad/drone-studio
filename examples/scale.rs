//! Times every stage for a large fleet: `cargo run --release --example scale -- 56000`
use drone_studio::{choreo::{bake::bake, validate::validate}, demo};
use std::time::Instant;

fn main() {
    let n: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(56_000);
    let p = demo::mega(n);
    p.check().expect("project");
    let t = Instant::now();
    let show = bake(&p);
    println!("bake      {:>8.2?}  {} drones, {:.0} s show", t.elapsed(), show.n, show.duration());
    for s in &show.segments {
        println!("  {:<12} {:>7.1} .. {:>7.1}", s.name, s.start, s.end);
    }
    for note in &show.notes {
        println!("  note: {note}");
    }
    let t = Instant::now();
    let bytes = show_core::codec::encode(&show.source);
    println!("encode    {:>8.2?}  {:.1} MB for the viewer", t.elapsed(), bytes.len() as f64 / 1e6);
    if let Some(path) = std::env::var_os("DS_DUMP") {
        std::fs::write(path, &bytes).unwrap();
    }
    let t = Instant::now();
    let (mut pos, mut col) = (vec![0f32; n * 3], vec![0u8; n * 3]);
    for k in 0..30 {
        show.source.fill(60.0 + k as f64 / 30.0, &mut pos, &mut col);
    }
    println!("fill      {:>8.2?}  per frame (native, one thread)", t.elapsed() / 30);
    let t = Instant::now();
    let r = validate(&show);
    println!("validate  {:>8.2?}  safe={} min distance {:?} (margin {} m) max alt {} max speed {}", t.elapsed(), r.safe, r.min_distance, r.interp_margin, r.max_altitude, r.max_speed_xy);
    for i in r.issues.iter().take(8) {
        println!("  {}: {} ({:.1}..{:.1} s)", i.severity, i.message, i.start, i.end);
    }
    let t = Instant::now();
    let (tr, err) = drone_studio::export::track_of(&show, n / 2, 0.02);
    let file = show_core::track::encode_onboard(0, &show_core::track::Anchor { lat_e7: 0, lon_e7: 0, heading: 0.0 }, &tr);
    println!("onboard   {:>8.2?}  one drone: {} keys, {} colour keys, {} bytes, fit error {:.3} m", t.elapsed(), tr.t.len(), tr.ct.len(), file.len(), err);
}
