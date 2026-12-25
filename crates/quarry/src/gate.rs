//! The gate-level netlist and its simulator.
//!
//! [`Netlist::lower`] turns a word-level design into two-input AND, OR, XOR
//! gates, inverters, 2:1 multiplexers, flip-flops and memory ports. Adders
//! become ripple-carry chains, shifters become barrel shifters, comparisons
//! become borrow chains. Identical gates are shared and constants are folded.
//!
//! Every gate remembers the word-level node it was made for (`origin`), and
//! through that node its name and source line. `node_bits` maps the other
//! way: for any node, the gates that carry each of its bits.
//!
//! "Gate count" in this project always means gates of this netlist. It is a
//! technology-independent measure, not a count of FPGA LUTs.

use crate::ir::*;
use crate::sim::Snapshot;
use std::collections::HashMap;
use std::sync::Arc;

/// A gate index.
pub type Lit = u32;
pub const FALSE: Lit = 0;
pub const TRUE: Lit = 1;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Gate {
    Const(bool),
    Input { port: u32, bit: u8 },
    And(Lit, Lit),
    Or(Lit, Lit),
    Xor(Lit, Lit),
    Not(Lit),
    /// `sel ? a : b`
    Mux(Lit, Lit, Lit),
    /// Output of flip-flop `idx` (see `Netlist::dffs`).
    Dff(u32),
    /// One data bit of a memory read port.
    MemRd { mem: u32, port: u32, bit: u8 },
}

