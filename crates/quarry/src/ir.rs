//! The design IR: typed word-level nodes, registers, memories and ports.
//!
//! A design is a flat list of nodes. Each node has a fixed width (1 to 64
//! bits), a scope (the module path it was created in), an optional name and
//! the source location of the Rust line that created it. Everything else in
//! this crate (simulators, netlist, Verilog) is a reading of this structure.
//!
//! Semantics, shared by every back end:
//!
//! * All values are unsigned bit vectors. Arithmetic wraps.
//! * Binary operators need operands of equal width. Nothing is extended
//!   implicitly; use `zext`, `sext` or `bits`.
//! * A shift by an amount greater than or equal to the width gives zero
//!   (`shl`, `shr`) or all sign bits (`sra`).
//! * Registers have a constant reset value and load their `next` value on
//!   every clock edge.
//! * Memory depth is a power of two. An asynchronous read sees the contents
//!   before this cycle's writes. A synchronous read latches the old contents
//!   at the clock edge when its enable is high and resets to zero.
//! * When two write ports hit one address in the same cycle the later port
//!   wins.

use std::collections::HashMap;

pub const MAX_WIDTH: u32 = 64;

/// All-ones mask of `w` bits.
#[inline]
pub fn mask(w: u32) -> u64 {
    if w >= 64 {
        !0
    } else {
        (1u64 << w) - 1
    }
}

/// Sign-extend the low `w` bits of `v` to 64 bits.
#[inline]
pub fn sext64(v: u64, w: u32) -> i64 {
    let sh = 64 - w;
    ((v << sh) as i64) >> sh
}

pub type NodeId = u32;
pub const NONE: NodeId = u32::MAX;

/// A handle to a node, carrying its width.
///
/// Deliberately not `PartialEq`: `a == b` on two signals would compare the
/// handles, not build a comparator. Use `a.eq(b)` for hardware.
#[derive(Clone, Copy, Debug)]
pub struct Sig {
    pub(crate) id: NodeId,
    pub(crate) w: u8,
}

impl Sig {
    pub fn id(self) -> NodeId {
        self.id
    }
    pub fn width(self) -> u32 {
        self.w as u32
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Op {
    Const(u64),
    /// Index into `Design::inputs`.
    Input(u32),
    /// Current value of register `idx`.
    RegQ(u32),
    /// Data output of read port `port` of memory `mem`.
    MemRd(u32, u32),
    /// A named wire: a copy of its driver. `NONE` until assigned.
    Buf(NodeId),
    Not(NodeId),
    And(NodeId, NodeId),
    Or(NodeId, NodeId),
    Xor(NodeId, NodeId),
    Add(NodeId, NodeId),
    Sub(NodeId, NodeId),
    Eq(NodeId, NodeId),
    Ltu(NodeId, NodeId),
    Lts(NodeId, NodeId),
    Shl(NodeId, NodeId),
    Shr(NodeId, NodeId),
    Sra(NodeId, NodeId),
    /// `sel ? a : b`
    Mux(NodeId, NodeId, NodeId),
    /// Bits `lo + width - 1 .. lo` of the operand.
    Slice(NodeId, u32),
    /// `{hi, lo}`
    Cat(NodeId, NodeId),
    Zext(NodeId),
    Sext(NodeId),
    RedOr(NodeId),
    RedAnd(NodeId),
    RedXor(NodeId),
}

impl Op {
    /// Combinational operands of this node.
    pub fn operands(&self) -> ([NodeId; 3], usize) {
        use Op::*;
        match *self {
            Const(_) | Input(_) | RegQ(_) | MemRd(_, _) => ([NONE; 3], 0),
            Buf(a) | Not(a) | Slice(a, _) | Zext(a) | Sext(a) | RedOr(a) | RedAnd(a) | RedXor(a) => {
                ([a, NONE, NONE], 1)
            }
            And(a, b) | Or(a, b) | Xor(a, b) | Add(a, b) | Sub(a, b) | Eq(a, b) | Ltu(a, b)
            | Lts(a, b) | Shl(a, b) | Shr(a, b) | Sra(a, b) | Cat(a, b) => ([a, b, NONE], 2),
            Mux(s, a, b) => ([s, a, b], 3),
        }
    }

    pub fn mnemonic(&self) -> &'static str {
        use Op::*;
        match self {
            Const(_) => "const",
            Input(_) => "input",
            RegQ(_) => "reg",
            MemRd(_, _) => "memrd",
            Buf(_) => "wire",
            Not(_) => "not",
            And(_, _) => "and",
            Or(_, _) => "or",
            Xor(_, _) => "xor",
            Add(_, _) => "add",
            Sub(_, _) => "sub",
            Eq(_, _) => "eq",
            Ltu(_, _) => "ltu",
            Lts(_, _) => "lts",
            Shl(_, _) => "shl",
            Shr(_, _) => "shr",
            Sra(_, _) => "sra",
            Mux(_, _, _) => "mux",
            Slice(_, _) => "slice",
            Cat(_, _) => "cat",
            Zext(_) => "zext",
            Sext(_) => "sext",
            RedOr(_) => "redor",
            RedAnd(_) => "redand",
            RedXor(_) => "redxor",
        }
    }
}

/// Where in the source a node was created. `file` indexes `Design::files`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct SrcLoc {
    pub file: u32,
    pub line: u32,
    pub col: u32,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub op: Op,
    pub w: u8,
    /// Index into `Design::scopes`.
    pub scope: u32,
    pub loc: SrcLoc,
    pub name: Option<String>,
}

