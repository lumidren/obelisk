//! Fast cycle-accurate simulation of a design.
//!
//! The design is compiled once into a flat list of instructions over a value
//! array, one slot per node. A cycle is: set inputs, evaluate the list, read
//! anything, then `tick` to take the clock edge.
//!
//! Timing model. `peek` at cycle `n` returns the value a signal has during
//! cycle `n`, after the inputs for that cycle were applied. `tick` moves to
//! cycle `n + 1`: every register loads its next value, synchronous read ports
//! latch, memory writes land.

use crate::ir::*;
use crate::native::{fingerprint, Native};
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
#[repr(u8)]
enum K {
    Copy,
    Not,
    And,
    Or,
    Xor,
    Add,
    Sub,
    Eq,
    Ltu,
    Lts,
    Shl,
    Shr,
    Sra,
    Mux,
    Slice,
    Cat,
    Sext,
    RedOr,
    RedAnd,
    RedXor,
    MemRd,
}

#[derive(Clone, Copy, Debug)]
struct Ins {
    k: K,
    /// Result width.
    w: u8,
    /// Width of operand `a` (for sign handling and reductions).
    aw: u8,
    dst: u32,
    a: u32,
    b: u32,
    c: u32,
}

struct SyncPort {
    mem: u32,
    en: u32,
    addr: u32,
    node: u32,
}

struct WritePort {
    mem: u32,
    en: u32,
    addr: u32,
    data: u32,
}

/// The state that survives a clock edge: registers, synchronous read
/// outputs and memory contents. Enough to resume a run exactly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub cycle: u64,
    pub regs: Vec<u64>,
    pub sync_rd: Vec<u64>,
    pub mems: Vec<Vec<u64>>,
    pub inputs: Vec<u64>,
}

pub struct Sim {
    d: Arc<Design>,
    vals: Vec<u64>,
    mems: Vec<Vec<u64>>,
    prog: Vec<Ins>,
    regs: Vec<(u32, u32)>,
    sync_ports: Vec<SyncPort>,
    write_ports: Vec<WritePort>,
    tmp: Vec<u64>,
    dirty: bool,
    cycle: u64,
    native: Option<Native>,
    /// Output values of the last cycle run by the compiled code.
    outs: Vec<u64>,
}

impl Sim {
    pub fn new(d: Arc<Design>) -> Sim {
        let mut prog = Vec::with_capacity(d.order.len());
        for &id in &d.order {
            let n = &d.nodes[id as usize];
            let wof = |x: NodeId| d.nodes[x as usize].w;
            let ins = |k: K, a: u32, b: u32, c: u32| Ins {
                k,
                w: n.w,
                aw: if a != NONE && (a as usize) < d.nodes.len() { wof(a) } else { 0 },
                dst: id,
                a,
                b,
                c,
            };
            use Op::*;
            let i = match n.op {
                Const(_) | Input(_) | RegQ(_) => unreachable!("sources are not in the order"),
                MemRd(m, p) => {
                    let port = &d.mems[m as usize].rports[p as usize];
                    let mut i = ins(K::MemRd, port.addr, m, 0);
                    i.aw = 0;
                    i
                }
                Buf(a) | Zext(a) => ins(K::Copy, a, 0, 0),
                Not(a) => ins(K::Not, a, 0, 0),
                And(a, b) => ins(K::And, a, b, 0),
                Or(a, b) => ins(K::Or, a, b, 0),
                Xor(a, b) => ins(K::Xor, a, b, 0),
                Add(a, b) => ins(K::Add, a, b, 0),
                Sub(a, b) => ins(K::Sub, a, b, 0),
                Eq(a, b) => ins(K::Eq, a, b, 0),
                Ltu(a, b) => ins(K::Ltu, a, b, 0),
                Lts(a, b) => ins(K::Lts, a, b, 0),
                Shl(a, b) => ins(K::Shl, a, b, 0),
                Shr(a, b) => ins(K::Shr, a, b, 0),
                Sra(a, b) => ins(K::Sra, a, b, 0),
                Mux(s, a, b) => ins(K::Mux, s, a, b),
                Slice(a, lo) => ins(K::Slice, a, lo, 0),
                Cat(hi, lo) => ins(K::Cat, hi, lo, wof(lo) as u32),
                Sext(a) => ins(K::Sext, a, 0, 0),
                RedOr(a) => ins(K::RedOr, a, 0, 0),
                RedAnd(a) => ins(K::RedAnd, a, 0, 0),
                RedXor(a) => ins(K::RedXor, a, 0, 0),
            };
            prog.push(i);
        }
        let regs = d.regs.iter().map(|r| (r.q, r.next)).collect::<Vec<_>>();
        let mut sync_ports = Vec::new();
        let mut write_ports = Vec::new();
        for (mi, m) in d.mems.iter().enumerate() {
            for p in &m.rports {
                if let Some(en) = p.en {
                    sync_ports.push(SyncPort { mem: mi as u32, en, addr: p.addr, node: p.node });
                }
            }
            for p in &m.wports {
                write_ports.push(WritePort { mem: mi as u32, en: p.en, addr: p.addr, data: p.data });
            }
        }
        let tmp = vec![0; regs.len() + sync_ports.len()];
        let mut s = Sim {
            vals: vec![0; d.nodes.len()],
            mems: Vec::new(),
            prog,
            regs,
            sync_ports,
            write_ports,
            tmp,
            dirty: true,
            cycle: 0,
            native: None,
            outs: vec![0; d.outputs.len()],
            d,
        };
        s.reset();
        s
    }

