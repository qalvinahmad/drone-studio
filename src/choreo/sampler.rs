//! Menempatkan tepat N drone secara merata pada sebuah bentuk.

use super::{closest_pair, dist2};
use crate::model::V3;
use rayon::prelude::*;

/// Titik berjarak sama sepanjang kurva. Kurva tertutup tidak mengulang titik awal.
pub fn along(path: &[[f64; 2]], n: usize, closed: bool) -> Vec<[f64; 2]> {
    let mut cum = vec![0.0];
    for w in path.windows(2) {
        let d = ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt();
        cum.push(cum[cum.len() - 1] + d);
    }
    let total = cum[cum.len() - 1];
    let gaps = if closed { n } else { n.saturating_sub(1) }.max(1) as f64;
    let mut seg = 0;
    (0..n)
        .map(|i| {
            let s = total * i as f64 / gaps;
            while seg + 2 < path.len() && cum[seg + 1] < s {
                seg += 1;
            }
            let len = (cum[seg + 1] - cum[seg]).max(1e-12);
            let u = ((s - cum[seg]) / len).clamp(0.0, 1.0);
            let (a, b) = (path[seg], path[seg + 1]);
            [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u]
        })
        .collect()
}

/// Titik berjarak rata pada sekumpulan goresan. Tiap goresan mendapat jatah
/// menurut panjangnya, dan titik ujungnya mundur setengah langkah supaya tidak
/// bertumpuk dengan goresan yang disentuhnya.
pub fn strokes(paths: &[Vec<[f64; 2]>], n: usize) -> Vec<[f64; 2]> {
    let len: Vec<f64> = paths
        .iter()
        .map(|p| p.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum())
        .collect();
    let mut share = vec![0usize; paths.len()];
    for _ in 0..n {
        // Goresan dengan langkah terlebar mendapat titik berikutnya.
        let k = (0..paths.len())
            .max_by(|&a, &b| (len[a] / (share[a] as f64 + 0.5)).total_cmp(&(len[b] / (share[b] as f64 + 0.5))))
            .unwrap_or(0);
        share[k] += 1;
    }
    paths
        .iter()
        .zip(share)
        .flat_map(|(p, m)| along(p, 2 * m + 1, false).into_iter().skip(1).step_by(2).take(m))
        .collect()
}

/// Memilih `n` titik kandidat yang tersebar semerata mungkin: pemilihan titik
/// terjauh, lalu perataan Lloyd. Hasil iterasi dengan jarak antar titik
/// terbesar yang dipakai. Mengembalikan indeks kandidat.
pub fn spread(cands: &[V3], n: usize) -> Vec<usize> {
    if cands.len() <= n {
        return (0..cands.len()).collect();
    }
    let mut d: Vec<f64> = vec![f64::INFINITY; cands.len()];
    let mut picked = Vec::with_capacity(n);
    let mut next = 0;
    for _ in 0..n {
        picked.push(next);
        let p = cands[next];
        d.par_iter_mut().zip(cands.par_iter()).with_min_len(4096).for_each(|(d, c)| {
            *d = d.min(dist2(c, &p));
        });
        next = d.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |(i, _)| i);
    }

    let gap = |idx: &[usize]| {
        let pts: Vec<V3> = idx.iter().map(|&i| cands[i]).collect();
        closest_pair(&pts).map_or(f64::INFINITY, |c| c.0)
    };
    let mut best = (gap(&picked), picked.clone());
    let mut cur = picked;
    for _ in 0..12 {
        let centers: Vec<V3> = cur.iter().map(|&i| cands[i]).collect();
        let owner: Vec<usize> = cands
            .par_iter()
            .with_min_len(256)
            .map(|c| {
                (0..n).min_by(|&a, &b| dist2(c, &centers[a]).total_cmp(&dist2(c, &centers[b]))).unwrap_or(0)
            })
            .collect();
        let mut sum = vec![[0.0; 4]; n];
        for (c, &o) in cands.iter().zip(&owner) {
            for k in 0..3 {
                sum[o][k] += c[k];
            }
            sum[o][3] += 1.0;
        }
        // Geser setiap pusat ke kandidat miliknya yang paling dekat titik berat.
        let mut near = vec![(f64::INFINITY, usize::MAX); n];
        for (i, (c, &o)) in cands.iter().zip(&owner).enumerate() {
            let m = sum[o][3];
            let dd = dist2(c, &[sum[o][0] / m, sum[o][1] / m, sum[o][2] / m]);
            if dd < near[o].0 {
                near[o] = (dd, i);
            }
        }
        let moved: Vec<usize> =
            near.iter().zip(&cur).map(|(a, &old)| if a.1 == usize::MAX { old } else { a.1 }).collect();
        if moved == cur {
            break;
        }
        cur = moved;
        let g = gap(&cur);
        if g > best.0 {
            best = (g, cur.clone());
        }
    }
    best.1
}

/// Mengisi sebuah daerah 2D dengan kisi segitiga sebanyak tepat `n` titik.
pub fn fill(inside: impl Fn(f64, f64) -> bool, half: f64, n: usize) -> Vec<[f64; 2]> {
    let lattice = |pitch: f64| {
        let mut v = vec![];
        let dy = pitch * 3f64.sqrt() / 2.0;
        let rows = (half / dy).ceil() as i64;
        let cols = (half / pitch).ceil() as i64 + 1;
        for r in -rows..=rows {
            let shift = if r.rem_euclid(2) == 1 { 0.5 } else { 0.0 };
            for c in -cols..=cols {
                let (x, y) = ((c as f64 + shift) * pitch, r as f64 * dy);
                if inside(x, y) {
                    v.push([x, y]);
                }
            }
        }
        v
    };
    let (mut lo, mut hi) = (half / (n as f64).sqrt() / 8.0, half * 2.0);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        if lattice(mid).len() >= n { lo = mid } else { hi = mid }
    }
    let pts = lattice(lo);
    // Buang kelebihan secara merata agar tidak terbentuk lubang.
    let m = pts.len();
    if m <= n {
        return pts;
    }
    let drop = m - n;
    let skip: std::collections::HashSet<usize> = (0..drop).map(|k| (2 * k + 1) * m / (2 * drop)).collect();
    pts.into_iter().enumerate().filter(|(i, _)| !skip.contains(i)).map(|(_, p)| p).collect()
}