#[derive(Clone, Debug)]
pub struct RegInfo {
    /// The `RegQ` node.
    pub q: NodeId,
    pub w: u8,
    pub init: u64,
    /// Next-state node, resolved at `finish`.
    pub next: NodeId,
}

#[derive(Clone, Debug)]
pub struct RdPort {
    pub addr: NodeId,
    /// `Some(enable)` makes the port synchronous.
    pub en: Option<NodeId>,
    /// The `MemRd` node.
    pub node: NodeId,
}

#[derive(Clone, Debug)]
pub struct WrPort {
    pub en: NodeId,
    pub addr: NodeId,
    pub data: NodeId,
}

#[derive(Clone, Debug)]
pub struct MemInfo {
    pub name: String,
    pub scope: u32,
    pub loc: SrcLoc,
    pub depth: u32,
    pub aw: u8,
    pub w: u8,
    /// Initial contents. Shorter than `depth` means the rest is zero.
    pub init: Vec<u64>,
    pub rports: Vec<RdPort>,
    pub wports: Vec<WrPort>,
}

#[derive(Clone, Debug)]
pub struct Port {
    pub name: String,
    pub node: NodeId,
    pub w: u8,
}

/// A finished, checked design.
#[derive(Clone, Debug)]
pub struct Design {
    pub name: String,
    pub nodes: Vec<Node>,
    pub regs: Vec<RegInfo>,
    pub mems: Vec<MemInfo>,
    pub inputs: Vec<Port>,
    pub outputs: Vec<Port>,
    /// Scope paths. Index 0 is the top level (empty string).
    pub scopes: Vec<String>,
    pub files: Vec<String>,
    /// Every node that must be evaluated each cycle, in dependency order.
    pub order: Vec<NodeId>,
    by_name: HashMap<String, NodeId>,
}

impl Design {
    pub fn sig(&self, id: NodeId) -> Sig {
        Sig { id, w: self.nodes[id as usize].w }
    }

    /// Full hierarchical name of a node, or `_n<id>` if it has none.
    pub fn name_of(&self, id: NodeId) -> String {
        let n = &self.nodes[id as usize];
        match &n.name {
            Some(name) => join_scope(&self.scopes[n.scope as usize], name),
            None => format!("_n{id}"),
        }
    }

