//! Pemasangan drone ke titik tujuan dengan total jarak kuadrat minimum.
//!
//! Syarat bebas tabrakan untuk gerak lurus serempak hanya membutuhkan bahwa
//! tidak ada pertukaran berpasangan yang memperbaiki biaya:
//! `(a_i - a_j) . (b_i - b_j) >= 0`. Karena itu optimum lokal 2-opt memberi
//! jaminan jarak yang sama dengan optimum global; optimum global hanya membuat
//! lintasan rata-rata lebih pendek.

use super::dist2;
use crate::model::V3;

const EXACT_LIMIT: usize = 400;

/// `hasil[i]` adalah indeks di `to` untuk titik `from[i]`.
pub fn assign(from: &[V3], to: &[V3]) -> Vec<usize> {
    assert_eq!(from.len(), to.len());
    let mut m = if from.len() <= EXACT_LIMIT { hungarian(from, to) } else { rough(from, to) };
    untangle(from, to, &mut m);
    m
}

fn hungarian(from: &[V3], to: &[V3]) -> Vec<usize> {
    let n = from.len();
    let (mut u, mut v) = (vec![0.0; n + 1], vec![0.0; n + 1]);
    let (mut p, mut way) = (vec![0usize; n + 1], vec![0usize; n + 1]);
    for i in 1..=n {
        p[0] = i;
        let mut j0 = 0;
        let mut minv = vec![f64::INFINITY; n + 1];
        let mut used = vec![false; n + 1];
        loop {
            used[j0] = true;
            let i0 = p[j0];
            let (mut delta, mut j1) = (f64::INFINITY, 0);
            for j in 1..=n {
                if !used[j] {
                    let cur = dist2(&from[i0 - 1], &to[j - 1]) - u[i0] - v[j];
                    if cur < minv[j] {
                        minv[j] = cur;
                        way[j] = j0;
                    }
                    if minv[j] < delta {
                        delta = minv[j];
                        j1 = j;
                    }
                }
            }
            for j in 0..=n {
                if used[j] {
                    u[p[j]] += delta;
                    v[j] -= delta;
                } else {
                    minv[j] -= delta;
                }
            }
            j0 = j1;
            if p[j0] == 0 {
                break;
            }
        }
        while j0 != 0 {
            let j1 = way[j0];
            p[j0] = p[j1];
            j0 = j1;
        }
    }
    let mut out = vec![0; n];
    for j in 1..=n {
        out[p[j] - 1] = j - 1;
    }
    out
}

/// Tebakan awal untuk armada besar: urutkan per lajur mendatar, lalu tinggi.
fn rough(from: &[V3], to: &[V3]) -> Vec<usize> {
    let n = from.len();
    let lane = (n as f64).sqrt().ceil() as usize;
    let order = |pts: &[V3]| {
        let mut idx: Vec<usize> = (0..n).collect();
        idx.sort_by(|&a, &b| pts[a][0].total_cmp(&pts[b][0]));
        for c in idx.chunks_mut(lane) {
            c.sort_by(|&a, &b| (pts[a][2] + pts[a][1]).total_cmp(&(pts[b][2] + pts[b][1])));
        }
        idx
    };
    let mut out = vec![0; n];
    for (a, b) in order(from).into_iter().zip(order(to)) {
        out[a] = b;
    }
    out
}

/// Tukar pasangan sampai tidak ada lagi lintasan yang bersilangan.
/// Setiap pertukaran menurunkan total biaya sehingga proses pasti berhenti.
fn untangle(from: &[V3], to: &[V3], m: &mut [usize]) {
    let n = from.len();
    loop {
        let mut changed = false;
        for i in 0..n {
            for j in i + 1..n {
                let (a, b) = (&from[i], &from[j]);
                let (p, q) = (&to[m[i]], &to[m[j]]);
                let dot = (0..3).map(|k| (a[k] - b[k]) * (p[k] - q[k])).sum::<f64>();
                if dot < -1e-6 {
                    m.swap(i, j);
                    changed = true;
                }
            }
        }
        if !changed {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cloud(n: usize, seed: u64) -> Vec<V3> {
        let mut s = seed;
        let mut r = || {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (s >> 33) as f64 / (1u64 << 31) as f64
        };
        (0..n).map(|_| [r() * 90.0, r() * 20.0, r() * 60.0]).collect()
    }

    #[test]
    fn permutation_without_crossings() {
        for n in [1, 2, 50, 450] {
            let (a, b) = (cloud(n, 1), cloud(n, 2));
            let m = assign(&a, &b);
            let mut seen = m.clone();
            seen.sort();
            assert_eq!(seen, (0..n).collect::<Vec<_>>());
            for i in 0..n {
                for j in 0..i {
                    let dot: f64 = (0..3).map(|k| (a[i][k] - a[j][k]) * (b[m[i]][k] - b[m[j]][k])).sum();
                    assert!(dot >= -1e-5);
                }
            }
        }
    }

    #[test]
    fn exact_is_optimal_on_small_case() {
        let (a, b) = (cloud(6, 3), cloud(6, 4));
        let cost = |m: &[usize]| m.iter().enumerate().map(|(i, &j)| dist2(&a[i], &b[j])).sum::<f64>();
        fn perms(k: usize, p: &mut Vec<usize>, f: &mut dyn FnMut(&[usize])) {
            if k == p.len() {
                return f(p);
            }
            for i in k..p.len() {
                p.swap(k, i);
                perms(k + 1, p, f);
                p.swap(k, i);
            }
        }
        let mut best = f64::INFINITY;
        perms(0, &mut (0..6).collect(), &mut |p| best = best.min(cost(p)));
        assert!((cost(&assign(&a, &b)) - best).abs() < 1e-6);
    }
}
