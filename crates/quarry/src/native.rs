//! The design as Rust source: one function that runs a whole clock cycle.
//!
//! [`emit`] turns a design into straight-line code over `u64` values. Every
//! node that a register, memory port or output depends on becomes one `let`;
//! the compiler does the rest. The function reads inputs and registers from
//! the simulator's value array, works out the cycle, writes the new register
//! values and the memory writes, and reports the value every output had
//! during the cycle.
//!
//! It is a third reading of the design, next to the interpreter in
//! [`crate::sim`] and the gates. It is attached to a [`crate::Sim`] with
//! [`crate::Sim::attach`], which keeps the state in one place: a run can
//! switch between fast and fully visible at any cycle.

use crate::ir::*;
use std::fmt::Write;

/// Runs one cycle: `(values, memories, outputs)`.
pub type StepFn = fn(&mut [u64], &mut [Vec<u64>], &mut [u64]);

/// A compiled design.
#[derive(Clone, Copy)]
pub struct Native {
    /// [`fingerprint`] of the design it was generated from.
    pub fingerprint: u64,
    pub step: StepFn,
}

/// A hash of the structure of a design: every node, register and port, but
/// not the initial memory contents. Two designs with the same fingerprint
/// can use the same compiled code.
pub fn fingerprint(d: &Design) -> u64 {
    let mut text = String::new();
    for n in &d.nodes {
        write!(text, "{:?}/{};", n.op, n.w).unwrap();
    }
    for r in &d.regs {
        write!(text, "r{},{},{};", r.q, r.next, r.init).unwrap();
    }
    for m in &d.mems {
        write!(text, "m{},{};", m.depth, m.w).unwrap();
        for p in &m.rports {
            write!(text, "{:?},{},{};", p.en, p.addr, p.node).unwrap();
        }
        for p in &m.wports {
            write!(text, "{},{},{};", p.en, p.addr, p.data).unwrap();
        }
    }
    for p in d.inputs.iter().chain(&d.outputs) {
        write!(text, "{}={};", p.name, p.node).unwrap();
    }
    // FNV-1a.
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

/// Rust source of a function `name` with the signature of [`StepFn`].
pub fn emit(d: &Design, name: &str) -> String {
    // Only what something depends on.
    let mut used = vec![false; d.nodes.len()];
    let mut todo: Vec<NodeId> = Vec::new();
    todo.extend(d.regs.iter().map(|r| r.next));
    todo.extend(d.outputs.iter().map(|p| p.node));
    for m in &d.mems {
        for p in &m.rports {
            if let Some(en) = p.en {
                todo.extend([en, p.addr]);
            }
        }
        for p in &m.wports {
            todo.extend([p.en, p.addr, p.data]);
        }
    }
    while let Some(id) = todo.pop() {
        if std::mem::replace(&mut used[id as usize], true) {
            continue;
        }
        let op = d.nodes[id as usize].op;
        let (ops, n) = op.operands();
        todo.extend(&ops[..n]);
        if let Op::MemRd(m, p) = op {
            let port = &d.mems[m as usize].rports[p as usize];
            if port.en.is_none() {
                todo.push(port.addr);
            }
        }
    }

    let mut s = String::new();
    let w = &mut s;
    writeln!(w, "#[allow(unused_variables, unused_parens, clippy::all)]").unwrap();
    writeln!(w, "pub fn {name}(v: &mut [u64], mems: &mut [Vec<u64>], out: &mut [u64]) {{").unwrap();
    writeln!(w, "    let v: &mut [u64; {}] = v.try_into().unwrap();", d.nodes.len()).unwrap();
    writeln!(w, "    let out: &mut [u64; {}] = out.try_into().unwrap();", d.outputs.len()).unwrap();
    let names: Vec<String> = (0..d.mems.len()).map(|i| format!("m{i}")).collect();
    writeln!(w, "    let [{}] = mems else {{ panic!(\"wrong number of memories\") }};", names.join(", ")).unwrap();
    for (i, m) in d.mems.iter().enumerate() {
        writeln!(w, "    let m{i}: &mut [u64; {}] = m{i}.as_mut_slice().try_into().unwrap();", m.depth).unwrap();
    }
    // Sources first: constants, inputs, registers, latched read data.
    for (id, n) in d.nodes.iter().enumerate() {
        if !used[id] {
            continue;
        }
        match n.op {
            Op::Const(c) => writeln!(w, "    let n{id} = {c:#x}u64;").unwrap(),
            Op::Input(_) | Op::RegQ(_) => writeln!(w, "    let n{id} = v[{id}];").unwrap(),
            Op::MemRd(m, p) if d.mems[m as usize].rports[p as usize].en.is_some() => writeln!(w, "    let n{id} = v[{id}];").unwrap(),
            _ => {}
        }
    }
    for &id in &d.order {
        if !used[id as usize] {
            continue;
        }
        let n = &d.nodes[id as usize];
        let nw = n.w as u32;
        let m = format!("{:#x}", mask(nw));
        let aw = |x: NodeId| d.nodes[x as usize].w as u32;
        let sx = |x: NodeId, w: u32| format!("(((n{x} << {0}) as i64) >> {0})", 64 - w);
        use Op::*;
        let e = match n.op {
            Const(_) | Input(_) | RegQ(_) => continue,
            MemRd(mem, p) => {
                let port = &d.mems[mem as usize].rports[p as usize];
                if port.en.is_some() {
                    continue;
                }
                format!("m{mem}[n{} as usize & {}]", port.addr, d.mems[mem as usize].depth - 1)
            }
            Buf(a) | Zext(a) => format!("n{a}"),
            Not(a) => format!("!n{a} & {m}"),
            And(a, b) => format!("n{a} & n{b}"),
            Or(a, b) => format!("n{a} | n{b}"),
            Xor(a, b) => format!("n{a} ^ n{b}"),
            Add(a, b) => format!("n{a}.wrapping_add(n{b}) & {m}"),
            Sub(a, b) => format!("n{a}.wrapping_sub(n{b}) & {m}"),
            Eq(a, b) => format!("(n{a} == n{b}) as u64"),
            Ltu(a, b) => format!("(n{a} < n{b}) as u64"),
            Lts(a, b) => format!("({} < {}) as u64", sx(a, aw(a)), sx(b, aw(b))),
            Shl(a, b) => format!("if n{b} >= {nw} {{ 0 }} else {{ (n{a} << n{b}) & {m} }}"),
            Shr(a, b) => format!("if n{b} >= {nw} {{ 0 }} else {{ n{a} >> n{b} }}"),
            Sra(a, b) => format!("(({} >> (if n{b} >= {nw} {{ 63 }} else {{ n{b} }})) as u64) & {m}", sx(a, nw)),
            Mux(c, a, b) => format!("if n{c} != 0 {{ n{a} }} else {{ n{b} }}"),
            Slice(a, lo) => format!("(n{a} >> {lo}) & {m}"),
            Cat(hi, lo) => format!("(n{hi} << {}) | n{lo}", aw(lo)),
            Sext(a) => format!("({} as u64) & {m}", sx(a, aw(a))),
            RedOr(a) => format!("(n{a} != 0) as u64"),
            RedAnd(a) => format!("(n{a} == {:#x}) as u64", mask(aw(a))),
            RedXor(a) => format!("(n{a}.count_ones() & 1) as u64"),
        };
        writeln!(w, "    let n{id}: u64 = {e};").unwrap();
    }
    for (i, p) in d.outputs.iter().enumerate() {
        writeln!(w, "    out[{i}] = n{};", p.node).unwrap();
    }
    // Reads latch the old contents, so they come before the writes.
    for (i, m) in d.mems.iter().enumerate() {
        for p in &m.rports {
            if let Some(en) = p.en {
                writeln!(w, "    if n{en} != 0 {{ v[{}] = m{i}[n{} as usize & {}]; }}", p.node, p.addr, m.depth - 1).unwrap();
            }
        }
    }
    for (i, m) in d.mems.iter().enumerate() {
        for p in &m.wports {
            writeln!(w, "    if n{} != 0 {{ m{i}[n{} as usize & {}] = n{}; }}", p.en, p.addr, m.depth - 1, p.data).unwrap();
        }
    }
    for r in &d.regs {
        writeln!(w, "    v[{}] = n{};", r.q, r.next).unwrap();
    }
    writeln!(w, "}}").unwrap();
    s
}