    pub fn is_named(&self, id: NodeId) -> bool {
        self.nodes[id as usize].name.is_some()
    }

    /// Look a node up by its full hierarchical name.
    pub fn find(&self, name: &str) -> Option<Sig> {
        self.by_name.get(name).map(|&id| self.sig(id))
    }

    /// `file:line:col` of the source line that created the node.
    pub fn loc_of(&self, id: NodeId) -> String {
        let l = self.nodes[id as usize].loc;
        format!("{}:{}:{}", self.files[l.file as usize], l.line, l.col)
    }

    pub fn input(&self, name: &str) -> Option<usize> {
        self.inputs.iter().position(|p| p.name == name)
    }

    pub fn output(&self, name: &str) -> Option<Sig> {
        self.outputs.iter().find(|p| p.name == name).map(|p| self.sig(p.node))
    }

    pub fn mem(&self, name: &str) -> Option<usize> {
        self.mems.iter().position(|m| join_scope(&self.scopes[m.scope as usize], &m.name) == name)
    }

    pub fn mem_name(&self, idx: usize) -> String {
        let m = &self.mems[idx];
        join_scope(&self.scopes[m.scope as usize], &m.name)
    }

    /// All named nodes, in creation order.
    pub fn named_nodes(&self) -> Vec<NodeId> {
        (0..self.nodes.len() as u32).filter(|&i| self.is_named(i)).collect()
    }

