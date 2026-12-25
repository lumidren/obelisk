//! Random designs, for testing the back ends against each other.
//!
//! `random_design(seed, size)` builds a legal design out of random operators,
//! widths, registers and memories. It has no purpose as hardware. Its value
//! is that the fast simulator, the gate netlist and the Verilog round trip
//! must agree on it, and they share no code below the IR.

use crate::ir::*;
use kit::Rng;

struct Gen {
    b: Builder,
    r: Rng,
    pool: Vec<Sig>,
    line: u32,
    names: u32,
}

impl Gen {
    fn loc(&mut self) -> SrcLoc {
        self.line += 1;
        self.b.loc("fuzz/generated.rs", self.line, 1)
    }

    fn width(&mut self) -> u32 {
        match self.r.below(10) {
            0 => 1,
            1 => 8,
            2 => 16,
            3 => 32,
            4 => 64,
            5 => self.r.range(2, 7) as u32,
            6 => self.r.range(57, 64) as u32,
            _ => self.r.range(1, 64) as u32,
        }
    }

    fn pick(&mut self) -> Sig {
        // Favour recent signals so the logic gets deep, not just wide.
        let n = self.pool.len() as u64;
        let i = if self.r.chance(1, 2) && n > 8 { n - 1 - self.r.below(8) } else { self.r.below(n) };
        self.pool[i as usize]
    }

    /// Bring a signal to width `w` by slicing or extending.
    fn fit(&mut self, s: Sig, w: u32) -> Sig {
        let loc = self.loc();
        let sw = s.width();
        if sw == w {
            s
        } else if sw > w {
            let lo = self.r.below((sw - w + 1) as u64) as u32;
            self.b.node(Op::Slice(s.id(), lo), w, loc).unwrap()
        } else if self.r.chance(1, 2) {
            self.b.node(Op::Zext(s.id()), w, loc).unwrap()
        } else {
            self.b.node(Op::Sext(s.id()), w, loc).unwrap()
        }
    }

    fn operand(&mut self, w: u32) -> Sig {
        if self.r.chance(1, 8) {
            let loc = self.loc();
            let v = self.r.corner_bits(w);
            return self.b.konst(v, w, loc).unwrap();
        }
        let s = self.pick();
        self.fit(s, w)
    }

    fn maybe_name(&mut self, s: Sig) {
        if self.r.chance(1, 3) && self.b.name(s.id()).is_none() {
            self.names += 1;
            let n = match self.r.below(4) {
                0 => format!("sig{}", self.names),
                1 => format!("reg{}", self.names), // collides with nothing, but looks like a keyword
                2 => "wire".to_string(),           // a Verilog keyword, and a duplicate name
                _ => format!("n_{}", self.names),
            };
            self.b.set_name(s.id(), &n);
        }
    }

    fn random_node(&mut self) {
        let w = self.width();
        let loc = self.loc();
        let s = match self.r.below(21) {
            0 => {
                let a = self.operand(w);
                self.b.node(Op::Not(a.id()), w, loc)
            }
            1 => {
                let (a, b) = (self.operand(w), self.operand(w));
                self.b.node(Op::And(a.id(), b.id()), w, loc)
            }
            2 => {
                let (a, b) = (self.operand(w), self.operand(w));
                self.b.node(Op::Or(a.id(), b.id()), w, loc)
            }
            3 => {
                let (a, b) = (self.operand(w), self.operand(w));
                self.b.node(Op::Xor(a.id(), b.id()), w, loc)
            }
            4 | 5 => {
                let (a, b) = (self.operand(w), self.operand(w));
                self.b.node(Op::Add(a.id(), b.id()), w, loc)
            }
            6 => {
                let (a, b) = (self.operand(w), self.operand(w));
                self.b.node(Op::Sub(a.id(), b.id()), w, loc)
            }
            7 => {
                let (a, b) = (self.operand(w), self.operand(w));
                self.b.node(Op::Eq(a.id(), b.id()), 1, loc)
            }
            8 => {
                let (a, b) = (self.operand(w), self.operand(w));
                self.b.node(Op::Ltu(a.id(), b.id()), 1, loc)
            }
            9 => {
                let (a, b) = (self.operand(w), self.operand(w));
                self.b.node(Op::Lts(a.id(), b.id()), 1, loc)
            }
            10 | 11 | 12 => {
                let a = self.operand(w);
                // Shift amounts of every width, including far too wide.
                let aw = self.r.range(1, 8) as u32;
                let amt = self.operand(aw);
                let op = match self.r.below(3) {
                    0 => Op::Shl(a.id(), amt.id()),
                    1 => Op::Shr(a.id(), amt.id()),
                    _ => Op::Sra(a.id(), amt.id()),
                };
                self.b.node(op, w, loc)
            }
            13 | 14 => {
                let sel = self.operand(1);
                let (a, b) = (self.operand(w), self.operand(w));
                self.b.node(Op::Mux(sel.id(), a.id(), b.id()), w, loc)
            }
            15 => {
                if w < 2 {
                    return;
                }
                let hi_w = self.r.range(1, (w - 1) as u64) as u32;
                let (a, b) = (self.operand(hi_w), self.operand(w - hi_w));
                self.b.node(Op::Cat(a.id(), b.id()), w, loc)
            }
            16 => {
                let a = self.operand(w);
                self.b.node(Op::RedOr(a.id()), 1, loc)
            }
            17 => {
                let a = self.operand(w);
                self.b.node(Op::RedAnd(a.id()), 1, loc)
            }
            18 => {
                let a = self.operand(w);
                self.b.node(Op::RedXor(a.id()), 1, loc)
            }
            19 => {
                let a = self.operand(w);
                self.b.wire("w", w, loc).map(|wire| {
                    self.b.assign(wire, a).unwrap();
                    wire
                })
            }
            _ => {
                let s = self.pick();
                let sw = s.width();
                let lw = self.r.range(1, sw as u64) as u32;
                let lo = self.r.below((sw - lw + 1) as u64) as u32;
                self.b.node(Op::Slice(s.id(), lo), lw, loc)
            }
        }
        .expect("the generator only builds legal nodes");
        self.maybe_name(s);
        self.pool.push(s);
    }
}

