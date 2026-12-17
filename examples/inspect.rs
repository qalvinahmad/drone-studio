//! Ringkasan pertunjukan contoh: `cargo run --example inspect -- 150`
use drone_studio::{choreo::{bake::bake, shapes, validate::validate}, demo};

fn main() {
    let mut p = demo::project();
    if let Some(n) = std::env::args().nth(1).and_then(|v| v.parse().ok()) {
        p.drones = n;
    }
    for s in &p.scenes {
        let f = shapes::build(s, p.drones, &p.limits, &mut vec![]);
        println!("{:<12} ukuran {:>6.1} m, pusat {:.1} m", s.name, f.size, f.center[2]);
    }
    let t = std::time::Instant::now();
    let show = bake(&p);
    let baked = t.elapsed();
    let r = validate(&show);
    println!("kompilasi {baked:.2?}, total {:.2?}, {:.0} s", t.elapsed(), show.duration());
    for s in &show.segments {
        println!("{:>7.1} - {:>7.1}  {:<10} {}", s.start, s.end, s.kind, s.name);
    }
    for n in &show.notes {
        println!("catatan: {n}");
    }
    println!("jarak min {:?}, tinggi {}, xy {}, z {}, a {}, radius {}", r.min_distance, r.max_altitude, r.max_speed_xy, r.max_speed_z, r.max_acceleration, r.max_radius);
    for i in &r.issues {
        println!("{} {:.1}-{:.1}: {}", i.severity, i.start, i.end, i.message);
    }
}
