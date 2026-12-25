//! Checks that the three outputs of one design agree.
//!
//! These are simulation checks: random and corner stimulus is applied to two
//! forms of a design and every comparable signal is compared in every cycle.
//! A pass is evidence, not proof. It is reported as "tested(n)".

use crate::gate::{GateSim, Netlist};
use crate::ir::*;
use crate::sim::Sim;
use crate::verilog::VerilogOut;
use kit::Rng;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Mismatch {
    pub cycle: u64,
    pub signal: String,
    pub expected: u64,
    pub got: u64,
    pub seed: u64,
}

impl std::fmt::Display for Mismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(
            f,
            "seed {} cycle {}: {} expected {:#x} got {:#x}",
            self.seed, self.cycle, self.signal, self.expected, self.got
        )
    }
}

/// Constrained-random stimulus for one run.
///
/// Uniform noise on every input every cycle is weak: a counter whose clear
/// input is high half the time never counts far, so its upper bits are never
/// exercised. Each input therefore gets a behaviour for the whole run, drawn
/// at random: uniform, held for long stretches, or biased to stay low or
/// high. Different lanes and seeds draw different behaviours.
pub struct Stim {
    r: Rng,
    modes: Vec<Mode>,
    last: Vec<u64>,
    widths: Vec<u32>,
}

#[derive(Clone, Copy)]
enum Mode {
    Uniform,
    /// Change with probability 1/n per cycle.
    Sticky(u64),
    /// All zeros except with probability 1/n.
    MostlyLow(u64),
    /// All ones except with probability 1/n.
    MostlyHigh(u64),
}

impl Stim {
    pub fn new(widths: &[u32], seed: u64) -> Stim {
        let mut r = Rng::new(seed);
        let modes = widths
            .iter()
            .map(|_| match r.below(8) {
                0 | 1 | 2 => Mode::Uniform,
                3 => Mode::Sticky(r.range(4, 64)),
                4 | 5 => Mode::MostlyLow(r.range(8, 400)),
                6 => Mode::MostlyHigh(r.range(8, 400)),
                _ => Mode::Sticky(r.range(100, 1000)),
            })
            .collect();
        let last = widths.iter().map(|&w| r.corner_bits(w)).collect();
        Stim { r, modes, last, widths: widths.to_vec() }
    }

    fn fresh(&mut self, w: u32) -> u64 {
        if self.r.chance(1, 3) {
            self.r.corner_bits(w)
        } else {
            self.r.bits(w)
        }
    }

    /// The value of input `i` for the next cycle.
    pub fn next(&mut self, i: usize) -> u64 {
        let w = self.widths[i];
        let v = match self.modes[i] {
            Mode::Uniform => self.fresh(w),
            Mode::Sticky(n) => {
                if self.r.chance(1, n) {
                    self.fresh(w)
                } else {
                    self.last[i]
                }
            }
            Mode::MostlyLow(n) => {
                if self.r.chance(1, n) {
                    self.fresh(w)
                } else {
                    0
                }
            }
            Mode::MostlyHigh(n) => {
                if self.r.chance(1, n) {
                    self.fresh(w)
                } else {
                    mask(w)
                }
            }
        };
        self.last[i] = v;
        v
    }
}

fn input_widths(d: &Design) -> Vec<u32> {
    d.inputs.iter().map(|p| p.w as u32).collect()
}

