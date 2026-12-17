//! Menggambar ikon Drone Studio: sekelompok drone berbentuk burung di langit senja.
//! `cargo run --example icon -- keluaran.png`

fn main() {
    const N: u32 = 1024;
    let mut dots: Vec<[f32; 3]> = vec![[512.0, 590.0, 34.0]];
    for k in 1..=5 {
        let t = k as f32;
        let (dx, y) = (t * 66.0, 590.0 - 62.0 * t + 8.2 * t * t);
        dots.push([512.0 - dx, y, 34.0 - t * 2.6]);
        dots.push([512.0 + dx, y, 34.0 - t * 2.6]);
    }
    dots.push([512.0, 672.0, 24.0]);
    let img = image::RgbaImage::from_fn(N, N, |x, y| {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        // Petak ikon macOS: 824 px di tengah kanvas 1024, sudut membulat.
        let (r, h) = (186.0, 412.0);
        let q = [(px - 512.0).abs() - h + r, (py - 512.0).abs() - h + r];
        let d = q[0].max(0.0).hypot(q[1].max(0.0)) + q[0].max(q[1]).min(0.0) - r;
        let alpha = (0.5 - d).clamp(0.0, 1.0);
        let v = ((py - 100.0) / 824.0).clamp(0.0, 1.0);
        let mut c = [11.0 + 48.0 * v * v, 17.0 + 34.0 * v * v, 54.0 + 74.0 * v];
        for [dx, dy, s] in &dots {
            let e = (px - dx).hypot(py - dy);
            let glow = (-(e / (s * 1.5)).powi(2)).exp() * 0.75;
            let core = ((s * 0.62 - e) / 2.0).clamp(0.0, 1.0);
            let tint = [139.0, 190.0, 255.0];
            for k in 0..3 {
                c[k] += (tint[k] - c[k]) * glow;
                c[k] += (250.0 - c[k]) * core;
            }
        }
        image::Rgba([c[0] as u8, c[1] as u8, c[2] as u8, (alpha * 255.0) as u8])
    });
    let out = std::env::args().nth(1).unwrap_or_else(|| "ikon.png".into());
    img.save(&out).expect("ikon tidak bisa ditulis");
}
