//! The path tracer behind the OBELISK board renders. No crates: raytrace.mjs compiles this file with `rustc -O`.
//!
//!     raytrace <folder> <scene.num> <triangles> <out.f32>
//!
//! The scene comes from render3d.py by way of raytrace.mjs: triangles with a normal per corner and a material each, the board's
//! copper, mask and legend as a texture, and the printing on top of the parts as a second one. This file only knows how to light
//! it: a thin-lens camera, a bounding volume hierarchy, soft box lights sampled directly, an ambient dome, GGX reflections, a
//! coat on the solder mask with the copper relief as a bump map, and a studio floor. It writes linear light, 3 floats a pixel.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

type V = [f32; 3];
const PI: f32 = std::f32::consts::PI;
/// Floats per triangle: 9 position, 9 normal, 3 colour, type, roughness, decal layer, board.
const T: usize = 25;

fn add(a: V, b: V) -> V { [a[0] + b[0], a[1] + b[1], a[2] + b[2]] }
fn sub(a: V, b: V) -> V { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
fn mul(a: V, k: f32) -> V { [a[0] * k, a[1] * k, a[2] * k] }
fn had(a: V, b: V) -> V { [a[0] * b[0], a[1] * b[1], a[2] * b[2]] }
fn dot(a: V, b: V) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
fn cross(a: V, b: V) -> V { [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]] }
fn norm(a: V) -> V { let l = dot(a, a).sqrt(); if l > 0.0 { mul(a, 1.0 / l) } else { a } }
fn mix(a: V, b: V, k: f32) -> V { add(a, mul(sub(b, a), k)) }

// ---------------------------------------------------------------- PNG in
struct Bits<'a> { d: &'a [u8], pos: usize, acc: u64, n: u32 }
impl Bits<'_> {
    fn need(&mut self, k: u32) {
        while self.n < k {
            self.acc |= (*self.d.get(self.pos).unwrap_or(&0) as u64) << self.n;
            self.pos += 1;
            self.n += 8;
        }
    }
    fn get(&mut self, k: u32) -> usize {
        self.need(k);
        let v = (self.acc & ((1 << k) - 1)) as usize;
        self.acc >>= k;
        self.n -= k;
        v
    }
}
/// A Huffman table: 15 bits of input to (symbol, length).
fn table(lens: &[u8]) -> Vec<(u16, u8)> {
    let mut out = vec![(0, 0); 1 << 15];
    let mut code = 0usize;
    for len in 1..=15u8 {
        for (sym, &l) in lens.iter().enumerate() {
            if l == len {
                let rev = (code as u32).reverse_bits() as usize >> (32 - len as u32);
                let mut i = rev;
                while i < 1 << 15 {
                    out[i] = (sym as u16, len);
                    i += 1 << len;
                }
                code += 1;
            }
        }
        code <<= 1;
    }
    out
}
fn inflate(data: &[u8], size: usize) -> Vec<u8> {
    let mut b = Bits { d: data, pos: 2, acc: 0, n: 0 };
    let mut out = Vec::with_capacity(size);
    let sym = |b: &mut Bits, t: &[(u16, u8)]| {
        b.need(15);
        let (s, l) = t[(b.acc & 0x7fff) as usize];
        assert!(l > 0, "bad PNG data");
        b.acc >>= l;
        b.n -= l as u32;
        s as usize
    };
    loop {
        let last = b.get(1);
        let (lit, dist) = match b.get(2) {
            0 => {
                let drop = b.n % 8;
                b.get(drop);
                let len = b.get(16);
                b.get(16);
                for _ in 0..len {
                    let v = b.get(8) as u8;
                    out.push(v);
                }
                if last == 1 { return out; }
                continue;
            }
            1 => {
                let mut l = [8u8; 288];
                l[144..256].fill(9);
                l[256..280].fill(7);
                (table(&l), table(&[5; 30]))
            }
            _ => {
                let (hl, hd, hc) = (b.get(5) + 257, b.get(5) + 1, b.get(4) + 4);
                let mut cl = [0u8; 19];
                for i in [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15].into_iter().take(hc) {
                    cl[i] = b.get(3) as u8;
                }
                let ct = table(&cl);
                let mut l = Vec::new();
                while l.len() < hl + hd {
                    match sym(&mut b, &ct) {
                        16 => { let v = *l.last().unwrap(); for _ in 0..3 + b.get(2) { l.push(v); } }
                        17 => for _ in 0..3 + b.get(3) { l.push(0) },
                        18 => for _ in 0..11 + b.get(7) { l.push(0) },
                        v => l.push(v as u8),
                    }
                }
                (table(&l[..hl]), table(&l[hl..]))
            }
        };
        loop {
            let s = sym(&mut b, &lit);
            if s < 256 { out.push(s as u8); continue; }
            if s == 256 { break; }
            let k = s - 257;
            let len = if k < 8 { k + 3 } else if k == 28 { 258 } else { let e = (k - 4) / 4; ((4 + k % 4) << e) + 3 + b.get(e as u32) };
            let d = sym(&mut b, &dist);
            let far = if d < 4 { d + 1 } else { let e = (d - 2) / 2; ((2 + d % 2) << e) + 1 + b.get(e as u32) };
            let from = out.len() - far;
            for i in 0..len { let v = out[from + i]; out.push(v); }
        }
        if last == 1 { return out; }
    }
}

