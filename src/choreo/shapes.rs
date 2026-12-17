//! Pembangkit formasi. Semua bentuk dibuat berpusat di titik asal, kemudian
//! diskalakan, diputar, dan dipindahkan ke posisi babak.

use super::{closest_pair, font, sampler};
use crate::model::{Limits, Scene, Shape, V3};
use std::f64::consts::{PI, TAU};

pub struct Formation {
    pub points: Vec<V3>,
    /// Koordinat ternormalisasi (-1..1) untuk efek cahaya.
    pub norm: Vec<V3>,
    pub colors: Option<Vec<[f64; 3]>>,
    pub center: V3,
    pub size: f64,
    /// Ukuran terkecil yang aman untuk susunan ini.
    needed: f64,
}

/// Jarak antar titik formasi yang menjamin jarak aman selama transisi.
///
/// Pada gerak lurus serempak dengan pemasangan jarak kuadrat minimum, dua drone
/// yang berjarak minimal `d` di awal dan akhir tidak pernah lebih dekat dari
/// `d / sqrt(2)`.
pub fn safe_gap(min_distance: f64) -> f64 {
    min_distance * 2f64.sqrt() * 1.03
}

fn flat(v: Vec<[f64; 2]>) -> Vec<V3> {
    v.into_iter().map(|p| [p[0], 0.0, p[1]]).collect()
}

fn heart_path() -> Vec<[f64; 2]> {
    (0..=720)
        .map(|i| {
            let t = TAU * i as f64 / 720.0;
            let z = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
            [16.0 * t.sin().powi(3), z + 2.5]
        })
        .collect()
}

fn star_path() -> Vec<[f64; 2]> {
    (0..=10)
        .map(|i| {
            let a = PI / 2.0 + i as f64 * PI / 5.0;
            let r = if i % 2 == 0 { 16.0 } else { 7.2 };
            [r * a.cos(), r * a.sin()]
        })
        .collect()
}

fn in_polygon(path: &[[f64; 2]], x: f64, y: f64) -> bool {
    path.windows(2).fold(false, |inside, w| {
        let ([x1, y1], [x2, y2]) = (w[0], w[1]);
        let hit = (y1 > y) != (y2 > y) && x < (x2 - x1) * (y - y1) / (y2 - y1) + x1;
        inside ^ hit
    })
}

fn outline_or_fill(path: Vec<[f64; 2]>, fill: bool, n: usize) -> Vec<V3> {
    if fill && n >= 12 {
        flat(sampler::fill(|x, y| in_polygon(&path, x, y), 17.0, n))
    } else {
        // Sudut lancip dapat membuat dua titik berdekatan; `spread` meratakannya.
        let cands = flat(sampler::along(&path, (n * 24).max(600), true));
        sampler::spread(&cands, n).into_iter().map(|i| cands[i]).collect()
    }
}

/// Tingkat ketebalan garis tertinggi.
const MAX_LEVEL: usize = 2;