/// Build a random legal design. The same seed always gives the same design.
pub fn random_design(seed: u64, size: usize) -> Design {
    let mut g = Gen {
        b: Builder::new(&format!("fuzz_{seed}")),
        r: Rng::new(seed ^ 0x0BE1_15C0),
        pool: Vec::new(),
        line: 0,
        names: 0,
    };

    let n_in = g.r.range(1, 4);
    for i in 0..n_in {
        let w = g.width();
        let loc = g.loc();
        let s = g.b.input(&format!("in{i}"), w, loc).unwrap();
        g.pool.push(s);
    }

    let n_reg = g.r.below(5);
    let mut regs = Vec::new();
    for i in 0..n_reg {
        let w = g.width();
        let loc = g.loc();
        let init = g.r.corner_bits(w);
        let (idx, q) = g.b.reg(&format!("r{i}"), w, init, loc).unwrap();
        regs.push((idx, q));
        g.pool.push(q);
    }

    let n_mem = g.r.below(3);
    let mut mems = Vec::new();
    for i in 0..n_mem {
        let depth = 1u32 << g.r.range(1, 5);
        let w = g.width();
        let loc = g.loc();
        let m = g.b.mem(&format!("m{i}"), depth, w, loc).unwrap();
        if g.r.chance(1, 2) {
            let n = g.r.range(1, depth as u64) as usize;
            let data: Vec<u64> = (0..n).map(|_| g.r.bits(w)).collect();
            g.b.mem_init(m, &data).unwrap();
        }
        mems.push((m, depth.trailing_zeros(), w));
    }

    let mut scopes_open = 0;
    for step in 0..size {
        if g.r.chance(1, 12) && scopes_open < 3 {
            g.b.push_scope(&format!("blk{step}"));
            scopes_open += 1;
        } else if g.r.chance(1, 12) && scopes_open > 0 {
            g.b.pop_scope();
            scopes_open -= 1;
        }
        // Memory reads appear in the middle of the logic.
        if !mems.is_empty() && g.r.chance(1, 10) {
            let (m, aw, _) = *g.r.pick(&mems);
            let addr = g.operand(aw);
            let loc = g.loc();
            let s = if g.r.chance(1, 2) {
                g.b.mem_read(m, addr, None, loc).unwrap()
            } else {
                let en = g.operand(1);
                g.b.mem_read(m, addr, Some(en), loc).unwrap()
            };
            g.maybe_name(s);
            g.pool.push(s);
            continue;
        }
        g.random_node();
    }
    while scopes_open > 0 {
        g.b.pop_scope();
        scopes_open -= 1;
    }

    for &(m, aw, w) in &mems {
        for _ in 0..g.r.range(1, 2) {
            let en = g.operand(1);
            let addr = g.operand(aw);
            let data = g.operand(w);
            g.b.mem_write(m, en, addr, data).unwrap();
        }
    }

    for &(idx, q) in &regs {
        let w = q.width();
        if g.r.chance(2, 3) {
            let v = g.operand(w);
            g.b.reg_next(idx, v).unwrap();
        }
        for _ in 0..g.r.below(3) {
            let c = g.operand(1);
            let v = g.operand(w);
            let loc = g.loc();
            g.b.reg_when(idx, c, v, loc).unwrap();
        }
    }

    let n_out = g.r.range(1, 4);
    for i in 0..n_out {
        let s = g.pick();
        g.b.output(&format!("out{i}"), s).unwrap();
    }
    if let Some(&(_, q)) = regs.first() {
        g.b.output("state", q).unwrap();
    }

    g.b.finish().expect("the generator only builds legal designs")
}