/// Run the word-level design and its gate netlist side by side and compare
/// **every node** of the design, in every lane, in every cycle.
/// Returns the number of value comparisons made.
pub fn check_gates(
    d: &Arc<Design>,
    nl: &Arc<Netlist>,
    cycles: u64,
    lanes: usize,
    seed: u64,
) -> Result<u64, Mismatch> {
    let widths = input_widths(d);
    let mut stims: Vec<Stim> =
        (0..lanes).map(|l| Stim::new(&widths, seed.wrapping_mul(64).wrapping_add(l as u64))).collect();
    let mut words: Vec<Sim> = (0..lanes).map(|_| Sim::new(d.clone())).collect();
    let mut gates = GateSim::new(nl.clone(), lanes);
    let mut compared = 0u64;
    for cycle in 0..cycles {
        for pi in 0..d.inputs.len() {
            for (lane, w) in words.iter_mut().enumerate() {
                let v = stims[lane].next(pi);
                w.set_input(pi, v);
                gates.set_input(pi, lane, v);
            }
        }
        for (lane, w) in words.iter_mut().enumerate() {
            let vals = w.values();
            for id in 0..d.nodes.len() as NodeId {
                let got = gates.node(id, lane);
                let expected = vals[id as usize];
                compared += 1;
                if got != expected {
                    return Err(Mismatch {
                        cycle,
                        signal: format!("{} ({}, lane {lane})", d.name_of(id), d.loc_of(id)),
                        expected,
                        got,
                        seed,
                    });
                }
            }
        }
        for w in words.iter_mut() {
            w.tick();
        }
        gates.tick();
    }
    // Memory contents must agree at the end as well.
    for (mi, m) in d.mems.iter().enumerate() {
        for (lane, w) in words.iter().enumerate() {
            for a in 0..m.depth as usize {
                compared += 1;
                let expected = w.mem_peek(mi, a);
                let got = gates.mem_peek(mi, lane, a);
                if got != expected {
                    return Err(Mismatch {
                        cycle: cycles,
                        signal: format!("{}[{a}] (lane {lane})", d.mem_name(mi)),
                        expected,
                        got,
                        seed,
                    });
                }
            }
        }
    }
    Ok(compared)
}

/// Run two designs with the same ports side by side. Compares every output,
/// plus every pair in `pairs` (node in `a`, node in `b`), in every cycle.
pub fn check_designs(
    a: &Arc<Design>,
    b: &Arc<Design>,
    pairs: &[(NodeId, NodeId)],
    cycles: u64,
    seed: u64,
) -> Result<u64, Mismatch> {
    let fail = |what: String| Mismatch { cycle: 0, signal: what, expected: 0, got: 0, seed };
    if a.inputs.len() != b.inputs.len() {
        return Err(fail("the designs have different numbers of inputs".into()));
    }
    let mut in_map = Vec::new();
    for p in &a.inputs {
        match b.inputs.iter().position(|q| q.name == p.name && q.w == p.w) {
            Some(i) => in_map.push(i),
            None => return Err(fail(format!("input '{}' is missing or has another width", p.name))),
        }
    }
    let mut out_map = Vec::new();
    if a.outputs.len() != b.outputs.len() {
        return Err(fail("the designs have different numbers of outputs".into()));
    }
    for p in &a.outputs {
        match b.outputs.iter().find(|q| q.name == p.name && q.w == p.w) {
            Some(q) => out_map.push((p.node, q.node, p.name.clone())),
            None => return Err(fail(format!("output '{}' is missing or has another width", p.name))),
        }
    }
    let mut stim = Stim::new(&input_widths(a), seed);
    let mut sa = Sim::new(a.clone());
    let mut sb = Sim::new(b.clone());
    let mut compared = 0u64;
    for cycle in 0..cycles {
        for pi in 0..a.inputs.len() {
            let v = stim.next(pi);
            sa.set_input(pi, v);
            sb.set_input(in_map[pi], v);
        }
        for (na, nb, name) in &out_map {
            let (x, y) = (sa.peek(*na), sb.peek(*nb));
            compared += 1;
            if x != y {
                return Err(Mismatch { cycle, signal: format!("output {name}"), expected: x, got: y, seed });
            }
        }
        for &(na, nb) in pairs {
            let (x, y) = (sa.peek(na), sb.peek(nb));
            compared += 1;
            if x != y {
                return Err(Mismatch {
                    cycle,
                    signal: format!("{} ({})", a.name_of(na), a.loc_of(na)),
                    expected: x,
                    got: y,
                    seed,
                });
            }
        }
        sa.tick();
        sb.tick();
    }
    for (mi, m) in a.mems.iter().enumerate() {
        let Some(mj) = (0..b.mems.len()).find(|&j| b.mems[j].depth == m.depth && b.mems[j].w == m.w && same_mem_name(a, mi, b, j)) else {
            return Err(fail(format!("memory '{}' has no counterpart", a.mem_name(mi))));
        };
        for addr in 0..m.depth as usize {
            compared += 1;
            let (x, y) = (sa.mem_peek(mi, addr), sb.mem_peek(mj, addr));
            if x != y {
                return Err(Mismatch {
                    cycle: cycles,
                    signal: format!("{}[{addr}]", a.mem_name(mi)),
                    expected: x,
                    got: y,
                    seed,
                });
            }
        }
    }
    Ok(compared)
}

