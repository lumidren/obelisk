//! Unrolling a gate netlist over time into a SAT formula.
//!
//! Frame `t` holds the value of every gate during clock cycle `t`. A
//! flip-flop at frame `t` is its data input at frame `t - 1`; at frame 0 it
//! is its reset value ([`Init::Reset`]) or a free variable ([`Init::Free`],
//! "any state at all", used for induction).
//!
//! Only the gates a question actually depends on are encoded (cone of
//! influence), so a property of one pipeline stage does not drag the UARTs
//! into the formula.
//!
//! **Memories** are too big to encode. Each is abstracted in one of two ways:
//!
//! * [`MemAbs::Free`]: every read returns an unconstrained value. Sound for
//!   any property that must hold whatever a memory contains.
//! * [`MemAbs::Word`]: one word is modelled exactly. Its address `a*` is a
//!   free constant, the same in every frame, and its contents `W` follow the
//!   write ports. Reads at `a*` return `W`; reads elsewhere are free. Because
//!   `a*` is arbitrary, a property proved about `W` holds for every word.
//!
//! Both are over-approximations: they allow every behaviour of the real
//! memory and more. A proof on the abstraction is a proof on the design. A
//! counterexample on the abstraction may be spurious.

use crate::solver::{Lit, Solver};
use quarry::gate::{Gate, Netlist};
use quarry::Design;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Init {
    /// Frame 0 is the reset state.
    Reset,
    /// Frame 0 is any state.
    Free,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemAbs {
    Free,
    Word,
}

const UNSET: u32 = u32::MAX;

pub struct Unroll<'a> {
    pub d: &'a Design,
    pub nl: &'a Netlist,
    init: Init,
    num_vars: u32,
    clauses: Vec<Vec<Lit>>,
    /// `frames[t][gate]` is the literal of that gate at frame `t`, or UNSET.
    frames: Vec<Vec<u32>>,
    mem_abs: Vec<MemAbs>,
    /// The tracked address `a*` of each memory (empty until first used).
    star: Vec<Vec<Lit>>,
    /// `words[mem][t]`: contents of the tracked word at frame `t`.
    words: Vec<Vec<Vec<Lit>>>,
    tru: Lit,
    // Structural sharing: one variable per distinct AND, XOR or select of
    // the same operands, whether it comes from the design or from a property.
    and_cache: HashMap<(Lit, Lit), Lit>,
    xor_cache: HashMap<(Lit, Lit), Lit>,
    ite_cache: HashMap<(Lit, Lit, Lit), Lit>,
    /// For a variable defined as an XOR: its two (positive) operands.
    xor_def: HashMap<u32, (Lit, Lit)>,
}

