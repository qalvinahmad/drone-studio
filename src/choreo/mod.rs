pub mod assign;
pub mod bake;
pub mod font;
pub mod image_points;
pub mod light;
pub mod sampler;
pub mod shapes;
pub mod validate;

use crate::model::V3;

pub use show_core::math::{cruise, dist2, ease, lerp3};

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