    /// Counts by kind, for reports.
    pub fn stats(&self) -> DesignStats {
        let mut s = DesignStats {
            nodes: self.nodes.len(),
            regs: self.regs.len(),
            reg_bits: self.regs.iter().map(|r| r.w as usize).sum(),
            mems: self.mems.len(),
            mem_bits: self.mems.iter().map(|m| m.depth as usize * m.w as usize).sum(),
            inputs: self.inputs.len(),
            outputs: self.outputs.len(),
            named: 0,
        };
        s.named = self.nodes.iter().filter(|n| n.name.is_some()).count();
        s
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesignStats {
    pub nodes: usize,
    pub regs: usize,
    pub reg_bits: usize,
    pub mems: usize,
    pub mem_bits: usize,
    pub inputs: usize,
    pub outputs: usize,
    pub named: usize,
}

pub fn join_scope(scope: &str, name: &str) -> String {
    if scope.is_empty() {
        name.to_string()
    } else {
        format!("{scope}.{name}")
    }
}

struct RegBuild {
    q: NodeId,
    w: u8,
    init: u64,
    next: Option<NodeId>,
    whens: Vec<(NodeId, NodeId, SrcLoc)>,
}

/// Builds a [`Design`] node by node. The embedded language in `dsl` drives a
/// builder held in a thread local; the Verilog parser drives one directly.
pub struct Builder {
    name: String,
    nodes: Vec<Node>,
    regs: Vec<RegBuild>,
    mems: Vec<MemInfo>,
    inputs: Vec<Port>,
    outputs: Vec<Port>,
    scopes: Vec<String>,
    scope_stack: Vec<u32>,
    files: Vec<String>,
}

impl Builder {
    pub fn new(name: &str) -> Builder {
        Builder {
            name: name.to_string(),
            nodes: Vec::new(),
            regs: Vec::new(),
            mems: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            scopes: vec![String::new()],
            scope_stack: vec![0],
            files: Vec::new(),
        }
    }

    pub fn file_id(&mut self, file: &str) -> u32 {
        let norm = file.replace('\\', "/");
        if let Some(i) = self.files.iter().position(|f| *f == norm) {
            return i as u32;
        }
        self.files.push(norm);
        (self.files.len() - 1) as u32
    }

    pub fn loc(&mut self, file: &str, line: u32, col: u32) -> SrcLoc {
        SrcLoc { file: self.file_id(file), line, col }
    }

    pub fn push_scope(&mut self, name: &str) {
        let cur = &self.scopes[*self.scope_stack.last().unwrap() as usize];
        let path = join_scope(cur, name);
        let id = match self.scopes.iter().position(|s| *s == path) {
            Some(i) => i as u32,
            None => {
                self.scopes.push(path);
                (self.scopes.len() - 1) as u32
            }
        };
        self.scope_stack.push(id);
    }

    pub fn pop_scope(&mut self) {
        assert!(self.scope_stack.len() > 1, "pop_scope at top level");
        self.scope_stack.pop();
    }

    fn cur_scope(&self) -> u32 {
        *self.scope_stack.last().unwrap()
    }

    pub fn width(&self, id: NodeId) -> u32 {
        self.nodes[id as usize].w as u32
    }

    fn describe(&self, loc: SrcLoc) -> String {
        match self.files.get(loc.file as usize) {
            Some(f) => format!("{}:{}:{}", f, loc.line, loc.col),
            None => "<unknown>".to_string(),
        }
    }

    /// Add a node after checking the width rules. `w` is the result width.
    pub fn node(&mut self, op: Op, w: u32, loc: SrcLoc) -> Result<Sig, String> {
        let wd = |id: NodeId| -> Result<u32, String> {
            self.nodes
                .get(id as usize)
                .map(|n| n.w as u32)
                .ok_or_else(|| format!("operand {id} does not exist"))
        };
        let fail = |msg: String| -> Result<Sig, String> {
            Err(format!("{}: {}: {}", self.describe(loc), op.mnemonic(), msg))
        };
        if w == 0 || w > MAX_WIDTH {
            return fail(format!("width {w} is outside 1..=64"));
        }
        use Op::*;
        match op {
            Const(v) => {
                if v & !mask(w) != 0 {
                    return fail(format!("value {v:#x} does not fit in {w} bits"));
                }
            }
            Input(_) | RegQ(_) | MemRd(_, _) => {}
            Buf(a) => {
                if a != NONE && wd(a)? != w {
                    return fail(format!("driver is {} bits, wire is {w}", wd(a)?));
                }
            }
            Not(a) => {
                if wd(a)? != w {
                    return fail("width mismatch".into());
                }
            }
            And(a, b) | Or(a, b) | Xor(a, b) | Add(a, b) | Sub(a, b) => {
                if wd(a)? != wd(b)? || wd(a)? != w {
                    return fail(format!("operands are {} and {} bits", wd(a)?, wd(b)?));
                }
            }
            Eq(a, b) | Ltu(a, b) | Lts(a, b) => {
                if wd(a)? != wd(b)? {
                    return fail(format!("operands are {} and {} bits", wd(a)?, wd(b)?));
                }
                if w != 1 {
                    return fail("a comparison is 1 bit wide".into());
                }
            }
            Shl(a, b) | Shr(a, b) | Sra(a, b) => {
                wd(b)?;
                if wd(a)? != w {
                    return fail("width mismatch".into());
                }
            }
            Mux(s, a, b) => {
                if wd(s)? != 1 {
                    return fail(format!("select is {} bits, must be 1", wd(s)?));
                }
                if wd(a)? != wd(b)? || wd(a)? != w {
                    return fail(format!("arms are {} and {} bits", wd(a)?, wd(b)?));
                }
            }
            Slice(a, lo) => {
                if lo + w > wd(a)? {
                    return fail(format!(
                        "bits {}..{} are outside a {}-bit value",
                        lo + w - 1,
                        lo,
                        wd(a)?
                    ));
                }
            }
            Cat(a, b) => {
                if wd(a)? + wd(b)? != w {
                    return fail(format!("{} + {} bits is not {w}", wd(a)?, wd(b)?));
                }
            }
            Zext(a) | Sext(a) => {
                if wd(a)? > w {
                    return fail(format!("cannot extend {} bits to {w}", wd(a)?));
                }
            }
            RedOr(a) | RedAnd(a) | RedXor(a) => {
                wd(a)?;
                if w != 1 {
                    return fail("a reduction is 1 bit wide".into());
                }
            }
        }
        let id = self.nodes.len() as NodeId;
        self.nodes.push(Node { op, w: w as u8, scope: self.cur_scope(), loc, name: None });
        Ok(Sig { id, w: w as u8 })
    }

    pub fn set_name(&mut self, id: NodeId, name: &str) {
        self.nodes[id as usize].name = Some(name.to_string());
    }

    pub fn name(&self, id: NodeId) -> Option<&str> {
        self.nodes[id as usize].name.as_deref()
    }

    pub fn konst(&mut self, v: u64, w: u32, loc: SrcLoc) -> Result<Sig, String> {
        self.node(Op::Const(v), w, loc)
    }

    pub fn input(&mut self, name: &str, w: u32, loc: SrcLoc) -> Result<Sig, String> {
        if self.inputs.iter().any(|p| p.name == name) {
            return Err(format!("{}: input '{name}' declared twice", self.describe(loc)));
        }
        let idx = self.inputs.len() as u32;
        let saved = std::mem::replace(&mut self.scope_stack, vec![0]);
        let r = self.node(Op::Input(idx), w, loc);
        self.scope_stack = saved;
        let s = r?;
        self.nodes[s.id as usize].name = Some(name.to_string());
        self.inputs.push(Port { name: name.to_string(), node: s.id, w: s.w });
        Ok(s)
    }

    pub fn output(&mut self, name: &str, s: Sig) -> Result<(), String> {
        if self.outputs.iter().any(|p| p.name == name) {
            return Err(format!("output '{name}' declared twice"));
        }
        self.outputs.push(Port { name: name.to_string(), node: s.id, w: s.w });
        Ok(())
    }

    /// Create a register. Returns `(index, q)`.
    pub fn reg(&mut self, name: &str, w: u32, init: u64, loc: SrcLoc) -> Result<(u32, Sig), String> {
        if w == 0 || w > MAX_WIDTH || init & !mask(w) != 0 {
            return Err(format!(
                "{}: register '{name}': reset value {init:#x} does not fit in {w} bits",
                self.describe(loc)
            ));
        }
        let idx = self.regs.len() as u32;
        let q = self.node(Op::RegQ(idx), w, loc)?;
        self.nodes[q.id as usize].name = Some(name.to_string());
        self.regs.push(RegBuild { q: q.id, w: w as u8, init, next: None, whens: Vec::new() });
        Ok((idx, q))
    }

    /// Unconditional next value. At most once per register.
    pub fn reg_next(&mut self, idx: u32, v: Sig) -> Result<(), String> {
        let r = &mut self.regs[idx as usize];
        if r.w != v.w {
            return Err(format!("register next value is {} bits, register is {}", v.w, r.w));
        }
        if r.next.is_some() {
            return Err("register next value assigned twice".into());
        }
        r.next = Some(v.id);
        Ok(())
    }

    /// Conditional update. Later calls take priority over earlier ones.
    pub fn reg_when(&mut self, idx: u32, cond: Sig, v: Sig, loc: SrcLoc) -> Result<(), String> {
        let r = &mut self.regs[idx as usize];
        if cond.w != 1 {
            return Err(format!("register condition is {} bits, must be 1", cond.w));
        }
        if r.w != v.w {
            return Err(format!("register value is {} bits, register is {}", v.w, r.w));
        }
        r.whens.push((cond.id, v.id, loc));
        Ok(())
    }

    pub fn wire(&mut self, name: &str, w: u32, loc: SrcLoc) -> Result<Sig, String> {
        let s = self.node(Op::Buf(NONE), w, loc)?;
        self.nodes[s.id as usize].name = Some(name.to_string());
        Ok(s)
    }

    pub fn assign(&mut self, wire: Sig, v: Sig) -> Result<(), String> {
        let name = self.nodes[wire.id as usize].name.clone().unwrap_or_default();
        match self.nodes[wire.id as usize].op {
            Op::Buf(NONE) => {}
            Op::Buf(_) => return Err(format!("wire '{name}' assigned twice")),
            _ => return Err("assign target is not a wire".into()),
        }
        if wire.w != v.w {
            return Err(format!("wire '{name}' is {} bits, driver is {}", wire.w, v.w));
        }
        self.nodes[wire.id as usize].op = Op::Buf(v.id);
        Ok(())
    }

    pub fn mem(&mut self, name: &str, depth: u32, w: u32, loc: SrcLoc) -> Result<u32, String> {
        if depth < 2 || !depth.is_power_of_two() {
            return Err(format!(
                "{}: memory '{name}': depth {depth} is not a power of two >= 2",
                self.describe(loc)
            ));
        }
        if w == 0 || w > MAX_WIDTH {
            return Err(format!("{}: memory '{name}': width {w}", self.describe(loc)));
        }
        self.mems.push(MemInfo {
            name: name.to_string(),
            scope: self.cur_scope(),
            loc,
            depth,
            aw: depth.trailing_zeros() as u8,
            w: w as u8,
            init: Vec::new(),
            rports: Vec::new(),
            wports: Vec::new(),
        });
        Ok((self.mems.len() - 1) as u32)
    }

    pub fn mem_init(&mut self, mem: u32, data: &[u64]) -> Result<(), String> {
        let m = &mut self.mems[mem as usize];
        if data.len() > m.depth as usize {
            return Err(format!("memory '{}': {} init words, depth {}", m.name, data.len(), m.depth));
        }
        if let Some(bad) = data.iter().find(|&&v| v & !mask(m.w as u32) != 0) {
            return Err(format!("memory '{}': init word {bad:#x} is wider than {} bits", m.name, m.w));
        }
        m.init = data.to_vec();
        Ok(())
    }

    /// Add a read port. `en` of `Some` makes it synchronous.
    pub fn mem_read(&mut self, mem: u32, addr: Sig, en: Option<Sig>, loc: SrcLoc) -> Result<Sig, String> {
        let (aw, w, port) = {
            let m = &self.mems[mem as usize];
            (m.aw, m.w, m.rports.len() as u32)
        };
        if addr.w != aw {
            return Err(format!(
                "{}: memory '{}': address is {} bits, needs {aw}",
                self.describe(loc),
                self.mems[mem as usize].name,
                addr.w
            ));
        }
        if let Some(e) = en {
            if e.w != 1 {
                return Err("memory read enable must be 1 bit".into());
            }
        }
        let s = self.node(Op::MemRd(mem, port), w as u32, loc)?;
        self.mems[mem as usize].rports.push(RdPort { addr: addr.id, en: en.map(|e| e.id), node: s.id });
        Ok(s)
    }

    pub fn mem_write(&mut self, mem: u32, en: Sig, addr: Sig, data: Sig) -> Result<(), String> {
        let m = &mut self.mems[mem as usize];
        if en.w != 1 || addr.w != m.aw || data.w != m.w {
            return Err(format!(
                "memory '{}': write port widths en={} addr={} data={}, need 1/{}/{}",
                m.name, en.w, addr.w, data.w, m.aw, m.w
            ));
        }
        m.wports.push(WrPort { en: en.id, addr: addr.id, data: data.id });
        Ok(())
    }

    /// Resolve registers, check wires, order the nodes and return the design.
    pub fn finish(mut self) -> Result<Design, String> {
        // Registers: fold conditional updates into one next-state node.
        let mut regs = Vec::with_capacity(self.regs.len());
        let pending = std::mem::take(&mut self.regs);
        for r in pending {
            let saved = std::mem::replace(&mut self.scope_stack, vec![self.nodes[r.q as usize].scope]);
            let mut next = r.next.unwrap_or(r.q);
            for (c, v, loc) in &r.whens {
                next = self.node(Op::Mux(*c, *v, next), r.w as u32, *loc)?.id;
            }
            self.scope_stack = saved;
            regs.push(RegInfo { q: r.q, w: r.w, init: r.init, next });
        }

        for (i, n) in self.nodes.iter().enumerate() {
            if n.op == Op::Buf(NONE) {
                return Err(format!(
                    "{}: wire '{}' (node {i}) is never assigned",
                    self.describe(n.loc),
                    n.name.clone().unwrap_or_default()
                ));
            }
        }

        // Unique full names.
        let mut by_name: HashMap<String, NodeId> = HashMap::new();
        for i in 0..self.nodes.len() {
            let Some(name) = self.nodes[i].name.clone() else { continue };
            let scope = self.scopes[self.nodes[i].scope as usize].clone();
            let mut full = join_scope(&scope, &name);
            if by_name.contains_key(&full) {
                let mut k = 2;
                loop {
                    let cand = format!("{name}_{k}");
                    full = join_scope(&scope, &cand);
                    if !by_name.contains_key(&full) {
                        self.nodes[i].name = Some(cand);
                        break;
                    }
                    k += 1;
                }
            }
            by_name.insert(full, i as NodeId);
        }

        let order = self.topo_order()?;

        Ok(Design {
            name: self.name,
            nodes: self.nodes,
            regs,
            mems: self.mems,
            inputs: self.inputs,
            outputs: self.outputs,
            scopes: self.scopes,
            files: self.files,
            order,
            by_name,
        })
    }

    /// Dependency order over combinational nodes. Fails on a combinational loop.
    fn topo_order(&self) -> Result<Vec<NodeId>, String> {
        let n = self.nodes.len();
        // 0 = unseen, 1 = on stack, 2 = done
        let mut state = vec![0u8; n];
        let mut order = Vec::with_capacity(n);
        let deps = |id: NodeId| -> ([NodeId; 3], usize) {
            match self.nodes[id as usize].op {
                Op::MemRd(m, p) => {
                    let port = &self.mems[m as usize].rports[p as usize];
                    if port.en.is_none() {
                        ([port.addr, NONE, NONE], 1)
                    } else {
                        ([NONE; 3], 0)
                    }
                }
                op => op.operands(),
            }
        };
        let mut stack: Vec<(NodeId, usize)> = Vec::new();
        for root in 0..n as NodeId {
            if state[root as usize] != 0 {
                continue;
            }
            stack.push((root, 0));
            state[root as usize] = 1;
            while let Some(&mut (id, ref mut k)) = stack.last_mut() {
                let (ops, cnt) = deps(id);
                if *k < cnt {
                    let child = ops[*k];
                    *k += 1;
                    match state[child as usize] {
                        0 => {
                            state[child as usize] = 1;
                            stack.push((child, 0));
                        }
                        1 => {
                            let mut names: Vec<String> = stack
                                .iter()
                                .skip_while(|(s, _)| *s != child)
                                .map(|(s, _)| {
                                    let nd = &self.nodes[*s as usize];
                                    format!(
                                        "{} at {}",
                                        nd.name.clone().unwrap_or_else(|| format!("_n{s}")),
                                        self.describe(nd.loc)
                                    )
                                })
                                .collect();
                            names.truncate(12);
                            return Err(format!("combinational loop through: {}", names.join(" -> ")));
                        }
                        _ => {}
                    }
                } else {
                    state[id as usize] = 2;
                    let is_source = matches!(
                        self.nodes[id as usize].op,
                        Op::Const(_) | Op::Input(_) | Op::RegQ(_)
                    ) || cnt == 0 && matches!(self.nodes[id as usize].op, Op::MemRd(_, _));
                    if !is_source {
                        order.push(id);
                    }
                    stack.pop();
                }
            }
        }
        Ok(order)
    }
}