/// `level` menebalkan bentuk garis agar armada besar tetap muat di langit.
fn raw(shape: &Shape, n: usize, level: usize) -> (Vec<V3>, Option<Vec<[f64; 3]>>) {
    let nf = n as f64;
    let pts = match shape {
        Shape::Grid => {
            let cols = (nf * 1.6).sqrt().round().max(1.0) as usize;
            let rows = n.div_ceil(cols);
            (0..n)
                .map(|i| {
                    let r = i / cols;
                    // Baris terakhir yang tidak penuh tetap rata tengah.
                    let in_row = if r == rows - 1 { n - r * cols } else { cols };
                    [(i % cols) as f64 - (in_row - 1) as f64 / 2.0, 0.0, (rows - 1 - r) as f64]
                })
                .collect()
        }
        Shape::Ring if level > 0 => {
            let inner = 1.0 - 0.25 * level as f64;
            flat(sampler::fill(|x, y| (inner * inner..=1.0).contains(&(x * x + y * y)), 1.0, n))
        }
        Shape::Ring => (0..n)
            .map(|i| {
                let a = TAU * i as f64 / nf;
                [a.cos(), 0.0, a.sin()]
            })
            .collect(),
        Shape::Disc => flat(sampler::fill(|x, y| x * x + y * y <= 1.0, 1.0, n)),
        Shape::Sphere => (0..n)
            .map(|i| {
                let z = 1.0 - 2.0 * (i as f64 + 0.5) / nf;
                let r = (1.0 - z * z).sqrt();
                let a = i as f64 * PI * (3.0 - 5f64.sqrt());
                [r * a.cos(), r * a.sin(), z]
            })
            .collect(),
        Shape::Cube => {
            let k = (nf * 12.0 / 6.0).sqrt().ceil().clamp(6.0, 60.0) as i32;
            let mut c = vec![];
            for a in 0..=k {
                for b in 0..=k {
                    let (u, v) = (2.0 * a as f64 / k as f64 - 1.0, 2.0 * b as f64 / k as f64 - 1.0);
                    for s in [-1.0, 1.0] {
                        c.extend([[s, u, v], [u, s, v], [u, v, s]]);
                    }
                }
            }
            sampler::spread(&c, n).into_iter().map(|i| c[i]).collect()
        }
        Shape::Helix => {
            // Untai bertambah seiring jumlah drone agar tingginya tetap wajar.
            let k = (nf / 35.0).min(nf.sqrt() * 0.6).round().max(2.0) as usize;
            let per = n.div_ceil(k) as f64;
            (0..n)
                .map(|i| {
                    let u = (i / k) as f64 / (per - 1.0).max(1.0);
                    let a = TAU * (u + (i % k) as f64 / k as f64);
                    [a.cos(), a.sin(), (u - 0.5) * 3.2]
                })
                .collect()
        }
        Shape::Heart { fill } => outline_or_fill(heart_path(), *fill || level > 0, n),
        Shape::Star { fill } => outline_or_fill(star_path(), *fill || level > 0, n),
        Shape::Wave => {
            let cols = (nf * 2.0).sqrt().round().max(1.0) as usize;
            (0..n)
                .map(|i| {
                    let (c, r) = ((i % cols) as f64, (i / cols) as f64);
                    let phase = c / cols as f64 * TAU * 1.5 + r * 0.35;
                    [c, r, phase.sin() * cols as f64 * 0.07]
                })
                .collect()
        }
        Shape::Text { value } => {
            let strokes = font::strokes(value);
            let total: f64 = strokes.iter().flat_map(|s| s.windows(2)).map(seg_len).sum();
            if total <= 0.0 {
                return raw(&Shape::Ring, n, level);
            }
            if level > 0 {
                let half = 0.38 * level as f64;
                let mut c = vec![];
                let (w, step) = (strokes.iter().flatten().map(|p| p[0]).fold(0.0, f64::max), 0.14);
                for a in 0..=((w + 2.0) / step) as usize {
                    for b in 0..=(8.0 / step) as usize {
                        let p = [a as f64 * step - 1.0, b as f64 * step - 1.0];
                        if strokes.iter().flat_map(|s| s.windows(2)).any(|w| to_segment(p, w) <= half) {
                            c.push([p[0], 0.0, p[1]]);
                        }
                    }
                }
                if c.len() >= n {
                    return (sampler::spread(&c, n).into_iter().map(|i| c[i]).collect(), None);
                }
            }
            flat(sampler::strokes(&strokes, n))
        }
        Shape::Image { points } => {
            if points.is_empty() {
                return raw(&Shape::Grid, n, level);
            }
            let c: Vec<V3> = points.iter().map(|p| [p[0] as f64, 0.0, p[1] as f64]).collect();
            let idx = sampler::spread(&c, n);
            let col = idx.iter().map(|&i| [points[i][2], points[i][3], points[i][4]].map(f64::from)).collect();
            return (idx.into_iter().map(|i| c[i]).collect(), Some(col));
        }
    };
    (pts, None)
}

/// Sisi terpanjang yang dituju formasi berukuran otomatis.
const TARGET_SIZE: f64 = 70.0;
const MAX_LAYERS: usize = 4;