    pub fn design(&self) -> &Arc<Design> {
        &self.d
    }

    /// Return to the power-on state: registers at their reset values,
    /// memories at their initial contents, inputs at zero, cycle zero.
    pub fn reset(&mut self) {
        for v in self.vals.iter_mut() {
            *v = 0;
        }
        for (i, n) in self.d.nodes.iter().enumerate() {
            if let Op::Const(c) = n.op {
                self.vals[i] = c;
            }
        }
        for r in &self.d.regs {
            self.vals[r.q as usize] = r.init;
        }
        self.mems = self
            .d
            .mems
            .iter()
            .map(|m| {
                let mut v = m.init.clone();
                v.resize(m.depth as usize, 0);
                v
            })
            .collect();
        self.cycle = 0;
        self.dirty = true;
    }

    pub fn cycle(&self) -> u64 {
        self.cycle
    }

    /// Drive input number `idx` (see `Design::input`).
    pub fn set_input(&mut self, idx: usize, v: u64) {
        let p = &self.d.inputs[idx];
        let v = v & mask(p.w as u32);
        if self.vals[p.node as usize] != v {
            self.vals[p.node as usize] = v;
            self.dirty = true;
        }
    }

    /// What input number `idx` is driven to.
    pub fn input(&self, idx: usize) -> u64 {
        self.vals[self.d.inputs[idx].node as usize]
    }

    /// Drive an input by name. Panics if there is no such input.
    pub fn set(&mut self, name: &str, v: u64) {
        let idx = self.d.input(name).unwrap_or_else(|| panic!("no input named '{name}'"));
        self.set_input(idx, v);
    }

    /// Evaluate the combinational logic for the current cycle if needed.
    pub fn eval(&mut self) {
        if !self.dirty {
            return;
        }
        let vals = &mut self.vals;
        let mems = &self.mems;
        for ins in &self.prog {
            let a = vals[ins.a as usize];
            let w = ins.w as u32;
            let r = match ins.k {
                K::Copy => a,
                K::Not => !a & mask(w),
                K::And => a & vals[ins.b as usize],
                K::Or => a | vals[ins.b as usize],
                K::Xor => a ^ vals[ins.b as usize],
                K::Add => a.wrapping_add(vals[ins.b as usize]) & mask(w),
                K::Sub => a.wrapping_sub(vals[ins.b as usize]) & mask(w),
                K::Eq => (a == vals[ins.b as usize]) as u64,
                K::Ltu => (a < vals[ins.b as usize]) as u64,
                K::Lts => {
                    let aw = ins.aw as u32;
                    (sext64(a, aw) < sext64(vals[ins.b as usize], aw)) as u64
                }
                K::Shl => {
                    let b = vals[ins.b as usize];
                    if b >= w as u64 {
                        0
                    } else {
                        (a << b) & mask(w)
                    }
                }
                K::Shr => {
                    let b = vals[ins.b as usize];
                    if b >= w as u64 {
                        0
                    } else {
                        a >> b
                    }
                }
                K::Sra => {
                    let b = vals[ins.b as usize];
                    let sa = sext64(a, w);
                    let sh = if b >= w as u64 { 63 } else { b as u32 };
                    ((sa >> sh) as u64) & mask(w)
                }
                K::Mux => {
                    if a != 0 {
                        vals[ins.b as usize]
                    } else {
                        vals[ins.c as usize]
                    }
                }
                K::Slice => (a >> ins.b) & mask(w),
                K::Cat => (a << ins.c) | vals[ins.b as usize],
                K::Sext => (sext64(a, ins.aw as u32) as u64) & mask(w),
                K::RedOr => (a != 0) as u64,
                K::RedAnd => (a == mask(ins.aw as u32)) as u64,
                K::RedXor => (a.count_ones() & 1) as u64,
                K::MemRd => mems[ins.b as usize][a as usize],
            };
            vals[ins.dst as usize] = r;
        }
        self.dirty = false;
    }

    /// Value of a node during the current cycle.
    pub fn peek(&mut self, id: NodeId) -> u64 {
        // Registers, inputs and constants are there without evaluating.
        if !matches!(self.d.nodes[id as usize].op, Op::RegQ(_) | Op::Input(_) | Op::Const(_)) {
            self.eval();
        }
        self.vals[id as usize]
    }

    pub fn get(&mut self, s: Sig) -> u64 {
        self.peek(s.id())
    }

    /// Value of a node by full name. Panics if there is no such node.
    pub fn peek_name(&mut self, name: &str) -> u64 {
        let s = self.d.find(name).unwrap_or_else(|| panic!("no signal named '{name}'"));
        self.peek(s.id())
    }

