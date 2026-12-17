//! Pemasangan drone ke titik tujuan dengan total jarak kuadrat minimum.
//!
//! Syarat bebas tabrakan untuk gerak lurus serempak hanya membutuhkan bahwa
//! tidak ada pertukaran berpasangan yang memperbaiki biaya:
//! `(a_i - a_j) . (b_i - b_j) >= 0`. Karena itu optimum lokal 2-opt memberi
//! jaminan jarak yang sama dengan optimum global; optimum global hanya membuat
//! lintasan rata-rata lebih pendek.

//!
//! For large fleets a full pairwise pass is O(n^2) per sweep, far too slow
//! at 56 000 drones. There we only repair pairs that actually come close:
//! if no pair whose paths approach within `s / sqrt(2)` (`s` = smallest
//! spacing among start and end points) can be improved by a swap, the
//! straight synchronous paths keep every pair at least `s / sqrt(2)` apart,
//! the same bound the global optimum gives.

use super::dist2;
use crate::model::V3;
use rayon::prelude::*;
use show_core::grid::Grid;

const EXACT_LIMIT: usize = 400;
/// Up to this size a full pairwise untangle is affordable.
const FULL_LIMIT: usize = 2000;
/// Leaves of the bisection are solved exactly.
const LEAF: usize = 96;

/// `result[i]` is the index in `to` for point `from[i]`. For large fleets,
/// `false` in the second place means the crossing repair did not finish;
/// the validator will then report the close pairs.
pub fn assign_checked(from: &[V3], to: &[V3]) -> (Vec<usize>, bool) {
    assert_eq!(from.len(), to.len());
    let n = from.len();
    if n <= EXACT_LIMIT {
        let mut m = hungarian(from, to);
        untangle(from, to, &mut m);
        return (m, true);
    }
    let mut m = vec![0; n];
    let (mut a, mut b): (Vec<usize>, Vec<usize>) = ((0..n).collect(), (0..n).collect());
    for (i, j) in bisect(from, to, &mut a, &mut b) {
        m[i] = j;
    }
    let done = if n <= FULL_LIMIT {
        untangle(from, to, &mut m);
        true
    } else {
        repair(from, to, &mut m)
    };
    (m, done)
}

pub fn assign(from: &[V3], to: &[V3]) -> Vec<usize> {
    assign_checked(from, to).0
}