struct Tex { w: usize, h: usize, d: Vec<u8> }
fn read_png(path: &std::path::Path) -> Tex {
    let f = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let be = |p: usize| u32::from_be_bytes(f[p..p + 4].try_into().unwrap()) as usize;
    let (mut p, mut w, mut h, mut ch, mut z) = (8, 0, 0, 4, Vec::new());
    while p < f.len() {
        let len = be(p);
        match &f[p + 4..p + 8] {
            b"IHDR" => {
                w = be(p + 8);
                h = be(p + 12);
                assert!(f[p + 16] == 8 && f[p + 20] == 0, "only 8-bit PNG without interlace");
                ch = match f[p + 17] { 2 => 3, 6 => 4, t => panic!("PNG colour type {t}") };
            }
            b"IDAT" => z.extend_from_slice(&f[p + 8..p + 8 + len]),
            _ => {}
        }
        p += 12 + len;
    }
    let stride = w * ch;
    let raw = inflate(&z, (stride + 1) * h);
    let mut d = vec![255u8; w * h * 4];
    let (mut prev, mut cur) = (vec![0u8; stride], vec![0u8; stride]);
    for y in 0..h {
        let row = &raw[y * (stride + 1)..(y + 1) * (stride + 1)];
        for i in 0..stride {
            let a = if i >= ch { cur[i - ch] as i32 } else { 0 };
            let (b, c) = (prev[i] as i32, if i >= ch { prev[i - ch] as i32 } else { 0 });
            let add = match row[0] {
                0 => 0,
                1 => a,
                2 => b,
                3 => (a + b) >> 1,
                _ => { let q = a + b - c; let (pa, pb, pc) = ((q - a).abs(), (q - b).abs(), (q - c).abs()); if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c } }
            };
            cur[i] = (row[i + 1] as i32 + add) as u8;
        }
        for x in 0..w { d[(y * w + x) * 4..(y * w + x) * 4 + ch].copy_from_slice(&cur[x * ch..(x + 1) * ch]); }
        std::mem::swap(&mut prev, &mut cur);
    }
    Tex { w, h, d }
}
impl Tex {
    fn at(&self, u: f32, v: f32) -> [f32; 4] {
        let x = (u - 0.5).clamp(0.0, self.w as f32 - 1.01);
        let y = (v - 0.5).clamp(0.0, self.h as f32 - 1.01);
        let (x0, y0) = (x as usize, y as usize);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let a = (y0 * self.w + x0) * 4;
        let c = a + self.w * 4;
        let w = [(1.0 - fx) * (1.0 - fy), fx * (1.0 - fy), (1.0 - fx) * fy, fx * fy];
        std::array::from_fn(|k| (self.d[a + k] as f32 * w[0] + self.d[a + 4 + k] as f32 * w[1] + self.d[c + k] as f32 * w[2] + self.d[c + 4 + k] as f32 * w[3]) / 255.0)
    }
}

