//! Membaca gambar menjadi titik kandidat `[x, z, r, g, b]`.

use image::{GenericImageView, imageops::FilterType};

const MAX_SIDE: u32 = 110;

pub fn extract(bytes: &[u8], invert: bool) -> Result<Vec<[f32; 5]>, String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("Gambar tidak terbaca: {e}"))?;
    let mut lim = image::Limits::default();
    lim.max_image_width = Some(12_000);
    lim.max_image_height = Some(12_000);
    reader.limits(lim);
    let img = reader.decode().map_err(|e| format!("Gambar tidak terbaca: {e}"))?;
    let img = img.resize(MAX_SIDE, MAX_SIDE, FilterType::Triangle).to_rgba8();
    let (w, h) = img.dimensions();
    let transparent = img.pixels().filter(|p| p[3] < 128).count() > (w * h / 50) as usize;

    // Warna latar diperkirakan dari keempat sudut.
    let corners = [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)].map(|(x, y)| *img.get_pixel(x, y));
    let mut bg = [0.0f32; 3];
    for c in corners {
        for k in 0..3 {
            bg[k] += c[k] as f32 / 4.0;
        }
    }
    let half = w.max(h) as f32 / 2.0;
    let dist = |p: &image::Rgba<u8>| (0..3).map(|k| (p[k] as f32 - bg[k]).powi(2)).sum::<f32>().sqrt();
    let subject = |p: &image::Rgba<u8>| (if transparent { p[3] >= 128 } else { dist(p) > 70.0 }) != invert;
    let around = |x: u32, y: u32, r: i32| {
        (-r..=r).flat_map(move |dy| (-r..=r).map(move |dx| (x as i32 + dx, y as i32 + dy)))
            .filter(move |&(a, b)| a >= 0 && b >= 0 && a < w as i32 && b < h as i32)
            .map(|(a, b)| *img.get_pixel(a as u32, b as u32))
    };
    let mut out = vec![];
    for (x, y, p) in img.view(0, 0, w, h).pixels() {
        if subject(&p) {
            // Tepi gambar tercampur warna latar; warnanya diambil dari bagian dalam.
            let edge = around(x, y, 1).any(|q| !subject(&q));
            let p = if edge && !transparent && !invert {
                around(x, y, 2).filter(|q| subject(q)).max_by(|a, b| dist(a).total_cmp(&dist(b))).unwrap_or(p)
            } else {
                p
            };
            // Piksel gelap tidak dapat ditampilkan LED: angkat ke terang minimum.
            let top = p[0].max(p[1]).max(p[2]) as f32;
            let c = if top < 40.0 {
                [255.0; 3]
            } else {
                let g = (200.0 / top).max(1.0);
                [p[0], p[1], p[2]].map(|v| (v as f32 * g).min(255.0).round())
            };
            out.push([(x as f32 + 0.5) / half - w as f32 / 2.0 / half, (h as f32 / 2.0 - y as f32 - 0.5) / half, c[0], c[1], c[2]]);
        }
    }
    if out.is_empty() {
        return Err("Tidak ada objek yang menonjol dari latar. Coba pilihan balik, atau pakai PNG transparan.".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_subject_on_plain_background() {
        let mut img = image::RgbImage::from_pixel(100, 100, image::Rgb([255, 255, 255]));
        for x in 60..80 {
            for y in 10..30 {
                img.put_pixel(x, y, image::Rgb([220, 0, 0]));
            }
        }
        let mut buf = std::io::Cursor::new(vec![]);
        img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
        let pts = extract(buf.get_ref(), false).unwrap();
        assert!((350..=700).contains(&pts.len()), "{}", pts.len());
        assert!(pts.iter().all(|p| p[0] > 0.1 && p[1] > 0.3 && p[2] > p[3]), "kanan atas dan merah");
        assert!(pts.iter().all(|p| p[3] < 60.0), "tepi tidak boleh tercampur latar putih");
        assert!(extract(b"bukan gambar", false).is_err());
    }
}
