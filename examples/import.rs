//! Memeriksa berkas .skyc: `cargo run --example import -- berkas.skyc`
use drone_studio::{choreo::validate::validate, export};

fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).ok_or_else(|| anyhow::anyhow!("beri nama berkas .skyc"))?;
    let show = export::import_skyc(std::fs::read(path)?).map_err(|e| anyhow::anyhow!(e))?;
    let r = validate(&show);
    println!("{}: {} drone, {:.0} dtk, jarak min {:?}", show.name, show.n, show.duration(), r.min_distance);
    for t in [0.0, 10.0, 50.0, 120.0] {
        println!("{t} {:?} {:?}", show.sample(t, 7), show.color(t, 7));
    }
    for i in r.issues {
        println!("{} {:.1}-{:.1}: {}", i.severity, i.start, i.end, i.message);
    }
    Ok(())
}
