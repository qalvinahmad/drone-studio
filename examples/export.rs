//! Menulis pertunjukan contoh sebagai .skyc: `cargo run --example export -- keluaran.skyc`
use drone_studio::{choreo::bake::bake, demo, export};

fn main() -> anyhow::Result<()> {
    let out = std::env::args().nth(1).unwrap_or_else(|| "contoh.skyc".into());
    let mut p = demo::project();
    p.drones = 60;
    let show = bake(&p);
    std::fs::write(&out, export::skyc(&show)?)?;
    for t in [0.0, 10.0, 50.0, 120.0] {
        println!("{t} {:?} {:?}", show.sample(t, 7), show.color(t, 7));
    }
    Ok(())
}
