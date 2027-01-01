//! The path search of pcb_route.py, compiled because it is where all the time goes.
//!
//! pcb_route.py builds this file with plain `rustc -O` into the temp folder the first time it routes and calls it through
//! ctypes. It keeps no state: the caller owns every array. One function, two modes:
//!   rip = 0: other nets' copper and its clearance are walls;
//!   rip = 1: only fixed copper (`base_*`) is a wall, a track that can be taken back costs a toll.

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::slice::from_raw_parts as sl;

const DIRS: [(i32, i32); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];
const TURN: [f64; 5] = [0.0, 0.6, 2.5, 6.0, 6.0];
const DIAG: f64 = 1.41421356;

#[repr(C)]
pub struct Job {
    w: i32,
    h: i32,
    net: u8,
    side: u8,
    rip: u8,
    via_r: i32,
    wide: i32,
    limit: i32,
    via_cost: f64,
    weight: f64,
    toll: f64,
    gx: f64,
    gy: f64,
    sx: f64,
    sy: f64,
    neck: f64,
    own: [*const u8; 2],
    keep: [*const u8; 2],
    base_own: [*const u8; 2],
    base_keep: [*const u8; 2],
    zone: *const u8,
    smd: *const u8,
    hist: *const f32,
    tree: *const u8,
    starts: *const i32,
    n_starts: i32,
}

#[derive(PartialEq)]
struct Open(f64, f64, u32);
impl Eq for Open {}
impl Ord for Open {
    // the smallest first; ties by cost, then by cell, so that a board routes the same way every time
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0).then(o.1.total_cmp(&self.1)).then(o.2.cmp(&self.2))
    }
}
impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