/// Membagi titik sebidang ke beberapa lapis kedalaman sehingga titik yang
/// berdekatan dilihat dari depan tidak berada di lapis yang sama. Ini pewarnaan
/// graf; DSATUR mendahulukan titik yang pilihan lapisnya paling sempit.
fn layer(pts: &[V3], gap: f64, layers: usize) -> Option<Vec<usize>> {
    let n = pts.len();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| pts[a][0].total_cmp(&pts[b][0]).then(pts[a][2].total_cmp(&pts[b][2])));
    let mut near = vec![vec![]; n];
    for (k, &i) in order.iter().enumerate() {
        for &j in &order[k + 1..] {
            if pts[j][0] - pts[i][0] >= gap {
                break;
            }
            if super::dist2(&pts[i], &pts[j]) < gap * gap {
                near[i].push(j);
                near[j].push(i);
            }
        }
    }
    let mut rank = vec![0; n];
    for (k, &i) in order.iter().enumerate() {
        rank[i] = k;
    }
    let mut out = vec![usize::MAX; n];
    let mut taken = vec![[false; MAX_LAYERS]; n];
    let mut used = [0usize; MAX_LAYERS];
    // Kunci: lapis terpakai di sekitar, lalu jumlah tetangga, lalu urutan kiri ke kanan.
    let key = |i: usize, sat: usize| (sat, near[i].len(), std::cmp::Reverse(rank[i]), i);
    let mut heap: std::collections::BinaryHeap<_> = (0..n).map(|i| key(i, 0)).collect();
    while let Some((sat, _, _, i)) = heap.pop() {
        if out[i] != usize::MAX || taken[i].iter().filter(|&&t| t).count() != sat {
            continue;
        }
        let l = (0..layers).filter(|&l| !taken[i][l]).min_by_key(|&l| used[l])?;
        out[i] = l;
        used[l] += 1;
        for &j in &near[i] {
            if out[j] == usize::MAX && !taken[j][l] {
                taken[j][l] = true;
                heap.push(key(j, taken[j].iter().filter(|&&t| t).count()));
            }
        }
    }
    Some(out)
}

/// Skala terkecil yang masih bisa dibagi ke `layers` lapis, beserta pembagiannya.
fn tightest(pts: &[V3], gap: f64, flat_scale: f64, layers: usize) -> (f64, Vec<usize>) {
    let (mut lo, mut hi) = (0.0, flat_scale);
    let mut best = vec![0; pts.len()];
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        match layer(pts, gap / mid, layers) {
            Some(l) => {
                hi = mid;
                best = l;
            }
            None => lo = mid,
        }
    }
    (hi, best)
}

fn to_segment(p: [f64; 2], w: &[[f64; 2]]) -> f64 {
    let d = [w[1][0] - w[0][0], w[1][1] - w[0][1]];
    let len2 = (d[0] * d[0] + d[1] * d[1]).max(1e-12);
    let u = (((p[0] - w[0][0]) * d[0] + (p[1] - w[0][1]) * d[1]) / len2).clamp(0.0, 1.0);
    (w[0][0] + d[0] * u - p[0]).hypot(w[0][1] + d[1] * u - p[1])
}

fn seg_len(w: &[[f64; 2]]) -> f64 {
    ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt()
}

pub fn rotate_z(p: &V3, a: f64) -> V3 {
    let (s, c) = a.sin_cos();
    [p[0] * c - p[1] * s, p[0] * s + p[1] * c, p[2]]
}

/// Memakai garis setipis mungkin yang masih membuat formasi berukuran wajar.
pub fn build(scene: &Scene, n: usize, limits: &Limits, notes: &mut Vec<String>) -> Formation {
    let thin = build_level(scene, n, limits, notes, 0);
    let can_thicken = matches!(
        scene.shape,
        Shape::Ring | Shape::Text { .. } | Shape::Heart { fill: false } | Shape::Star { fill: false }
    );
    let wide = scene.size.unwrap_or(TARGET_SIZE) * if scene.size.is_some() { 1.0 } else { 1.75 };
    if !can_thicken || thin.needed <= wide * 1.001 {
        return thin;
    }
    let mut best = thin;
    for level in 1..=MAX_LEVEL {
        let f = build_level(scene, n, limits, &mut vec![], level);
        if f.needed < best.needed {
            best = f;
        }
        if best.needed <= wide {
            break;
        }
    }
    best
}