// ---------------------------------------------------------------- the bounding volume hierarchy, split by surface area
#[derive(Clone, Copy)]
struct Bx { lo: V, hi: V }
const EMPTY: Bx = Bx { lo: [1e30; 3], hi: [-1e30; 3] };
impl Bx {
    fn grow(&mut self, o: &Bx) { for k in 0..3 { self.lo[k] = self.lo[k].min(o.lo[k]); self.hi[k] = self.hi[k].max(o.hi[k]); } }
    fn area(&self) -> f32 { let d = sub(self.hi, self.lo); if d[0] < 0.0 { 0.0 } else { d[0] * d[1] + d[1] * d[2] + d[2] * d[0] } }
    fn enter(&self, o: V, inv: V, tmax: f32) -> f32 {
        let (mut t0, mut t1) = (0.0f32, tmax);
        for k in 0..3 {
            let (a, b) = ((self.lo[k] - o[k]) * inv[k], (self.hi[k] - o[k]) * inv[k]);
            t0 = t0.max(a.min(b));
            t1 = t1.min(a.max(b));
        }
        if t0 <= t1 { t0 } else { f32::INFINITY }
    }
}
/// n > 0: a leaf of n triangles from `at`. n = 0: its children are at `at` and `at + 1`.
struct Node { b: Bx, at: u32, n: u32 }
/// A triangle for the hit test, in double precision: a board outline makes long thin triangles, and single precision
/// puts the hit on the wrong side of them.
struct Hot { a: [f64; 3], e1: [f64; 3], e2: [f64; 3] }

fn build(tris: &[f32]) -> (Vec<Node>, Vec<u32>) {
    let n = tris.len() / T;
    let boxes: Vec<Bx> = (0..n).map(|i| {
        let mut b = EMPTY;
        for c in 0..3 { let p: V = tris[i * T + c * 3..i * T + c * 3 + 3].try_into().unwrap(); b.grow(&Bx { lo: p, hi: p }); }
        b
    }).collect();
    let mid = |i: u32, k: usize| boxes[i as usize].lo[k] + boxes[i as usize].hi[k];
    let mut order: Vec<u32> = (0..n as u32).collect();
    let mut nodes = vec![Node { b: EMPTY, at: 0, n: n as u32 }];
    let mut todo = vec![0usize];
    while let Some(id) = todo.pop() {
        let (at, len) = (nodes[id].at as usize, nodes[id].n as usize);
        let set = &mut order[at..at + len];
        let (mut b, mut cb) = (EMPTY, EMPTY);
        for &i in set.iter() {
            b.grow(&boxes[i as usize]);
            let m = [mid(i, 0), mid(i, 1), mid(i, 2)];
            cb.grow(&Bx { lo: m, hi: m });
        }
        nodes[id].b = b;
        if len <= 2 { continue; }
        let mut best = (len as f32 * b.area(), 0, 0.0);
        for k in 0..3 {
            let span = cb.hi[k] - cb.lo[k];
            if span < 1e-6 { continue; }
            let mut bins = [(EMPTY, 0u32); 16];
            for &i in set.iter() {
                let q = &mut bins[(((mid(i, k) - cb.lo[k]) / span * 16.0) as usize).min(15)];
                q.0.grow(&boxes[i as usize]);
                q.1 += 1;
            }
            let mut right = [0.0f32; 16];
            let (mut rb, mut rn) = (EMPTY, 0);
            for s in (1..16).rev() { rb.grow(&bins[s].0); rn += bins[s].1; right[s] = rb.area() * rn as f32; }
            let (mut lb, mut ln) = (EMPTY, 0);
            for s in 1..16 {
                lb.grow(&bins[s - 1].0);
                ln += bins[s - 1].1;
                let cost = lb.area() * ln as f32 + right[s] + b.area() * 0.6;
                if cost < best.0 && ln > 0 && ln < len as u32 { best = (cost, k, cb.lo[k] + span * s as f32 / 16.0); }
            }
        }
        if best.2 == 0.0 && len <= 8 { continue; }
        let mut cut = 0;
        for i in 0..len { if best.2 != 0.0 && mid(set[i], best.1) < best.2 { set.swap(i, cut); cut += 1; } }
        if cut == 0 || cut == len {
            if len <= 8 { continue; }
            let k = (0..3).max_by(|&p, &q| (cb.hi[p] - cb.lo[p]).total_cmp(&(cb.hi[q] - cb.lo[q]))).unwrap();
            set.sort_by(|&p, &q| mid(p, k).total_cmp(&mid(q, k)));
            cut = len / 2;
        }
        let kids = nodes.len();
        nodes.push(Node { b: EMPTY, at: at as u32, n: cut as u32 });
        nodes.push(Node { b: EMPTY, at: (at + cut) as u32, n: (len - cut) as u32 });
        nodes[id].at = kids as u32;
        nodes[id].n = 0;
        todo.push(kids);
        todo.push(kids + 1);
    }
    (nodes, order)
}