impl Gate {
    pub fn fanin(&self) -> ([Lit; 3], usize) {
        match *self {
            Gate::And(a, b) | Gate::Or(a, b) | Gate::Xor(a, b) => ([a, b, 0], 2),
            Gate::Not(a) => ([a, 0, 0], 1),
            Gate::Mux(s, a, b) => ([s, a, b], 3),
            _ => ([0; 3], 0),
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Gate::Const(_) => "const",
            Gate::Input { .. } => "input",
            Gate::And(..) => "and",
            Gate::Or(..) => "or",
            Gate::Xor(..) => "xor",
            Gate::Not(_) => "not",
            Gate::Mux(..) => "mux",
            Gate::Dff(_) => "dff",
            Gate::MemRd { .. } => "memrd",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Dff {
    pub q: Lit,
    pub d: Lit,
    pub init: bool,
    /// Register index in the design, and which bit of it.
    pub reg: u32,
    pub bit: u8,
}

#[derive(Clone, Debug)]
pub struct GRdPort {
    pub addr: Vec<Lit>,
    pub en: Option<Lit>,
    pub data: Vec<Lit>,
}

#[derive(Clone, Debug)]
pub struct GWrPort {
    pub en: Lit,
    pub addr: Vec<Lit>,
    pub data: Vec<Lit>,
}

#[derive(Clone, Debug)]
pub struct GMem {
    pub name: String,
    pub depth: u32,
    pub w: u8,
    pub init: Vec<u64>,
    pub rports: Vec<GRdPort>,
    pub wports: Vec<GWrPort>,
}

#[derive(Clone, Debug)]
pub struct Netlist {
    pub name: String,
    pub gates: Vec<Gate>,
    /// The design node each gate was created for.
    pub origin: Vec<NodeId>,
    pub dffs: Vec<Dff>,
    pub mems: Vec<GMem>,
    pub inputs: Vec<(String, Vec<Lit>)>,
    pub outputs: Vec<(String, Vec<Lit>)>,
    /// For every design node, the gate carrying each bit, least significant first.
    pub node_bits: Vec<Vec<Lit>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetStats {
    pub and: usize,
    pub or: usize,
    pub xor: usize,
    pub not: usize,
    pub mux: usize,
    /// and + or + xor + not + mux, counting only gates an output depends on.
    pub logic: usize,
    /// Flip-flops an output depends on.
    pub dff: usize,
    /// Bits of the memories an output depends on.
    pub mem_bits: usize,
    /// Longest chain of logic gates between two state elements or ports.
    pub depth: usize,
}

struct Lower<'a> {
    d: &'a Design,
    gates: Vec<Gate>,
    origin: Vec<NodeId>,
    hash: HashMap<Gate, Lit>,
    cur: NodeId,
}

impl<'a> Lower<'a> {
    fn raw(&mut self, g: Gate) -> Lit {
        self.gates.push(g);
        self.origin.push(self.cur);
        (self.gates.len() - 1) as Lit
    }

    fn shared(&mut self, g: Gate) -> Lit {
        if let Some(&l) = self.hash.get(&g) {
            return l;
        }
        let l = self.raw(g);
        self.hash.insert(g, l);
        l
    }

    fn not(&mut self, a: Lit) -> Lit {
        match self.gates[a as usize] {
            Gate::Const(c) => {
                if c {
                    FALSE
                } else {
                    TRUE
                }
            }
            Gate::Not(x) => x,
            _ => self.shared(Gate::Not(a)),
        }
    }

    fn and(&mut self, a: Lit, b: Lit) -> Lit {
        let (a, b) = (a.min(b), a.max(b));
        if a == FALSE {
            return FALSE;
        }
        if a == TRUE || a == b {
            return b;
        }
        if self.gates[b as usize] == Gate::Not(a) || self.gates[a as usize] == Gate::Not(b) {
            return FALSE;
        }
        self.shared(Gate::And(a, b))
    }

    fn or(&mut self, a: Lit, b: Lit) -> Lit {
        let (a, b) = (a.min(b), a.max(b));
        if a == FALSE || a == b {
            return b;
        }
        if a == TRUE {
            return TRUE;
        }
        if self.gates[b as usize] == Gate::Not(a) || self.gates[a as usize] == Gate::Not(b) {
            return TRUE;
        }
        self.shared(Gate::Or(a, b))
    }

    fn xor(&mut self, a: Lit, b: Lit) -> Lit {
        let (a, b) = (a.min(b), a.max(b));
        if a == b {
            return FALSE;
        }
        if a == FALSE {
            return b;
        }
        if a == TRUE {
            return self.not(b);
        }
        self.shared(Gate::Xor(a, b))
    }

    fn mux(&mut self, s: Lit, a: Lit, b: Lit) -> Lit {
        if s == TRUE || a == b {
            return a;
        }
        if s == FALSE {
            return b;
        }
        if a == TRUE && b == FALSE {
            return s;
        }
        if a == FALSE && b == TRUE {
            return self.not(s);
        }
        if b == FALSE {
            return self.and(s, a);
        }
        if a == TRUE {
            return self.or(s, b);
        }
        if a == FALSE {
            let ns = self.not(s);
            return self.and(ns, b);
        }
        if b == TRUE {
            let ns = self.not(s);
            return self.or(ns, a);
        }
        self.shared(Gate::Mux(s, a, b))
    }

    /// Balanced reduction, to keep depth logarithmic.
    fn reduce(&mut self, bits: &[Lit], f: fn(&mut Self, Lit, Lit) -> Lit, empty: Lit) -> Lit {
        match bits.len() {
            0 => empty,
            1 => bits[0],
            n => {
                let (l, r) = bits.split_at(n / 2);
                let a = self.reduce(l, f, empty);
                let b = self.reduce(r, f, empty);
                f(self, a, b)
            }
        }
    }

    /// `a + b + cin`, returning the sum bits and the carry out.
    fn adder(&mut self, a: &[Lit], b: &[Lit], cin: Lit) -> (Vec<Lit>, Lit) {
        let mut c = cin;
        let mut sum = Vec::with_capacity(a.len());
        for i in 0..a.len() {
            let x = self.xor(a[i], b[i]);
            sum.push(self.xor(x, c));
            let g = self.and(a[i], b[i]);
            let p = self.and(x, c);
            c = self.or(g, p);
        }
        (sum, c)
    }

    /// Unsigned `a < b`: no carry out of `a + !b + 1`.
    fn ltu(&mut self, a: &[Lit], b: &[Lit]) -> Lit {
        let nb: Vec<Lit> = b.iter().map(|&x| self.not(x)).collect();
        let mut c = TRUE;
        for i in 0..a.len() {
            // Only the carry chain is needed.
            let x = self.xor(a[i], nb[i]);
            let g = self.and(a[i], nb[i]);
            let p = self.and(x, c);
            c = self.or(g, p);
        }
        self.not(c)
    }

    fn shift(&mut self, a: &[Lit], amt: &[Lit], left: bool, arith: bool) -> Vec<Lit> {
        let w = a.len();
        let fill = if arith { a[w - 1] } else { FALSE };
        // Number of amount bits that select a shift smaller than the width.
        let mut stages = 0;
        while (1usize << stages) < w {
            stages += 1;
        }
        let mut cur: Vec<Lit> = a.to_vec();
        for (i, &sel) in amt.iter().enumerate().take(stages) {
            let k = 1usize << i;
            let mut next = Vec::with_capacity(w);
            for j in 0..w {
                let shifted = if left {
                    if j >= k {
                        cur[j - k]
                    } else {
                        FALSE
                    }
                } else if j + k < w {
                    cur[j + k]
                } else {
                    fill
                };
                next.push(self.mux(sel, shifted, cur[j]));
            }
            cur = next;
        }
        // Any higher amount bit means the shift is at least the width.
        let high: Vec<Lit> = amt.iter().skip(stages).copied().collect();
        let over = self.reduce(&high, Self::or, FALSE);
        cur.iter().map(|&b| self.mux(over, fill, b)).collect()
    }

    fn node(&mut self, id: NodeId, bits: &[Vec<Lit>]) -> Vec<Lit> {
        let d: &'a Design = self.d;
        let n = &d.nodes[id as usize];
        let w = n.w as usize;
        let b = |x: NodeId| -> &Vec<Lit> { &bits[x as usize] };
        use Op::*;
        match n.op {
            Const(_) | Input(_) | RegQ(_) | MemRd(_, _) => unreachable!("sources are pre-seeded"),
            Buf(a) => b(a).clone(),
            Zext(a) => {
                let mut v = b(a).clone();
                v.resize(w, FALSE);
                v
            }
            Sext(a) => {
                let mut v = b(a).clone();
                let msb = *v.last().unwrap();
                v.resize(w, msb);
                v
            }
            Not(a) => b(a).clone().iter().map(|&x| self.not(x)).collect(),
            And(x, y) => (0..w).map(|i| self.and(b(x)[i], b(y)[i])).collect(),
            Or(x, y) => (0..w).map(|i| self.or(b(x)[i], b(y)[i])).collect(),
            Xor(x, y) => (0..w).map(|i| self.xor(b(x)[i], b(y)[i])).collect(),
            Add(x, y) => self.adder(b(x), b(y), FALSE).0,
            Sub(x, y) => {
                let ny: Vec<Lit> = b(y).iter().map(|&v| self.not(v)).collect();
                self.adder(b(x), &ny, TRUE).0
            }
            Eq(x, y) => {
                let diff: Vec<Lit> = (0..b(x).len()).map(|i| self.xor(b(x)[i], b(y)[i])).collect();
                let any = self.reduce(&diff, Self::or, FALSE);
                vec![self.not(any)]
            }
            Ltu(x, y) => vec![self.ltu(b(x), b(y))],
            Lts(x, y) => {
                let lt = self.ltu(b(x), b(y));
                let am = *b(x).last().unwrap();
                let bm = *b(y).last().unwrap();
                let differ = self.xor(am, bm);
                // Signs differ: the negative one is smaller.
                vec![self.mux(differ, am, lt)]
            }
            Shl(x, y) => self.shift(b(x), b(y), true, false),
            Shr(x, y) => self.shift(b(x), b(y), false, false),
            Sra(x, y) => self.shift(b(x), b(y), false, true),
            Mux(s, x, y) => {
                let sel = b(s)[0];
                (0..w).map(|i| self.mux(sel, b(x)[i], b(y)[i])).collect()
            }
            Slice(a, lo) => b(a)[lo as usize..lo as usize + w].to_vec(),
            Cat(hi, lo) => {
                let mut v = b(lo).clone();
                v.extend_from_slice(b(hi));
                v
            }
            RedOr(a) => vec![self.reduce(b(a), Self::or, FALSE)],
            RedAnd(a) => vec![self.reduce(b(a), Self::and, TRUE)],
            RedXor(a) => vec![self.reduce(b(a), Self::xor, FALSE)],
        }
    }
}

impl Netlist {
    /// Lower a design to gates.
    pub fn lower(d: &Design) -> Netlist {
        let mut lw = Lower {
            d,
            gates: vec![Gate::Const(false), Gate::Const(true)],
            origin: vec![NONE, NONE],
            hash: HashMap::new(),
            cur: NONE,
        };
        let mut bits: Vec<Vec<Lit>> = vec![Vec::new(); d.nodes.len()];

        // Sources first: constants, inputs, flip-flops, synchronous read data.
        for (i, n) in d.nodes.iter().enumerate() {
            if let Op::Const(v) = n.op {
                bits[i] = (0..n.w).map(|b| if (v >> b) & 1 == 1 { TRUE } else { FALSE }).collect();
            }
        }
        let mut inputs = Vec::new();
        for (pi, p) in d.inputs.iter().enumerate() {
            lw.cur = p.node;
            let v: Vec<Lit> =
                (0..p.w).map(|b| lw.raw(Gate::Input { port: pi as u32, bit: b })).collect();
            bits[p.node as usize] = v.clone();
            inputs.push((p.name.clone(), v));
        }
        let mut dffs = Vec::new();
        for (ri, r) in d.regs.iter().enumerate() {
            lw.cur = r.q;
            let mut v = Vec::with_capacity(r.w as usize);
            for b in 0..r.w {
                let idx = dffs.len() as u32;
                let q = lw.raw(Gate::Dff(idx));
                dffs.push(Dff { q, d: FALSE, init: (r.init >> b) & 1 == 1, reg: ri as u32, bit: b });
                v.push(q);
            }
            bits[r.q as usize] = v;
        }
        let rd_gates = |lw: &mut Lower, mi: usize, pi: usize, node: NodeId, w: u8| -> Vec<Lit> {
            lw.cur = node;
            (0..w).map(|b| lw.raw(Gate::MemRd { mem: mi as u32, port: pi as u32, bit: b })).collect()
        };
        for (mi, m) in d.mems.iter().enumerate() {
            for (pi, p) in m.rports.iter().enumerate() {
                if p.en.is_some() {
                    bits[p.node as usize] = rd_gates(&mut lw, mi, pi, p.node, m.w);
                }
            }
        }

        for &id in &d.order {
            lw.cur = id;
            let v = match d.nodes[id as usize].op {
                Op::MemRd(m, p) => {
                    rd_gates(&mut lw, m as usize, p as usize, id, d.mems[m as usize].w)
                }
                _ => lw.node(id, &bits),
            };
            debug_assert_eq!(v.len(), d.nodes[id as usize].w as usize);
            bits[id as usize] = v;
        }

        for f in dffs.iter_mut() {
            let next = d.regs[f.reg as usize].next;
            f.d = bits[next as usize][f.bit as usize];
        }
        let mems = d
            .mems
            .iter()
            .enumerate()
            .map(|(mi, m)| GMem {
                name: d.mem_name(mi),
                depth: m.depth,
                w: m.w,
                init: m.init.clone(),
                rports: m
                    .rports
                    .iter()
                    .map(|p| GRdPort {
                        addr: bits[p.addr as usize].clone(),
                        en: p.en.map(|e| bits[e as usize][0]),
                        data: bits[p.node as usize].clone(),
                    })
                    .collect(),
                wports: m
                    .wports
                    .iter()
                    .map(|p| GWrPort {
                        en: bits[p.en as usize][0],
                        addr: bits[p.addr as usize].clone(),
                        data: bits[p.data as usize].clone(),
                    })
                    .collect(),
            })
            .collect();
        let outputs =
            d.outputs.iter().map(|p| (p.name.clone(), bits[p.node as usize].clone())).collect();

        Netlist {
            name: d.name.clone(),
            gates: lw.gates,
            origin: lw.origin,
            dffs,
            mems,
            inputs,
            outputs,
            node_bits: bits,
        }
    }

    /// Gates that an output depends on, through any number of clock cycles.
    ///
    /// A flip-flop is live only if something live reads it; then its data
    /// input is live too. A memory is live only if a live gate reads it; then
    /// its address, enable and write ports are live. A register that nothing
    /// observes, and the logic that only feeds it, are dead and not counted.
    pub fn live(&self) -> Vec<bool> {
        let mut live = vec![false; self.gates.len()];
        let mut mem_live = vec![false; self.mems.len()];
        let mut stack: Vec<Lit> = Vec::new();
        for (_, bits) in &self.outputs {
            stack.extend(bits);
        }
        while let Some(g) = stack.pop() {
            if live[g as usize] {
                continue;
            }
            live[g as usize] = true;
            match self.gates[g as usize] {
                Gate::Dff(idx) => stack.push(self.dffs[idx as usize].d),
                Gate::MemRd { mem, port, .. } => {
                    let m = &self.mems[mem as usize];
                    let p = &m.rports[port as usize];
                    stack.extend(&p.addr);
                    stack.extend(p.en);
                    if !mem_live[mem as usize] {
                        mem_live[mem as usize] = true;
                        for w in &m.wports {
                            stack.push(w.en);
                            stack.extend(&w.addr);
                            stack.extend(&w.data);
                        }
                    }
                }
                other => {
                    let (f, n) = other.fanin();
                    stack.extend(&f[..n]);
                }
            }
        }
        live
    }

    /// Which memories are read by live logic.
    fn live_mems(&self, live: &[bool]) -> Vec<bool> {
        self.mems.iter().map(|m| m.rports.iter().any(|p| p.data.iter().any(|&g| live[g as usize]))).collect()
    }

    pub fn stats(&self) -> NetStats {
        let live = self.live();
        let mut s = NetStats {
            and: 0,
            or: 0,
            xor: 0,
            not: 0,
            mux: 0,
            logic: 0,
            dff: self.dffs.iter().filter(|f| live[f.q as usize]).count(),
            mem_bits: self
                .mems
                .iter()
                .zip(self.live_mems(&live))
                .filter(|(_, l)| *l)
                .map(|(m, _)| m.depth as usize * m.w as usize)
                .sum(),
            depth: 0,
        };
        let mut level = vec![0usize; self.gates.len()];
        for (i, g) in self.gates.iter().enumerate() {
            let (f, n) = g.fanin();
            if n > 0 {
                level[i] = 1 + f[..n].iter().map(|&x| level[x as usize]).max().unwrap();
            }
            if !live[i] {
                continue;
            }
            match g {
                Gate::And(..) => s.and += 1,
                Gate::Or(..) => s.or += 1,
                Gate::Xor(..) => s.xor += 1,
                Gate::Not(_) => s.not += 1,
                Gate::Mux(..) => s.mux += 1,
                _ => {}
            }
            s.depth = s.depth.max(level[i]);
        }
        s.logic = s.and + s.or + s.xor + s.not + s.mux;
        s
    }

    /// The gates in the fan-in cone of `root`, stopping at flip-flops, inputs
    /// and memory read data. Ordered so that fan-in comes first.
    pub fn cone(&self, root: Lit) -> Vec<Lit> {
        let mut seen = HashMap::new();
        let mut out = Vec::new();
        let mut stack = vec![(root, false)];
        while let Some((g, done)) = stack.pop() {
            if done {
                out.push(g);
                continue;
            }
            if seen.insert(g, ()).is_some() {
                continue;
            }
            stack.push((g, true));
            let (f, n) = self.gates[g as usize].fanin();
            for &x in &f[..n] {
                if !seen.contains_key(&x) {
                    stack.push((x, false));
                }
            }
        }
        out
    }
}

/// Gate-level simulation, up to 64 independent runs ("lanes") at once.
/// Bit `l` of every gate value belongs to lane `l`.
pub struct GateSim {
    nl: Arc<Netlist>,
    lanes: usize,
    v: Vec<u64>,
    /// Memory contents, `[mem][lane * depth + addr]`.
    mems: Vec<Vec<u64>>,
    /// First data gate of each asynchronous read port, with (mem, port).
    async_first: HashMap<Lit, (u32, u32)>,
    tmp: Vec<u64>,
    dirty: bool,
    cycle: u64,
}

impl GateSim {
    pub fn new(nl: Arc<Netlist>, lanes: usize) -> GateSim {
        assert!((1..=64).contains(&lanes), "1 to 64 lanes");
        let mut async_first = HashMap::new();
        for (mi, m) in nl.mems.iter().enumerate() {
            for (pi, p) in m.rports.iter().enumerate() {
                if p.en.is_none() {
                    async_first.insert(p.data[0], (mi as u32, pi as u32));
                }
            }
        }
        let mut s = GateSim {
            v: vec![0; nl.gates.len()],
            mems: Vec::new(),
            async_first,
            tmp: Vec::new(),
            dirty: true,
            cycle: 0,
            lanes,
            nl,
        };
        s.reset();
        s
    }

    pub fn netlist(&self) -> &Arc<Netlist> {
        &self.nl
    }

    pub fn lanes(&self) -> usize {
        self.lanes
    }

    pub fn cycle(&self) -> u64 {
        self.cycle
    }

    fn lane_mask(&self) -> u64 {
        if self.lanes == 64 {
            !0
        } else {
            (1u64 << self.lanes) - 1
        }
    }

    pub fn reset(&mut self) {
        let all = self.lane_mask();
        for x in self.v.iter_mut() {
            *x = 0;
        }
        self.v[TRUE as usize] = all;
        for f in &self.nl.dffs {
            self.v[f.q as usize] = if f.init { all } else { 0 };
        }
        self.mems = self
            .nl
            .mems
            .iter()
            .map(|m| {
                let mut one = m.init.clone();
                one.resize(m.depth as usize, 0);
                let mut v = Vec::with_capacity(one.len() * self.lanes);
                for _ in 0..self.lanes {
                    v.extend_from_slice(&one);
                }
                v
            })
            .collect();
        self.cycle = 0;
        self.dirty = true;
    }

    /// Drive input `port` in one lane.
    pub fn set_input(&mut self, port: usize, lane: usize, value: u64) {
        let nl = self.nl.clone();
        for (b, &g) in nl.inputs[port].1.iter().enumerate() {
            let bit = (value >> b) & 1;
            let cur = &mut self.v[g as usize];
            *cur = (*cur & !(1u64 << lane)) | (bit << lane);
        }
        self.dirty = true;
    }

    /// Drive input `port` with the same value in every lane.
    pub fn set_input_all(&mut self, port: usize, value: u64) {
        let all = self.lane_mask();
        let nl = self.nl.clone();
        for (b, &g) in nl.inputs[port].1.iter().enumerate() {
            self.v[g as usize] = if (value >> b) & 1 == 1 { all } else { 0 };
        }
        self.dirty = true;
    }

    fn word(v: &[u64], bits: &[Lit], lane: usize) -> u64 {
        let mut x = 0u64;
        for (i, &g) in bits.iter().enumerate() {
            x |= ((v[g as usize] >> lane) & 1) << i;
        }
        x
    }

    pub fn eval(&mut self) {
        if !self.dirty {
            return;
        }
        let nl = self.nl.clone();
        for (i, g) in nl.gates.iter().enumerate() {
            let r = match *g {
                Gate::And(a, b) => self.v[a as usize] & self.v[b as usize],
                Gate::Or(a, b) => self.v[a as usize] | self.v[b as usize],
                Gate::Xor(a, b) => self.v[a as usize] ^ self.v[b as usize],
                Gate::Not(a) => !self.v[a as usize],
                Gate::Mux(s, a, b) => {
                    let s = self.v[s as usize];
                    (s & self.v[a as usize]) | (!s & self.v[b as usize])
                }
                Gate::MemRd { .. } => {
                    if let Some(&(mi, pi)) = self.async_first.get(&(i as Lit)) {
                        let m = &nl.mems[mi as usize];
                        let p = &m.rports[pi as usize];
                        let mut cols = vec![0u64; p.data.len()];
                        for lane in 0..self.lanes {
                            let a = Self::word(&self.v, &p.addr, lane) as usize;
                            let w = self.mems[mi as usize][lane * m.depth as usize + a];
                            for (b, c) in cols.iter_mut().enumerate() {
                                *c |= ((w >> b) & 1) << lane;
                            }
                        }
                        for (b, &dg) in p.data.iter().enumerate() {
                            self.v[dg as usize] = cols[b];
                        }
                    }
                    continue;
                }
                Gate::Const(_) | Gate::Input { .. } | Gate::Dff(_) => continue,
            };
            self.v[i] = r;
        }
        self.dirty = false;
    }

    /// Raw lane vector of a gate.
    pub fn gate(&mut self, g: Lit) -> u64 {
        self.eval();
        self.v[g as usize] & self.lane_mask()
    }

    /// One gate's value in one lane.
    pub fn bit(&mut self, g: Lit, lane: usize) -> bool {
        self.eval();
        (self.v[g as usize] >> lane) & 1 == 1
    }

    /// The word carried by a list of gates in one lane.
    pub fn bits(&mut self, bits: &[Lit], lane: usize) -> u64 {
        self.eval();
        Self::word(&self.v, bits, lane)
    }

    /// Value of a design node in one lane.
    pub fn node(&mut self, id: NodeId, lane: usize) -> u64 {
        self.eval();
        Self::word(&self.v, &self.nl.node_bits[id as usize], lane)
    }

    pub fn out(&mut self, port: usize, lane: usize) -> u64 {
        self.eval();
        Self::word(&self.v, &self.nl.outputs[port].1, lane)
    }

    pub fn tick(&mut self) {
        self.eval();
        let nl = self.nl.clone();
        self.tmp.clear();
        for f in &nl.dffs {
            self.tmp.push(self.v[f.d as usize]);
        }
        // Synchronous reads see the contents before this edge's writes.
        let mut latched: Vec<(Lit, u64)> = Vec::new();
        for (mi, m) in nl.mems.iter().enumerate() {
            for p in &m.rports {
                let Some(en) = p.en else { continue };
                let env = self.v[en as usize];
                let mut cols: Vec<u64> = p.data.iter().map(|&g| self.v[g as usize]).collect();
                for lane in 0..self.lanes {
                    if (env >> lane) & 1 == 0 {
                        continue;
                    }
                    let a = Self::word(&self.v, &p.addr, lane) as usize;
                    let w = self.mems[mi][lane * m.depth as usize + a];
                    for (b, c) in cols.iter_mut().enumerate() {
                        *c = (*c & !(1u64 << lane)) | (((w >> b) & 1) << lane);
                    }
                }
                for (b, &g) in p.data.iter().enumerate() {
                    latched.push((g, cols[b]));
                }
            }
        }
        for (mi, m) in nl.mems.iter().enumerate() {
            for p in &m.wports {
                let env = self.v[p.en as usize];
                if env & self.lane_mask() == 0 {
                    continue;
                }
                for lane in 0..self.lanes {
                    if (env >> lane) & 1 == 0 {
                        continue;
                    }
                    let a = Self::word(&self.v, &p.addr, lane) as usize;
                    let w = Self::word(&self.v, &p.data, lane);
                    self.mems[mi][lane * m.depth as usize + a] = w;
                }
            }
        }
        for (i, f) in nl.dffs.iter().enumerate() {
            self.v[f.q as usize] = self.tmp[i];
        }
        for (g, val) in latched {
            self.v[g as usize] = val;
        }
        self.cycle += 1;
        self.dirty = true;
    }

    pub fn mem_peek(&self, mem: usize, lane: usize, addr: usize) -> u64 {
        self.mems[mem][lane * self.nl.mems[mem].depth as usize + addr]
    }

    /// Load the state of a word-level simulation into every lane, so a
    /// gate-level run can continue from any checkpoint of the fast simulator.
    pub fn load(&mut self, d: &Design, s: &Snapshot) {
        let all = self.lane_mask();
        let nl = self.nl.clone();
        for f in &nl.dffs {
            let bit = (s.regs[f.reg as usize] >> f.bit) & 1;
            self.v[f.q as usize] = if bit == 1 { all } else { 0 };
        }
        let mut k = 0;
        for m in &d.mems {
            for p in &m.rports {
                if p.en.is_some() {
                    for (b, &g) in nl.node_bits[p.node as usize].iter().enumerate() {
                        self.v[g as usize] = if (s.sync_rd[k] >> b) & 1 == 1 { all } else { 0 };
                    }
                    k += 1;
                }
            }
        }
        for (mi, words) in s.mems.iter().enumerate() {
            let mut v = Vec::with_capacity(words.len() * self.lanes);
            for _ in 0..self.lanes {
                v.extend_from_slice(words);
            }
            self.mems[mi] = v;
        }
        for (pi, &val) in s.inputs.iter().enumerate() {
            self.set_input_all(pi, val);
        }
        self.cycle = s.cycle;
        self.dirty = true;
    }
}