/// Splits both sets at the median of the widest axis of their union and
/// matches halves to halves; small groups are matched exactly.
fn bisect(from: &[V3], to: &[V3], a: &mut [usize], b: &mut [usize]) -> Vec<(usize, usize)> {
    let len = a.len();
    if len <= LEAF {
        let (f, t): (Vec<V3>, Vec<V3>) = (a.iter().map(|&i| from[i]).collect(), b.iter().map(|&j| to[j]).collect());
        return hungarian(&f, &t).into_iter().enumerate().map(|(x, y)| (a[x], b[y])).collect();
    }
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in a.iter().map(|&i| &from[i]).chain(b.iter().map(|&j| &to[j])) {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let axis = (0..3).max_by(|&x, &y| (hi[x] - lo[x]).total_cmp(&(hi[y] - lo[y]))).unwrap();
    let half = len / 2;
    a.select_nth_unstable_by(half, |&i, &j| from[i][axis].total_cmp(&from[j][axis]));
    b.select_nth_unstable_by(half, |&i, &j| to[i][axis].total_cmp(&to[j][axis]));
    let (a1, a2) = a.split_at_mut(half);
    let (b1, b2) = b.split_at_mut(half);
    let (mut x, y) = if len > 4096 {
        rayon::join(|| bisect(from, to, a1, b1), || bisect(from, to, a2, b2))
    } else {
        (bisect(from, to, a1, b1), bisect(from, to, a2, b2))
    };
    x.extend(y);
    x
}

/// Closest approach of the straight synchronous paths of `i` and `j`.
fn approach(from: &[V3], to: &[V3], m: &[usize], i: usize, j: usize) -> f64 {
    let r: V3 = std::array::from_fn(|c| from[j][c] - from[i][c]);
    let v: V3 = std::array::from_fn(|c| (to[m[j]][c] - from[j][c]) - (to[m[i]][c] - from[i][c]));
    let vv: f64 = v.iter().map(|x| x * x).sum();
    let s = if vv > 1e-12 { (-r.iter().zip(&v).map(|(a, b)| a * b).sum::<f64>() / vv).clamp(0.0, 1.0) } else { 0.0 };
    (0..3).map(|c| (r[c] + v[c] * s).powi(2)).sum::<f64>().sqrt()
}

/// Pairs whose paths come closer than `r`. Each worker keeps its own set
/// so a pair seen at many samples is stored once.
fn close_pairs(from: &[V3], to: &[V3], m: &[usize], r: f64) -> Vec<(usize, usize)> {
    use std::collections::HashSet;
    let n = from.len();
    let longest = (0..n).map(|i| dist2(&from[i], &to[m[i]]).sqrt()).fold(0.0, f64::max);
    // At the nearest of K samples a pair is at most longest / K further
    // apart than at its closest approach.
    let k = ((longest / r).ceil() as usize).clamp(1, 4000);
    let reach = r + longest / k as f64;
    let set = (0..=k)
        .into_par_iter()
        .fold(HashSet::<u64>::new, |mut set, step| {
            let s = step as f64 / k as f64;
            let pts: Vec<V3> = (0..n).map(|i| super::lerp3(&from[i], &to[m[i]], s)).collect();
            Grid::new(reach, &pts).pairs(&pts, reach, |i, j, _| {
                let key = (i as u64) << 32 | j as u64;
                if !set.contains(&key) && approach(from, to, m, i, j) < r {
                    set.insert(key);
                }
            });
            set
        })
        .reduce(HashSet::new, |a, b| {
            let (mut big, small) = if a.len() >= b.len() { (a, b) } else { (b, a) };
            big.extend(small);
            big
        });
    let mut pairs: Vec<(usize, usize)> = set.into_iter().map(|k| ((k >> 32) as usize, (k & 0xffff_ffff) as usize)).collect();
    pairs.sort_unstable();
    pairs
}

/// Swaps every improvable pair that comes closer than `s / sqrt(2)`, until
/// none is left. Each pass gathers pairs whose paths come within twice that
/// and untangles them among themselves until stable, then looks again.
/// Every swap lowers the total cost, so this ends.
fn repair(from: &[V3], to: &[V3], m: &mut [usize]) -> bool {
    let spacing = |p: &[V3]| super::closest_pair(p).map_or(f64::INFINITY, |c| c.0);
    let s = spacing(from).min(spacing(to));
    if !s.is_finite() || s <= 0.0 {
        return true;
    }
    let r = s / std::f64::consts::SQRT_2 * 0.999;
    let dot = |m: &[usize], i: usize, j: usize| {
        let (a, b, p, q) = (&from[i], &from[j], &to[m[i]], &to[m[j]]);
        (0..3).map(|k| (a[k] - b[k]) * (p[k] - q[k])).sum::<f64>()
    };
    for _ in 0..200 {
        let near = close_pairs(from, to, m, 2.0 * r);
        if !near.iter().any(|&(i, j)| approach(from, to, m, i, j) < r) {
            return true;
        }
        for _ in 0..1000 {
            let mut changed = false;
            for &(i, j) in &near {
                if dot(m, i, j) < -1e-9 {
                    m.swap(i, j);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }
    false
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

    /// Large fleets: no pair may come closer than the spacing bound.
    #[test]
    fn large_assignment_keeps_spacing_bound() {
        let lattice = |n: usize, z: f64, gap: f64, tilt: f64| -> Vec<V3> {
            let side = (n as f64).sqrt().ceil() as usize;
            (0..n).map(|i| {
                let (x, y) = ((i % side) as f64 * gap, (i / side) as f64 * gap);
                [x, y * tilt.cos(), z + y * tilt.sin()]
            }).collect()
        };
        let n = 6000;
        let (a, b) = (lattice(n, 10.0, 2.4, 0.0), lattice(n, 120.0, 2.2, 1.2));
        let mut b2 = b.clone();
        b2.reverse();
        for to in [b, b2] {
            let m = assign(&a, &to);
            let mut seen = m.clone();
            seen.sort();
            assert_eq!(seen, (0..n).collect::<Vec<_>>());
            let bound = 2.2 / std::f64::consts::SQRT_2 * 0.999;
            assert!(close_pairs(&a, &to, &m, bound).is_empty());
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