struct Grid<'a> {
    j: &'a Job,
    n: usize,
    own: [&'a [u8]; 2],
    keep: [&'a [u8]; 2],
    bown: [&'a [u8]; 2],
    bkeep: [&'a [u8]; 2],
    zone: &'a [u8],
    smd: &'a [u8],
    hist: &'a [f32],
}

impl Grid<'_> {
    fn free(&self, own: &[u8], keep: &[u8], c: usize) -> bool {
        let net = self.j.net;
        own[c] == net || (own[c] == 0 && self.zone[c] == self.j.side && (keep[c] == 0 || keep[c] == net))
    }
    /// What it costs to stand on a cell: None is a wall.
    fn price(&self, layer: usize, c: usize) -> Option<f64> {
        if self.j.rip == 0 {
            return if self.free(self.own[layer], self.keep[layer], c) { Some(0.0) } else { None };
        }
        if !self.free(self.bown[layer], self.bkeep[layer], c) {
            return None;
        }
        if self.free(self.own[layer], self.keep[layer], c) {
            Some(0.0)
        } else {
            Some(self.j.toll + self.hist[layer * self.n + c] as f64)
        }
    }
    /// The square of cells within r of c, on one layer.
    fn square(&self, layer: usize, c: usize, r: i32) -> Option<f64> {
        let (w, h) = (self.j.w, self.j.h);
        let (i, j) = (c as i32 % w, c as i32 / w);
        if i < r || j < r || i >= w - r || j >= h - r {
            return None;
        }
        let mut sum = 0.0;
        for dj in -r..=r {
            for di in -r..=r {
                sum += self.price(layer, ((j + dj) * w + i + di) as usize)?;
            }
        }
        Some(sum)
    }
    fn via(&self, c: usize) -> Option<f64> {
        let w = self.j.w as usize;
        let near = |k: isize| self.smd.get((c as isize + k) as usize).map_or(false, |v| *v != 0);
        let w1 = w as isize;
        if [0, -1, 1, -w1, w1, -w1 - 1, -w1 + 1, w1 - 1, w1 + 1].iter().any(|k| near(*k)) {
            return None;
        }
        let r = self.j.via_r;
        Some(self.j.via_cost + 0.5 * (self.square(0, c, r)? + self.square(1, c, r)?))
    }
}

/// Writes the path, start first, as cell + layer * N into `out`. Returns its length, 0 when there is none.
///
/// # Safety
/// Every pointer in `job` must be valid for the grid's size; `out` must hold 2 * w * h entries.
#[no_mangle]
pub unsafe extern "C" fn search(job: *const Job, out: *mut i32) -> i32 {
    let j = &*job;
    let (w, h) = (j.w, j.h);
    let n = (w * h) as usize;
    let g = Grid {
        j,
        n,
        own: [sl(j.own[0], n), sl(j.own[1], n)],
        keep: [sl(j.keep[0], n), sl(j.keep[1], n)],
        bown: [sl(j.base_own[0], n), sl(j.base_own[1], n)],
        bkeep: [sl(j.base_keep[0], n), sl(j.base_keep[1], n)],
        zone: sl(j.zone, n),
        smd: sl(j.smd, n),
        hist: sl(j.hist, 2 * n),
    };
    let tree = sl(j.tree, 2 * n);
    let ahead = |c: usize| {
        let dx = ((c as i32 % w) as f64 - j.gx).abs();
        let dy = ((c as i32 / w) as f64 - j.gy).abs();
        j.weight * (dx + dy + (DIAG - 2.0) * dx.min(dy))
    };
    let mut best = vec![1e18f64; 2 * n];
    let mut came = vec![u32::MAX; 2 * n];
    let mut dirs = vec![-1i8; 2 * n];
    let mut via = vec![f64::NAN; n]; // NaN: not asked yet, negative: no
    let mut open = BinaryHeap::new();
    for &s in sl(j.starts, j.n_starts as usize) {
        best[s as usize] = 0.0;
        open.push(Open(ahead(s as usize % n), 0.0, s as u32));
    }
    let mut expansions = 0;
    while let Some(Open(_, cost, node)) = open.pop() {
        let node = node as usize;
        if cost > best[node] + 1e-9 {
            continue;
        }
        if tree[node] != 0 {
            let mut path = vec![node as i32];
            let mut at = node;
            while came[at] != u32::MAX {
                at = came[at] as usize;
                path.push(at as i32);
            }
            path.reverse();
            std::ptr::copy_nonoverlapping(path.as_ptr(), out, path.len());
            return path.len() as i32;
        }
        expansions += 1;
        if expansions > j.limit {
            return 0;
        }
        let (layer, c) = (node / n, node % n);
        let (x, y) = (c as i32 % w, c as i32 / w);
        let d = dirs[node];
        for (nd, (dx, dy)) in DIRS.iter().enumerate() {
            let (xx, yy) = (x + dx, y + dy);
            if xx < 0 || yy < 0 || xx >= w || yy >= h {
                continue;
            }
            let cc = (yy * w + xx) as usize;
            let nn = layer * n + cc;
            let mut toll = 0.0;
            if tree[nn] == 0 {
                match g.price(layer, cc) {
                    None => continue,
                    Some(p) => toll = p,
                }
                // a diagonal step may not squeeze between two cells that are both closed
                if *dx != 0 && *dy != 0 && g.price(layer, (y * w + xx) as usize).is_none() && g.price(layer, (yy * w + x) as usize).is_none() {
                    continue;
                }
                if j.wide > 0 {
                    let far = |px: f64, py: f64| (xx as f64 - px).powi(2) + (yy as f64 - py).powi(2) > j.neck;
                    if far(j.sx, j.sy) && far(j.gx, j.gy) && g.square(layer, cc, j.wide).is_none() {
                        continue;
                    }
                }
            }
            let step = if *dx != 0 && *dy != 0 { DIAG } else { 1.0 };
            let turn = if d < 0 { 0 } else { (nd as i8 - d).rem_euclid(8) as usize };
            let ng = cost + step * (1.0 + 0.3 * layer as f64) + TURN[if turn > 4 { 8 - turn } else { turn }] + toll;
            if ng < best[nn] - 1e-9 {
                best[nn] = ng;
                came[nn] = node as u32;
                dirs[nn] = nd as i8;
                open.push(Open(ng + ahead(cc), ng, nn as u32));
            }
        }
        if via[c].is_nan() {
            via[c] = g.via(c).unwrap_or(-1.0);
        }
        if via[c] >= 0.0 {
            let on = (1 - layer) * n + c;
            let ng = cost + via[c];
            if ng < best[on] - 1e-9 {
                best[on] = ng;
                came[on] = node as u32;
                dirs[on] = d;
                open.push(Open(ng + ahead(c), ng, on as u32));
            }
        }
    }
    0
}

/// Marks cells as copper of a net and the ring round each as its clearance, exactly as Route.mark() describes.
///
/// # Safety
/// `own` and `keep` must hold w * h bytes, `cells` n_cells entries inside the grid.
#[no_mangle]
pub unsafe extern "C" fn mark(own: *mut u8, keep: *mut u8, w: i32, h: i32, cells: *const i32, n_cells: i32, net: u8, clear: i32, block: u8, shared: u8) {
    let own = std::slice::from_raw_parts_mut(own, (w * h) as usize);
    let keep = std::slice::from_raw_parts_mut(keep, (w * h) as usize);
    for &c in sl(cells, n_cells as usize) {
        if own[c as usize] != block {
            own[c as usize] = net;
        }
        let (i, j) = (c % w, c / w);
        for jj in (j - clear).max(0)..=(j + clear).min(h - 1) {
            for ii in (i - clear).max(0)..=(i + clear).min(w - 1) {
                let v = &mut keep[(jj * w + ii) as usize];
                if *v == 0 {
                    *v = net;
                } else if *v != net && *v != block {
                    *v = shared;
                }
            }
        }
    }
}