// ---------------------------------------------------------------- the scene
struct Light { c: V, u: V, v: V, ta: f32, tb: f32, rad: V }
struct Glow { pos: V, color: V, power: f32, reach: f32 }
struct Board { ox: f32, oy: f32, h: f32, scale: f32, map: usize, low: usize, high: usize }
struct Scene {
    clamp: f32, emit: f32, top: V, horizon: V,
    fz: f32, falb: V, frough: f32, fcoat: f32, fade: [f32; 2], sky: V, fc: [f32; 2],
    base: V, copper: V, silk: V, gold: V, rough: f32, coat: f32, gold_rough: f32, bump: f32,
    lights: Vec<Light>, glows: Vec<Glow>, boards: Vec<Board>, tex: Vec<Tex>,
    tris: Vec<f32>, hot: Vec<Hot>, nodes: Vec<Node>,
}

struct Rng(u32);
impl Rng {
    fn f(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / 16777216.0
    }
}

fn lin(c: f32) -> f32 { if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) } }

impl Scene {
    fn uv(&self, b: &Board, p: V) -> (f32, f32) { ((p[0] - b.ox) * b.scale, (b.h - (p[1] - b.oy)) * b.scale) }

    /// The closest hit, or any hit: (triangle, distance, two barycentrics).
    fn trace(&self, o: V, d: V, mut tmax: f32, any: bool) -> Option<(usize, f32, f32, f32)> {
        let inv = [1.0 / d[0], 1.0 / d[1], 1.0 / d[2]];
        let (od, dd): ([f64; 3], [f64; 3]) = (o.map(|v| v as f64), d.map(|v| v as f64));
        let c3 = |a: &[f64; 3], b: &[f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let d3 = |a: &[f64; 3], b: &[f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let mut stack = [(0u32, 0.0f32); 96];
        let mut sp = 0;
        let mut found = None;
        let mut at = 0usize;
        if self.nodes[0].b.enter(o, inv, tmax) == f32::INFINITY { return None; }
        loop {
            let n = &self.nodes[at];
            if n.n == 0 {
                let (a, b) = (n.at as usize, n.at as usize + 1);
                let (ta, tb) = (self.nodes[a].b.enter(o, inv, tmax), self.nodes[b].b.enter(o, inv, tmax));
                let (near, tn, far, tf) = if ta <= tb { (a, ta, b, tb) } else { (b, tb, a, ta) };
                if tn < f32::INFINITY {
                    if tf < f32::INFINITY { stack[sp] = (far as u32, tf); sp += 1; }
                    at = near;
                    continue;
                }
            } else {
                for i in n.at as usize..(n.at + n.n) as usize {
                    let h = &self.hot[i];
                    let q = c3(&dd, &h.e2);
                    let det = d3(&h.e1, &q);
                    if det.abs() < 1e-14 { continue; }
                    let inv_det = 1.0 / det;
                    let s = [od[0] - h.a[0], od[1] - h.a[1], od[2] - h.a[2]];
                    let u = d3(&s, &q) * inv_det;
                    if !(0.0..=1.0).contains(&u) { continue; }
                    let r = c3(&s, &h.e1);
                    let v = d3(&dd, &r) * inv_det;
                    if v < 0.0 || u + v > 1.0 { continue; }
                    let (t, u, v) = ((d3(&h.e2, &r) * inv_det) as f32, u as f32, v as f32);
                    if t < 1e-4 || t >= tmax { continue; }
                    let kind = self.tris[i * T + 21];
                    if any && kind == 3.0 { continue; }
                    if kind == 2.0 || kind == 5.0 {
                        // a hole through the board is painted white in its texture
                        let b = &self.boards[self.tris[i * T + 24] as usize];
                        let tx = &self.tex[b.map];
                        let (x, y) = self.uv(b, add(o, mul(d, t)));
                        if x >= 0.0 && y >= 0.0 && x < tx.w as f32 && y < tx.h as f32 {
                            let p = tx.at(x, y);
                            if p[0] > 0.6 && p[1] > 0.6 && p[2] > 0.6 { continue; }
                        }
                    }
                    tmax = t;
                    found = Some((i, t, u, v));
                    if any { return found; }
                }
            }
            loop {
                if sp == 0 { return found; }
                sp -= 1;
                if stack[sp].1 < tmax { at = stack[sp].0 as usize; break; }
            }
        }
    }
    fn shadowed(&self, o: V, d: V, tmax: f32) -> bool {
        if d[2] < 0.0 { let t = (self.fz - o[2]) / d[2]; if t > 1e-4 && t < tmax { return true; } }
        self.trace(o, d, tmax, true).is_some()
    }

    /// `pdf`: how likely the bounce was to go this way; None for a ray from the camera. A box counts here only as far as
    /// the bounce was the better way to find it: the rest was added by from_box().
    fn env(&self, d: V, pdf: Option<(f32, f32)>) -> V {
        let mut out = mix(self.horizon, self.top, d[2].max(0.0));
        {
            for l in &self.lights {
                let dc = dot(d, l.c);
                if dc <= 0.0 { continue; }
                let (s, t) = ((dot(d, l.u) / dc / l.ta).abs(), (dot(d, l.v) / dc / l.tb).abs());
                if s < 1.0 && t < 1.0 {
                    let share = pdf.map_or(1.0, |(p, picks)| p / (p + picks / (4.0 * l.ta * l.tb * dc * dc * dc)));
                    out = add(out, mul(l.rad, share * ((1.0 - s) * 8.0).min(1.0) * ((1.0 - t) * 8.0).min(1.0)));
                }
            }
        }
        out
    }

    /// Light from one soft box at a point, through the place (a, b) of its unit square, times what `surface` does with
    /// light from that direction.
    fn from_box(&self, l: &Light, p: V, n: V, a: f32, b: f32, picks: f32, surface: &dyn Fn(V, f32) -> (V, f32)) -> V {
        let (s, t) = (a * 2.0 - 1.0, b * 2.0 - 1.0);
        let d = norm(add(l.c, add(mul(l.u, s * l.ta), mul(l.v, t * l.tb))));
        let c = dot(d, n);
        if c <= 0.0 || self.shadowed(p, d, 1e30) { return [0.0; 3]; }
        let dc = dot(d, l.c);
        let edge = ((1.0 - s.abs()) * 8.0).min(1.0) * ((1.0 - t.abs()) * 8.0).min(1.0);
        let (r, pdf) = surface(d, c);
        let here = picks / (4.0 * l.ta * l.tb * dc * dc * dc);
        had(r, mul(l.rad, edge / (here + pdf)))
    }

    /// `even`: evenly spread numbers for the first hit, two per light.
    fn sample(&self, mut o: V, mut d: V, rng: &mut Rng, even: &[f32]) -> V {
        let (mut tp, mut out, mut spec, mut pdf) = ([1.0f32; 3], [0.0f32; 3], true, None);
        for depth in 0..5 {
            let tf = if d[2] < 0.0 { (self.fz - o[2]) / d[2] } else { -1.0 };
            let (tmax, mut floor) = if tf > 1e-4 { (tf, true) } else { (1e30, false) };
            let hit = self.trace(o, d, tmax, false);
            if hit.is_some() { floor = false; } else if !floor {
                out = add(out, had(tp, self.env(d, pdf)));
                break;
            }
            let p = add(o, mul(d, hit.map_or(tmax, |h| h.1)));
            let (mut n, mut col, mut rough, mut metal, mut coat) = ([0.0, 0.0, 1.0], self.falb, self.frough, false, self.fcoat);
            if floor {
                let r = ((p[0] - self.fc[0]).powi(2) + (p[1] - self.fc[1]).powi(2)).sqrt();
                let k = ((r - self.fade[0]) / (self.fade[1] - self.fade[0])).clamp(0.0, 1.0);
                if rng.f() < k * k * (3.0 - 2.0 * k) { out = add(out, had(tp, self.sky)); break; }
            } else if let Some((i, _, u, v)) = hit {
                let q = &self.tris[i * T..i * T + T];
                let w = 1.0 - u - v;
                n = std::array::from_fn(|k| q[9 + k] * w + q[12 + k] * u + q[15 + k] * v);
                col = [q[18], q[19], q[20]];
                rough = q[22];
                coat = 0.04;
                if q[21] == 3.0 {
                    if spec { out = add(out, mul(had(tp, col), self.emit)); }
                    break;
                }
                metal = q[21] == 1.0;
                let b = &self.boards[q[24] as usize];
                let (x, y) = self.uv(b, p);
                if q[21] == 2.0 {
                    let tx = &self.tex[b.map];
                    let [gold, copper, silk, _] = tx.at(x, y);
                    if gold > 0.5 && silk > 0.5 && copper < 0.4 {
                        col = [0.012; 3];           // the wall of a drilled hole
                        rough = 0.9;
                        coat = 0.02;
                    } else {
                        col = mix(mix(self.base, self.copper, copper), self.silk, silk);
                        rough = self.rough + (0.55 - self.rough) * silk;
                        coat = self.coat;
                        if rng.f() < gold { metal = true; col = self.gold; rough = self.gold_rough; }
                        // the copper under the mask stands proud of the board: a bump from the height difference
                        let height = |x: f32, y: f32| { let q = tx.at(x, y); q[1] * 0.04 + q[2] * 0.012 - q[0] * 0.02 };
                        let g = self.bump * b.scale * 0.5;
                        n = [-(height(x + 1.0, y) - height(x - 1.0, y)) * g, (height(x, y + 1.0) - height(x, y - 1.0)) * g, 1.0];
                    }
                } else if q[23] > 0.0 {
                    let c = self.tex[if q[23] == 1.0 { b.low } else { b.high }].at(x, y);
                    let a = c[3];
                    if a > 0.01 {
                        let ink = [lin(c[0] / a), lin(c[1] / a), lin(c[2] / a)];
                        if !metal { col = mix(col, ink, a); } else if rng.f() < a { metal = false; col = ink; rough = 0.6; }
                    }
                }
            }
            n = norm(n);
            let mut cos_o = -dot(d, n);
            if cos_o < 0.0 { n = mul(n, -1.0); cos_o = -cos_o; }
            let cos_o = cos_o.max(1e-3);
            let f5 = (1.0 - cos_o).max(0.0).powi(5);
            let fres = coat + (1.0 - coat) * f5;
            let p_spec = if metal { 1.0 } else { (fres * 1.6).clamp(0.06, 0.9) };
            let t1 = norm(cross(if n[0].abs() > 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] }, n));
            let t2 = cross(n, t1);
            let turn = |r: f32, a: f32, c: f32| add(add(mul(t1, r * a.cos()), mul(t2, r * a.sin())), mul(n, c));
            let from = add(p, mul(n, 2e-3));
            // The soft boxes, sampled directly, and weighed against the chance that the bounce below finds them by itself:
            // a rough surface gets its light mostly from here, a polished one mostly from the bounce.
            let a2 = (rough * rough).max(1e-4).powi(2);
            let mirror = if metal { mix(col, [1.0; 3], f5) } else { [fres; 3] };
            let body = if metal { [0.0; 3] } else { mul(col, (1.0 - fres) / PI) };
            let back = mul(d, -1.0);
            let surface = |l: V, c: f32| {
                let h = norm(add(l, back));
                let (nh, vh) = (dot(n, h).max(0.0), dot(back, h).max(1e-3));
                let q = nh * nh * (a2 - 1.0) + 1.0;
                let ps = a2 / (PI * q * q) * nh / (4.0 * vh);
                (add(mul(body, c), mul(mirror, ps)), p_spec * ps + (1.0 - p_spec) * c / PI)
            };
            let picks = if depth == 0 { 1.0 } else { 1.0 / self.lights.len() as f32 };
            {
                if depth == 0 {
                    for (l, r) in self.lights.iter().zip(even.chunks(2)) { out = add(out, had(tp, self.from_box(l, from, n, r[0], r[1], picks, &surface))); }
                } else {
                    let l = &self.lights[(rng.f() * self.lights.len() as f32) as usize];
                    let (a, b) = (rng.f(), rng.f());
                    out = add(out, had(tp, self.from_box(l, from, n, a, b, picks, &surface)));
                }
            }
            if rng.f() < p_spec {
                let u = rng.f();
                let ct = ((1.0 - u) / (1.0 + (a2 - 1.0) * u)).max(0.0).sqrt();
                let h = turn((1.0 - ct * ct).max(0.0).sqrt(), rng.f() * 2.0 * PI, ct);
                d = sub(d, mul(h, 2.0 * dot(d, h)));
                if dot(d, n) <= 0.0 { break; }
                tp = if metal { had(tp, mix(col, [1.0; 3], f5)) } else { mul(tp, fres / p_spec) };
                spec = true;
            } else {
                tp = mul(had(tp, col), (1.0 - fres) / (1.0 - p_spec));
                for g in &self.glows {
                    let v = sub(g.pos, p);
                    let d2 = dot(v, v);
                    if d2 > g.reach * g.reach { continue; }
                    let far = d2.sqrt();
                    let to = mul(v, 1.0 / far);
                    let c = dot(to, n);
                    if c > 0.0 && !self.shadowed(from, to, far - 0.05) {
                        out = add(out, mul(had(tp, g.color), c / PI * g.power / (d2 + 0.3) * (1.0 - far / g.reach)));
                    }
                }
                let u = rng.f();
                d = turn(u.sqrt(), rng.f() * 2.0 * PI, (1.0 - u).sqrt());
                spec = false;
            }
            pdf = Some((surface(d, dot(d, n).max(0.0)).1, picks));
            for v in &mut d { if *v == 0.0 { *v = 1e-9; } }
            o = from;
            if depth > 1 {
                let q = tp[0].max(tp[1]).max(tp[2]);
                if q < 0.02 { break; }
                if q < 0.6 { if rng.f() > q { break; } tp = mul(tp, 1.0 / q); }
            }
        }
        std::array::from_fn(|k| out[k].min(self.clamp))
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = std::path::PathBuf::from(&args[1]);
    let text = std::fs::read_to_string(&args[2]).expect("scene");
    let mut it = text.split_whitespace();
    let mut f = || it.next().expect("scene ends early").parse::<f32>().expect("number");
    macro_rules! v { () => { [f(), f(), f()] }; }
    let (w, h, spp, threads) = (f() as usize, f() as usize, f() as usize, f() as usize);
    let (clamp, emit, top, horizon) = (f(), f(), v!(), v!());
    let (fz, falb, frough, fcoat, fade, sky, fc) = (f(), v!(), f(), f(), [f(), f()], v!(), [f(), f()]);
    let (base, copper, silk, gold, rough, coat, gold_rough, bump) = (v!(), v!(), v!(), v!(), f(), f(), f(), f());
    let (pos, target, fov, aperture) = (v!(), v!(), f(), f());
    let lights = (0..f() as usize).map(|_| {
        let (dir, half, rad): (V, [f32; 2], V) = (v!(), [f(), f()], v!());
        let c = norm(dir);
        let u = norm(cross(c, if c[2].abs() > 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] }));
        Light { c, u, v: cross(c, u), ta: half[0].to_radians().tan(), tb: half[1].to_radians().tan(), rad }
    }).collect::<Vec<_>>();
    let glows = (0..f() as usize).map(|_| Glow { pos: v!(), color: v!(), power: f(), reach: f() }).collect();
    let boards = (0..f() as usize).map(|_| Board { ox: f(), oy: f(), h: f(), scale: f(), map: f() as usize, low: f() as usize, high: f() as usize }).collect();
    let tex = it.map(|name| read_png(&dir.join(name))).collect();
    let raw: Vec<f32> = std::fs::read(&args[3]).expect("triangles").chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
    let (nodes, order) = build(&raw);
    let mut tris = Vec::with_capacity(raw.len());
    for &i in &order { tris.extend_from_slice(&raw[i as usize * T..(i as usize + 1) * T]); }
    let hot = tris.chunks_exact(T).map(|q| { let p = |k: usize| q[k] as f64; Hot { a: [p(0), p(1), p(2)], e1: [p(3) - p(0), p(4) - p(1), p(5) - p(2)], e2: [p(6) - p(0), p(7) - p(1), p(8) - p(2)] } }).collect();
    let sc = Scene { clamp, emit, top, horizon, fz, falb, frough, fcoat, fade, sky, fc, base, copper, silk, gold, rough, coat, gold_rough, bump, lights, glows, boards, tex, tris, hot, nodes };

    let fwd = norm(sub(target, pos));
    let right = norm(cross(fwd, [0.0, 0.0, 1.0]));
    let up = cross(right, fwd);
    let (tan_h, aspect) = ((fov * PI / 360.0).tan(), w as f32 / h as f32);
    let focus = dot(sub(target, pos), sub(target, pos)).sqrt();
    // 4 numbers for the pixel and the lens, 2 for each light, from the additive sequence of square roots of primes
    let dims = 4 + 2 * sc.lights.len();
    let steps: Vec<f64> = [2.0f64, 3.0, 5.0, 7.0, 11.0, 13.0, 17.0, 19.0, 23.0, 29.0, 31.0, 37.0, 41.0, 43.0, 47.0, 53.0].iter().take(dims).map(|p| p.sqrt().fract()).collect();
    assert!(steps.len() == dims, "too many lights");
    let next = AtomicUsize::new(0);
    let image = Mutex::new(vec![0.0f32; w * h * 3]);
    std::thread::scope(|s| {
        for _ in 0..threads.max(1) {
            s.spawn(|| loop {
                let y = next.fetch_add(1, Relaxed);
                if y >= h { break; }
                let mut row = vec![0.0f32; w * 3];
                let mut even = vec![0.0f32; dims];
                for x in 0..w {
                    let mut rng = Rng((y as u32).wrapping_mul(9781).wrapping_add((x as u32).wrapping_mul(6271)).wrapping_add(1).wrapping_mul(2654435761) | 1);
                    for _ in 0..4 { rng.f(); }
                    let shift: Vec<f64> = (0..dims).map(|_| rng.f() as f64).collect();
                    let mut sum = [0.0f32; 3];
                    for k in 0..spp {
                        for i in 0..dims { even[i] = ((shift[i] + k as f64 * steps[i]).fract() as f32).min(0.999999); }
                        let sx = ((x as f32 + even[0]) / w as f32 * 2.0 - 1.0) * tan_h * aspect;
                        let sy = (1.0 - (y as f32 + even[1]) / h as f32 * 2.0) * tan_h;
                        let ray = add(fwd, add(mul(right, sx), mul(up, sy)));
                        let (a, r) = (even[2] * 2.0 * PI, even[3].sqrt() * aperture);
                        let o = add(pos, add(mul(right, a.cos() * r), mul(up, a.sin() * r)));
                        let mut d = norm(sub(add(pos, mul(ray, focus)), o));
                        for v in &mut d { if *v == 0.0 { *v = 1e-9; } }
                        sum = add(sum, sc.sample(o, d, &mut rng, &even[4..]));
                    }
                    row[x * 3..x * 3 + 3].copy_from_slice(&mul(sum, 1.0 / spp as f32));
                }
                image.lock().unwrap()[y * w * 3..(y + 1) * w * 3].copy_from_slice(&row);
            });
        }
    });
    let bytes: Vec<u8> = image.into_inner().unwrap().iter().flat_map(|v| v.to_le_bytes()).collect();
    std::fs::write(&args[4], bytes).expect("write the picture");
}