fn build_level(scene: &Scene, n: usize, limits: &Limits, notes: &mut Vec<String>, level: usize) -> Formation {
    let (mut pts, mut colors) = raw(&scene.shape, n, level);

    // Gambar dapat punya piksel lebih sedikit dari jumlah drone: sisanya
    // berbaris di bawah gambar, tanpa cahaya.
    if pts.len() < n {
        notes.push(format!(
            "Babak \"{}\": gambar hanya memuat {} titik, {} drone menunggu di bawahnya",
            scene.name, pts.len(), n - pts.len()
        ));
        let gap = closest_pair(&pts).map_or(1.0, |c| c.0);
        let low = pts.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min);
        let extra = n - pts.len();
        let cols = (extra as f64).sqrt().ceil().max(1.0) as usize * 2;
        for i in 0..extra {
            let x = (i % cols) as f64 - (cols - 1) as f64 / 2.0;
            pts.push([x * gap, 0.0, low - gap * (2.0 + (i / cols) as f64)]);
            if let Some(c) = &mut colors {
                c.push([0.0; 3]);
            }
        }
    }

    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in &pts {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let mid: V3 = std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0);
    let extent = (0..3).map(|k| hi[k] - lo[k]).fold(0.0, f64::max).max(1e-9);
    let half: V3 = std::array::from_fn(|k| ((hi[k] - lo[k]) / 2.0).max(1e-9));
    let gap = safe_gap(limits.min_distance);
    // Skala terkecil agar semua drone muat dalam satu lapis.
    let flat_scale = closest_pair(&pts).map_or(1.0, |c| gap / c.0.max(1e-9));
    let wanted = scene.size.unwrap_or(TARGET_SIZE) / extent;
    let is_flat = hi[1] - lo[1] < 1e-9 && !matches!(scene.shape, Shape::Grid);
    let mut scale = scene.size.map_or(flat_scale, |_| wanted);
    let mut depth = vec![0.0; pts.len()];
    let mut needed = flat_scale;
    if is_flat && flat_scale > wanted * (1.0 + 1e-9) {
        for layers in 2..=MAX_LAYERS {
            let (s, l) = tightest(&pts, gap, flat_scale, layers);
            if s <= wanted || layers == MAX_LAYERS {
                needed = s;
                scale = scene.size.map_or(s, |_| wanted);
                depth = l.iter().map(|&l| (l as f64 - (layers - 1) as f64 / 2.0) * gap).collect();
                break;
            }
        }
    }
    if let Some(size) = scene.size {
        if scale < needed * (1.0 - 1e-6) {
            notes.push(format!(
                "Babak \"{}\": ukuran {size:.0} m lebih rapat dari jaminan jarak aman. Pakai minimal {:.0} m atau ukuran otomatis",
                scene.name, (extent * needed).ceil()
            ));
        }
    }
    let norm = pts.iter().map(|p| std::array::from_fn(|k| ((p[k] - mid[k]) / half[k]).clamp(-1.0, 1.0))).collect();

    let (ts, tc) = scene.tilt.to_radians().sin_cos();
    let yaw = scene.yaw.to_radians();
    let mut local: Vec<V3> = pts
        .iter()
        .zip(&depth)
        .map(|(p, depth)| {
            let mut q: V3 = std::array::from_fn(|k| (p[k] - mid[k]) * scale);
            q[1] += depth;
            let tilted = [q[0], q[1] * tc + q[2] * ts, q[2] * tc - q[1] * ts];
            rotate_z(&tilted, yaw)
        })
        .collect();
    let low = local.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min);
    let floor = limits.min_altitude + 1.0;
    let mut altitude = scene.altitude;
    if altitude + low < floor {
        altitude = floor - low;
        notes.push(format!(
            "Babak \"{}\": pusat formasi dinaikkan ke {altitude:.0} m agar bagian bawahnya tidak terlalu rendah",
            scene.name
        ));
    }
    let center = [scene.x, scene.y, altitude];
    for p in &mut local {
        for k in 0..3 {
            p[k] += center[k];
        }
    }
    Formation { points: local, norm, colors, center, size: extent * scale, needed: extent * needed }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shape_has_exact_count_and_safe_gap() {
        let limits = Limits::default();
        let shapes = [
            Shape::Grid, Shape::Ring, Shape::Disc, Shape::Sphere, Shape::Cube, Shape::Helix,
            Shape::Heart { fill: false }, Shape::Heart { fill: true },
            Shape::Star { fill: false }, Shape::Star { fill: true }, Shape::Wave,
            Shape::Text { value: "Merdeka 81!".into() },
        ];
        for shape in shapes {
            for n in [1, 2, 7, 60, 251] {
                let s = Scene { shape: shape.clone(), altitude: 200.0, ..Default::default() };
                let f = build(&s, n, &limits, &mut vec![]);
                assert_eq!(f.points.len(), n, "{shape:?}");
                if let Some((d, ..)) = closest_pair(&f.points) {
                    assert!(d >= limits.min_distance * 1.4, "{shape:?} n={n}: {d}");
                }
            }
        }
    }
}
