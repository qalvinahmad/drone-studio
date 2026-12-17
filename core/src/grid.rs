//! Uniform spatial hash for near-pair queries in O(n) instead of O(n^2).
//! Points are sorted by cell once; each cell is a range in that order.

use crate::math::{V3, dist2};
use std::collections::HashMap;

pub struct Grid {
    cell: f64,
    order: Vec<u32>,
    cells: HashMap<(i32, i32, i32), (u32, u32)>,
}

impl Grid {
    pub fn new(cell: f64, pts: &[V3]) -> Self {
        let key = |p: &V3| {
            let f = |v: f64| (v / cell).floor() as i32;
            (f(p[0]), f(p[1]), f(p[2]))
        };
        let mut keyed: Vec<((i32, i32, i32), u32)> = pts.iter().enumerate().map(|(i, p)| (key(p), i as u32)).collect();
        keyed.sort_unstable();
        let mut cells = HashMap::with_capacity(keyed.len() / 2 + 1);
        let mut start = 0;
        for i in 1..=keyed.len() {
            if i == keyed.len() || keyed[i].0 != keyed[start].0 {
                cells.insert(keyed[start].0, (start as u32, i as u32));
                start = i;
            }
        }
        Grid { cell, order: keyed.into_iter().map(|k| k.1).collect(), cells }
    }

    /// Calls `f(i, j, distance)` once for every pair (i < j) closer than
    /// `radius` (`radius` must not exceed the cell size).
    pub fn pairs(&self, pts: &[V3], radius: f64, mut f: impl FnMut(usize, usize, f64)) {
        assert!(radius <= self.cell + 1e-9);
        let r2 = radius * radius;
        for (&(x, y, z), &(a, b)) in &self.cells {
            let here = &self.order[a as usize..b as usize];
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let Some(&(c, d)) = self.cells.get(&(x + dx, y + dy, z + dz)) else { continue };
                        let there = &self.order[c as usize..d as usize];
                        for &i in here {
                            for &j in there {
                                if i < j {
                                    let d2 = dist2(&pts[i as usize], &pts[j as usize]);
                                    if d2 < r2 {
                                        f(i as usize, j as usize, d2.sqrt());
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
/// Closest pair among `pts`, searching only within `radius`.
pub fn closest_within(pts: &[V3], radius: f64) -> Option<(f64, usize, usize)> {
    let g = Grid::new(radius, pts);
    let mut best: Option<(f64, usize, usize)> = None;
    g.pairs(pts, radius, |i, j, d| {
        if best.is_none_or(|b| d < b.0) {
            best = Some((d, i, j));
        }
    });
    best
}