    /// Value of an output port by name.
    pub fn out(&mut self, name: &str) -> u64 {
        let s = self.d.output(name).unwrap_or_else(|| panic!("no output named '{name}'"));
        self.peek(s.id())
    }

    /// All node values for the current cycle (indexed by node id).
    pub fn values(&mut self) -> &[u64] {
        self.eval();
        &self.vals
    }

    /// Take one clock edge.
    pub fn tick(&mut self) {
        self.eval();
        let nr = self.regs.len();
        for (i, &(_, next)) in self.regs.iter().enumerate() {
            self.tmp[i] = self.vals[next as usize];
        }
        for (i, p) in self.sync_ports.iter().enumerate() {
            self.tmp[nr + i] = if self.vals[p.en as usize] != 0 {
                self.mems[p.mem as usize][self.vals[p.addr as usize] as usize]
            } else {
                self.vals[p.node as usize]
            };
        }
        for p in &self.write_ports {
            if self.vals[p.en as usize] != 0 {
                let a = self.vals[p.addr as usize] as usize;
                self.mems[p.mem as usize][a] = self.vals[p.data as usize];
            }
        }
        for (i, &(q, _)) in self.regs.iter().enumerate() {
            self.vals[q as usize] = self.tmp[i];
        }
        for (i, p) in self.sync_ports.iter().enumerate() {
            self.vals[p.node as usize] = self.tmp[nr + i];
        }
        self.cycle += 1;
        self.dirty = true;
    }

    /// Use compiled code for [`Sim::fast_tick`]. Panics if it was generated
    /// from a different design.
    pub fn attach(&mut self, n: Native) {
        assert_eq!(n.fingerprint, fingerprint(&self.d), "the compiled code belongs to another design");
        self.native = Some(n);
    }

    pub fn has_native(&self) -> bool {
        self.native.is_some()
    }

    /// Take one clock edge with the compiled code. Returns the value every
    /// output had during the cycle that just ended, in the order of
    /// `Design::outputs`. The state is the same as after [`Sim::tick`].
    pub fn fast_tick(&mut self) -> &[u64] {
        let n = self.native.expect("no compiled code attached");
        (n.step)(&mut self.vals, &mut self.mems, &mut self.outs);
        self.cycle += 1;
        self.dirty = true;
        &self.outs
    }

    /// What the last [`Sim::fast_tick`] returned.
    pub fn last_outputs(&self) -> &[u64] {
        &self.outs
    }

    /// Take `n` clock edges with the inputs held.
    pub fn run(&mut self, n: u64) {
        for _ in 0..n {
            self.tick();
        }
    }

    pub fn mem_peek(&self, mem: usize, addr: usize) -> u64 {
        self.mems[mem][addr]
    }

    pub fn mem_poke(&mut self, mem: usize, addr: usize, v: u64) {
        let w = self.d.mems[mem].w as u32;
        self.mems[mem][addr] = v & mask(w);
        self.dirty = true;
    }

    pub fn mem_slice(&self, mem: usize) -> &[u64] {
        &self.mems[mem]
    }

    /// Copy `data` into a memory starting at word `offset`.
    pub fn mem_load(&mut self, mem: usize, offset: usize, data: &[u64]) {
        let w = self.d.mems[mem].w as u32;
        for (i, v) in data.iter().enumerate() {
            self.mems[mem][offset + i] = v & mask(w);
        }
        self.dirty = true;
    }

    /// Current value of register `idx`.
    pub fn reg_peek(&self, idx: usize) -> u64 {
        self.vals[self.d.regs[idx].q as usize]
    }

    /// Overwrite register `idx`. For fault injection and checkpoint restore.
    pub fn reg_poke(&mut self, idx: usize, v: u64) {
        let r = &self.d.regs[idx];
        self.vals[r.q as usize] = v & mask(r.w as u32);
        self.dirty = true;
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            cycle: self.cycle,
            regs: self.regs.iter().map(|&(q, _)| self.vals[q as usize]).collect(),
            sync_rd: self.sync_ports.iter().map(|p| self.vals[p.node as usize]).collect(),
            mems: self.mems.clone(),
            inputs: self.d.inputs.iter().map(|p| self.vals[p.node as usize]).collect(),
        }
    }

    pub fn restore(&mut self, s: &Snapshot) {
        assert_eq!(s.regs.len(), self.regs.len(), "snapshot is from another design");
        assert_eq!(s.mems.len(), self.mems.len(), "snapshot is from another design");
        for (i, &(q, _)) in self.regs.iter().enumerate() {
            self.vals[q as usize] = s.regs[i];
        }
        for (i, p) in self.sync_ports.iter().enumerate() {
            self.vals[p.node as usize] = s.sync_rd[i];
        }
        for (i, p) in self.d.inputs.iter().enumerate() {
            self.vals[p.node as usize] = s.inputs[i];
        }
        self.mems = s.mems.clone();
        self.cycle = s.cycle;
        self.dirty = true;
    }
}