impl<'a> Unroll<'a> {
    /// `mem_abs` chooses the abstraction of each memory by its full name.
    pub fn new(d: &'a Design, nl: &'a Netlist, init: Init, mem_abs: &dyn Fn(&str) -> MemAbs) -> Unroll<'a> {
        let mut u = Unroll {
            d,
            nl,
            init,
            num_vars: 0,
            clauses: Vec::new(),
            frames: Vec::new(),
            mem_abs: nl.mems.iter().map(|m| mem_abs(&m.name)).collect(),
            star: vec![Vec::new(); nl.mems.len()],
            words: vec![Vec::new(); nl.mems.len()],
            tru: Lit(0),
            and_cache: HashMap::new(),
            xor_cache: HashMap::new(),
            ite_cache: HashMap::new(),
            xor_def: HashMap::new(),
        };
        u.tru = u.fresh();
        u.clauses.push(vec![u.tru]);
        u
    }

    pub fn num_vars(&self) -> u32 {
        self.num_vars
    }

    pub fn num_clauses(&self) -> usize {
        self.clauses.len()
    }

    /// The constant true literal.
    pub fn t(&self) -> Lit {
        self.tru
    }

    /// The constant false literal.
    pub fn f(&self) -> Lit {
        !self.tru
    }

    pub fn fresh(&mut self) -> Lit {
        self.num_vars += 1;
        Lit::pos(self.num_vars - 1)
    }

    pub fn fresh_bits(&mut self, n: usize) -> Vec<Lit> {
        (0..n).map(|_| self.fresh()).collect()
    }

    /// Add a clause to the formula.
    pub fn clause(&mut self, lits: &[Lit]) {
        self.clauses.push(lits.to_vec());
    }

    /// Require `l` to be true.
    pub fn assert(&mut self, l: Lit) {
        self.clauses.push(vec![l]);
    }

    // ---- formula building --------------------------------------------------

    pub fn and(&mut self, a: Lit, b: Lit) -> Lit {
        if a == self.f() || b == self.f() || a == !b {
            return self.f();
        }
        if a == self.tru || a == b {
            return b;
        }
        if b == self.tru {
            return a;
        }
        let key = if a < b { (a, b) } else { (b, a) };
        if let Some(&z) = self.and_cache.get(&key) {
            return z;
        }
        let z = self.fresh();
        self.clauses.push(vec![!z, a]);
        self.clauses.push(vec![!z, b]);
        self.clauses.push(vec![z, !a, !b]);
        self.and_cache.insert(key, z);
        z
    }

    pub fn or(&mut self, a: Lit, b: Lit) -> Lit {
        !self.and(!a, !b)
    }

    pub fn implies(&mut self, a: Lit, b: Lit) -> Lit {
        self.or(!a, b)
    }

    pub fn xor(&mut self, a: Lit, b: Lit) -> Lit {
        // Work on the positive literals; the signs only flip the result.
        let flip = a.is_neg() != b.is_neg();
        let (pa, pb) = (Lit::pos(a.var()), Lit::pos(b.var()));
        let fix = |l: Lit| if flip { !l } else { l };
        if pa == pb {
            return fix(self.f());
        }
        // The constant true is variable 0, positive.
        if pa == self.tru {
            return fix(!pb);
        }
        if pb == self.tru {
            return fix(!pa);
        }
        // x ^ (x ^ y) = y
        for (x, other) in [(pa, pb), (pb, pa)] {
            if let Some(&(p, q)) = self.xor_def.get(&other.var()) {
                if p == x {
                    return fix(q);
                }
                if q == x {
                    return fix(p);
                }
            }
        }
        let key = if pa < pb { (pa, pb) } else { (pb, pa) };
        if let Some(&z) = self.xor_cache.get(&key) {
            return fix(z);
        }
        let z = self.fresh();
        self.clauses.push(vec![!z, pa, pb]);
        self.clauses.push(vec![!z, !pa, !pb]);
        self.clauses.push(vec![z, !pa, pb]);
        self.clauses.push(vec![z, pa, !pb]);
        self.xor_cache.insert(key, z);
        self.xor_def.insert(z.var(), key);
        fix(z)
    }

    /// `s ? a : b`
    pub fn ite(&mut self, s: Lit, a: Lit, b: Lit) -> Lit {
        if s.is_neg() {
            return self.ite(!s, b, a);
        }
        if s == self.tru || a == b {
            return a;
        }
        if a == self.tru && b == self.f() {
            return s;
        }
        if a == self.f() && b == self.tru {
            return !s;
        }
        if a == !b {
            return self.xor(s, b);
        }
        if b == self.f() {
            return self.and(s, a);
        }
        if a == self.tru {
            return self.or(s, b);
        }
        if a == self.f() {
            return self.and(!s, b);
        }
        if b == self.tru {
            return self.or(!s, a);
        }
        if let Some(&z) = self.ite_cache.get(&(s, a, b)) {
            return z;
        }
        let z = self.fresh();
        self.clauses.push(vec![!s, !a, z]);
        self.clauses.push(vec![!s, a, !z]);
        self.clauses.push(vec![s, !b, z]);
        self.clauses.push(vec![s, b, !z]);
        // Redundant, but they let propagation see through the select.
        self.clauses.push(vec![!a, !b, z]);
        self.clauses.push(vec![a, b, !z]);
        self.ite_cache.insert((s, a, b), z);
        z
    }

    pub fn ite_bits(&mut self, s: Lit, a: &[Lit], b: &[Lit]) -> Vec<Lit> {
        assert_eq!(a.len(), b.len());
        (0..a.len()).map(|i| self.ite(s, a[i], b[i])).collect()
    }

    pub fn and_all(&mut self, lits: &[Lit]) -> Lit {
        let mut acc = self.tru;
        for &l in lits {
            acc = self.and(acc, l);
        }
        acc
    }

    pub fn or_all(&mut self, lits: &[Lit]) -> Lit {
        let mut acc = self.f();
        for &l in lits {
            acc = self.or(acc, l);
        }
        acc
    }

    /// Bitwise equality of two vectors.
    pub fn eq(&mut self, a: &[Lit], b: &[Lit]) -> Lit {
        assert_eq!(a.len(), b.len(), "eq of different widths");
        let mut acc = self.tru;
        for i in 0..a.len() {
            let x = self.xor(a[i], b[i]);
            acc = self.and(acc, !x);
        }
        acc
    }

    /// Equality of a vector with a constant.
    pub fn eq_const(&mut self, a: &[Lit], value: u64) -> Lit {
        let mut acc = self.tru;
        for (i, &l) in a.iter().enumerate() {
            let bit = (value >> i) & 1 == 1;
            acc = self.and(acc, if bit { l } else { !l });
        }
        acc
    }

    /// The constant `value` as `n` literals.
    pub fn constant(&self, value: u64, n: usize) -> Vec<Lit> {
        (0..n).map(|i| if (value >> i) & 1 == 1 { self.tru } else { self.f() }).collect()
    }

    // ---- the design over time ------------------------------------------------

    fn frame(&mut self, t: usize) -> &mut Vec<u32> {
        while self.frames.len() <= t {
            self.frames.push(vec![UNSET; self.nl.gates.len()]);
        }
        &mut self.frames[t]
    }

    fn known(&mut self, g: u32, t: usize) -> Option<Lit> {
        let v = self.frame(t)[g as usize];
        (v != UNSET).then_some(Lit(v))
    }

    /// The literal of gate `g` at frame `t`.
    pub fn gate(&mut self, g: u32, t: usize) -> Lit {
        let mut stack: Vec<(u32, usize)> = vec![(g, t)];
        while let Some(&(g, t)) = stack.last() {
            if self.known(g, t).is_some() {
                stack.pop();
                continue;
            }
            // Returns the literal of a fan-in, or schedules it and returns None.
            let need = |u: &mut Self, x: u32, tx: usize, stack: &mut Vec<(u32, usize)>| -> Option<Lit> {
                let k = u.known(x, tx);
                if k.is_none() {
                    stack.push((x, tx));
                }
                k
            };
            let lit = match self.nl.gates[g as usize] {
                Gate::Const(c) => Some(if c { self.tru } else { self.f() }),
                Gate::Input { .. } => Some(self.fresh()),
                Gate::Not(a) => need(self, a, t, &mut stack).map(|a| !a),
                Gate::And(a, b) | Gate::Or(a, b) | Gate::Xor(a, b) => {
                    let la = need(self, a, t, &mut stack);
                    let lb = need(self, b, t, &mut stack);
                    match (la, lb) {
                        (Some(x), Some(y)) => Some(match self.nl.gates[g as usize] {
                            Gate::And(..) => self.and(x, y),
                            Gate::Or(..) => self.or(x, y),
                            _ => self.xor(x, y),
                        }),
                        _ => None,
                    }
                }
                Gate::Mux(s, a, b) => {
                    let ls = need(self, s, t, &mut stack);
                    let la = need(self, a, t, &mut stack);
                    let lb = need(self, b, t, &mut stack);
                    match (ls, la, lb) {
                        (Some(s), Some(a), Some(b)) => Some(self.ite(s, a, b)),
                        _ => None,
                    }
                }
                Gate::Dff(idx) => {
                    let f = &self.nl.dffs[idx as usize];
                    let (d, init) = (f.d, f.init);
                    if t == 0 {
                        Some(match self.init {
                            Init::Reset => {
                                if init {
                                    self.tru
                                } else {
                                    self.f()
                                }
                            }
                            Init::Free => self.fresh(),
                        })
                    } else {
                        need(self, d, t - 1, &mut stack)
                    }
                }
                Gate::MemRd { mem, port, .. } => {
                    self.read_port(mem as usize, port as usize, t);
                    self.known(g, t)
                }
            };
            if let Some(l) = lit {
                self.frame(t)[g as usize] = l.0;
                stack.pop();
            }
        }
        self.known(g, t).unwrap()
    }

    pub fn gates(&mut self, gs: &[u32], t: usize) -> Vec<Lit> {
        gs.iter().map(|&g| self.gate(g, t)).collect()
    }

    /// The bits of a named design signal at frame `t`, least significant first.
    pub fn sig(&mut self, name: &str, t: usize) -> Vec<Lit> {
        let s = self.d.find(name).unwrap_or_else(|| panic!("no signal named '{name}'"));
        let bits = self.nl.node_bits[s.id() as usize].clone();
        self.gates(&bits, t)
    }

    /// A named 1-bit signal at frame `t`.
    pub fn bit(&mut self, name: &str, t: usize) -> Lit {
        let v = self.sig(name, t);
        assert_eq!(v.len(), 1, "'{name}' is {} bits wide", v.len());
        v[0]
    }

    pub fn mem_index(&self, name: &str) -> usize {
        self.nl.mems.iter().position(|m| m.name == name).unwrap_or_else(|| panic!("no memory '{name}'"))
    }

    /// The tracked address `a*` of a memory abstracted as [`MemAbs::Word`].
    pub fn star(&mut self, mem: usize) -> Vec<Lit> {
        assert_eq!(self.mem_abs[mem], MemAbs::Word, "memory '{}' is not word-tracked", self.nl.mems[mem].name);
        if self.star[mem].is_empty() {
            let aw = self.nl.mems[mem].depth.trailing_zeros() as usize;
            self.star[mem] = self.fresh_bits(aw);
        }
        self.star[mem].clone()
    }

    /// Contents of the tracked word of a memory at frame `t`.
    pub fn word(&mut self, mem: usize, t: usize) -> Vec<Lit> {
        assert_eq!(self.mem_abs[mem], MemAbs::Word);
        while self.words[mem].len() <= t {
            let tt = self.words[mem].len();
            let w = self.nl.mems[mem].w as usize;
            let next = if tt == 0 {
                let zero_init = self.nl.mems[mem].init.iter().all(|&x| x == 0);
                if self.init == Init::Reset && zero_init {
                    self.constant(0, w)
                } else {
                    // Any state, or initial contents that depend on the address.
                    self.fresh_bits(w)
                }
            } else {
                let star = self.star(mem);
                let mut cur = self.words[mem][tt - 1].clone();
                for p in 0..self.nl.mems[mem].wports.len() {
                    let (en, addr, data) = {
                        let port = &self.nl.mems[mem].wports[p];
                        (port.en, port.addr.clone(), port.data.clone())
                    };
                    let en = self.gate(en, tt - 1);
                    let addr = self.gates(&addr, tt - 1);
                    let data = self.gates(&data, tt - 1);
                    let hit = self.eq(&addr, &star);
                    let sel = self.and(en, hit);
                    cur = self.ite_bits(sel, &data, &cur);
                }
                cur
            };
            self.words[mem].push(next);
        }
        self.words[mem][t].clone()
    }

    /// Encode all data bits of one read port at frame `t`.
    fn read_port(&mut self, mem: usize, port: usize, t: usize) {
        let (addr, en, data) = {
            let p = &self.nl.mems[mem].rports[port];
            (p.addr.clone(), p.en, p.data.clone())
        };
        let w = data.len();
        let value: Vec<Lit> = match en {
            // Asynchronous: follows the address in the same frame.
            None => {
                let free = self.fresh_bits(w);
                match self.mem_abs[mem] {
                    MemAbs::Free => free,
                    MemAbs::Word => {
                        let a = self.gates(&addr, t);
                        let star = self.star(mem);
                        let hit = self.eq(&a, &star);
                        let word = self.word(mem, t);
                        self.ite_bits(hit, &word, &free)
                    }
                }
            }
            // Synchronous: latched at the previous edge when enabled.
            Some(en) => {
                if t == 0 {
                    match self.init {
                        Init::Reset => self.constant(0, w),
                        Init::Free => self.fresh_bits(w),
                    }
                } else {
                    let prev: Vec<Lit> = data.iter().map(|&g| self.gate(g, t - 1)).collect();
                    let en = self.gate(en, t - 1);
                    let free = self.fresh_bits(w);
                    let read = match self.mem_abs[mem] {
                        MemAbs::Free => free,
                        MemAbs::Word => {
                            let a = self.gates(&addr, t - 1);
                            let star = self.star(mem);
                            let hit = self.eq(&a, &star);
                            let word = self.word(mem, t - 1);
                            self.ite_bits(hit, &word, &free)
                        }
                    };
                    self.ite_bits(en, &read, &prev)
                }
            }
        };
        for (i, &g) in data.iter().enumerate() {
            self.frame(t)[g as usize] = value[i].0;
        }
    }

    /// Hand the formula to a solver.
    pub fn solver(&self) -> Solver {
        let mut s = Solver::new(self.num_vars);
        for c in &self.clauses {
            s.add_clause(c);
        }
        s
    }

    /// Value of a literal in a model.
    pub fn value(model: &[bool], l: Lit) -> bool {
        model[l.var() as usize] != l.is_neg()
    }

    /// Value of a vector of literals in a model.
    pub fn value_bits(model: &[bool], bits: &[Lit]) -> u64 {
        bits.iter().enumerate().fold(0, |acc, (i, &l)| acc | (Self::value(model, l) as u64) << i)
    }

    /// Value of a named signal at frame `t` in a model, if that signal was
    /// part of the formula.
    pub fn sig_value(&mut self, model: &[bool], name: &str, t: usize) -> Option<u64> {
        let s = self.d.find(name)?;
        let bits = self.nl.node_bits[s.id() as usize].clone();
        let mut v = 0u64;
        for (i, &g) in bits.iter().enumerate() {
            let l = match self.nl.gates[g as usize] {
                Gate::Const(c) => {
                    if c {
                        self.tru
                    } else {
                        self.f()
                    }
                }
                _ => self.known(g, t)?,
            };
            if (l.0 >> 1) >= model.len() as u32 {
                return None;
            }
            v |= (Self::value(model, l) as u64) << i;
        }
        Some(v)
    }
}