fn same_mem_name(a: &Design, i: usize, b: &Design, j: usize) -> bool {
    let norm = |s: String| s.replace('.', "__");
    let an = norm(a.mem_name(i));
    let bn = b.mem_name(j);
    bn == an || bn == format!("{an}_mem")
}

/// For a design and its emitted Verilog read back as `parsed`: the node pairs
/// that carry the same Verilog identifier. Every signal the Verilog file
/// declares gets compared, not only the ports.
pub fn verilog_pairs(d: &Design, v: &VerilogOut, parsed: &Design) -> Vec<(NodeId, NodeId)> {
    let mut pairs = Vec::new();
    for (id, name) in v.names.iter().enumerate() {
        if name.is_empty() {
            continue;
        }
        if let Some(s) = parsed.find(name) {
            if s.width() == d.nodes[id].w as u32 {
                pairs.push((id as NodeId, s.id()));
            }
        }
    }
    pairs
}

/// Structural comparison of a design with its Verilog round trip: the same
/// ports, the same number and total width of registers, the same memories
/// with the same contents and port counts. Returns a list of differences.
pub fn structure_diff(d: &Design, parsed: &Design) -> Vec<String> {
    let mut diff = Vec::new();
    let ports = |x: &Design| -> (Vec<(String, u8)>, Vec<(String, u8)>) {
        let mut i: Vec<_> = x.inputs.iter().map(|p| (p.name.clone(), p.w)).collect();
        let mut o: Vec<_> = x.outputs.iter().map(|p| (p.name.clone(), p.w)).collect();
        i.sort();
        o.sort();
        (i, o)
    };
    if ports(d) != ports(parsed) {
        diff.push("ports differ".to_string());
    }
    let regs = |x: &Design| -> Vec<(u8, u64)> {
        let mut v: Vec<_> = x.regs.iter().map(|r| (r.w, r.init)).collect();
        v.sort();
        v
    };
    if regs(d) != regs(parsed) {
        diff.push(format!(
            "registers differ: {} ({} bits) against {} ({} bits)",
            d.regs.len(),
            d.stats().reg_bits,
            parsed.regs.len(),
            parsed.stats().reg_bits
        ));
    }
    if d.mems.len() != parsed.mems.len() {
        diff.push(format!("{} memories against {}", d.mems.len(), parsed.mems.len()));
    } else {
        for (i, m) in d.mems.iter().enumerate() {
            let Some(j) = (0..parsed.mems.len()).find(|&j| same_mem_name(d, i, parsed, j)) else {
                diff.push(format!("memory '{}' is missing", d.mem_name(i)));
                continue;
            };
            let n = &parsed.mems[j];
            let full = |x: &MemInfo| {
                let mut v = x.init.clone();
                v.resize(x.depth as usize, 0);
                v
            };
            if m.depth != n.depth || m.w != n.w {
                diff.push(format!("memory '{}' has another shape", d.mem_name(i)));
            } else if full(m) != full(n) {
                diff.push(format!("memory '{}' has other initial contents", d.mem_name(i)));
            }
            let sync = |x: &MemInfo| x.rports.iter().filter(|p| p.en.is_some()).count();
            if m.rports.len() != n.rports.len() || sync(m) != sync(n) || m.wports.len() != n.wports.len() {
                diff.push(format!("memory '{}' has other ports", d.mem_name(i)));
            }
        }
    }
    diff
}
