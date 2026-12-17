pub mod assign;
pub mod bake;
pub mod font;
pub mod image_points;
pub mod light;
pub mod sampler;
pub mod shapes;
pub mod validate;

use crate::model::V3;

pub fn dist2(a: &V3, b: &V3) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

/// Profil gerak jerk-minimum: kecepatan dan percepatan nol di kedua ujung.
pub fn ease(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    u * u * u * (10.0 + u * (-15.0 + 6.0 * u))
}

/// Profil gerak dengan kecepatan jelajah tetap dan tanjakan halus selebar `r`
/// (0..0.5) di kedua ujung. `r` kecil cocok untuk jarak jauh.
pub fn cruise(r: f64, u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    if u > 0.5 {
        return 1.0 - cruise(r, 1.0 - u);
    }
    if u < r {
        let x = u / r;
        r * x * x * x * (1.0 - x / 2.0) / (1.0 - r)
    } else {
        (u - r / 2.0) / (1.0 - r)
    }
}

pub fn lerp3(a: &V3, b: &V3, s: f64) -> V3 {
    [a[0] + (b[0] - a[0]) * s, a[1] + (b[1] - a[1]) * s, a[2] + (b[2] - a[2]) * s]
}

/// Jarak terdekat antar titik dan indeks pasangannya. `None` bila < 2 titik.
pub fn closest_pair(pts: &[V3]) -> Option<(f64, usize, usize)> {
    let mut order: Vec<usize> = (0..pts.len()).collect();
    order.sort_by(|&a, &b| pts[a][0].total_cmp(&pts[b][0]));
    let mut best: Option<(f64, usize, usize)> = None;
    for (k, &i) in order.iter().enumerate() {
        for &j in &order[k + 1..] {
            let dx = pts[j][0] - pts[i][0];
            if best.is_some_and(|b| dx * dx >= b.0) {
                break;
            }
            let d = dist2(&pts[i], &pts[j]);
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, i, j));
            }
        }
    }
    best.map(|(d, i, j)| (d.sqrt(), i, j))
}
