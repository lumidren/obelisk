//! Verilog output.
//!
//! One flat module per design. Scope paths are folded into signal names
//! (`cpu.ex.sum` becomes `cpu__ex__sum`). The text sticks to a conservative
//! subset of Verilog-2001 in which no expression relies on implicit width or
//! sign extension: every operator has explicitly sized operands of equal
//! width, one operator per `assign`. That makes the meaning of the file
//! independent of the finer points of Verilog expression sizing, and it keeps
//! the read-back parser (`vparse`) small enough to trust.
//!
//! Each declaration carries the source location of the Rust line that created
//! the signal, as a trailing comment.

use crate::ir::*;
use std::collections::HashSet;
use std::fmt::Write;

pub struct VerilogOut {
    /// The module text.
    pub text: String,
    /// Memory initialisation files: (file name, contents) for `$readmemh`.
    pub files: Vec<(String, String)>,
    /// Verilog identifier of every design node that has one (empty if none).
    pub names: Vec<String>,
}

const KEYWORDS: &[&str] = &[
    "always", "and", "assign", "begin", "buf", "case", "casex", "casez", "default", "defparam",
    "disable", "edge", "else", "end", "endcase", "endfunction", "endgenerate", "endmodule",
    "endtask", "event", "for", "force", "forever", "fork", "function", "generate", "genvar", "if",
    "initial", "inout", "input", "integer", "join", "localparam", "module", "nand", "negedge",
    "nor", "not", "or", "output", "parameter", "posedge", "real", "reg", "release", "repeat",
    "signed", "supply0", "supply1", "task", "time", "tri", "unsigned", "wait", "wand", "while",
    "wire", "wor", "xnor", "xor",
];

fn mangle(full: &str) -> String {
    let mut s = String::with_capacity(full.len() + 2);
    for c in full.chars() {
        match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '_' => s.push(c),
            '.' => s.push_str("__"),
            _ => s.push('_'),
        }
    }
    if s.is_empty() || s.as_bytes()[0].is_ascii_digit() {
        s.insert(0, '_');
    }
    if KEYWORDS.contains(&s.as_str()) {
        s.push('_');
    }
    s
}

fn range(w: u32) -> String {
    if w == 1 {
        String::new()
    } else {
        format!("[{}:0] ", w - 1)
    }
}

fn literal(v: u64, w: u32) -> String {
    format!("{w}'h{v:x}")
}

struct Emit<'a> {
    d: &'a Design,
    names: Vec<String>,
}

impl<'a> Emit<'a> {
    /// An operand: a literal for constants, otherwise the signal name.
    fn opnd(&self, id: NodeId) -> String {
        let n = &self.d.nodes[id as usize];
        match n.op {
            Op::Const(v) if self.names[id as usize].is_empty() => literal(v, n.w as u32),
            _ => self.names[id as usize].clone(),
        }
    }

    fn konst(&self, id: NodeId) -> Option<u64> {
        match self.d.nodes[id as usize].op {
            Op::Const(v) if self.names[id as usize].is_empty() => Some(v),
            _ => None,
        }
    }

    fn width(&self, id: NodeId) -> u32 {
        self.d.nodes[id as usize].w as u32
    }

    fn expr(&self, id: NodeId) -> String {
        let n = &self.d.nodes[id as usize];
        let w = n.w as u32;
        let o = |x: NodeId| self.opnd(x);
        use Op::*;
        match n.op {
            Const(v) => literal(v, w),
            Input(_) | RegQ(_) => unreachable!(),
            MemRd(m, p) => {
                let port = &self.d.mems[m as usize].rports[p as usize];
                format!("{}[{}]", self.mem_name(m as usize), o(port.addr))
            }
            Buf(a) => o(a),
            Not(a) => format!("~{}", o(a)),
            And(a, b) => format!("{} & {}", o(a), o(b)),
            Or(a, b) => format!("{} | {}", o(a), o(b)),
            Xor(a, b) => format!("{} ^ {}", o(a), o(b)),
            Add(a, b) => format!("{} + {}", o(a), o(b)),
            Sub(a, b) => format!("{} - {}", o(a), o(b)),
            Eq(a, b) => format!("{} == {}", o(a), o(b)),
            Ltu(a, b) => format!("{} < {}", o(a), o(b)),
            Lts(a, b) => format!("$signed({}) < $signed({})", o(a), o(b)),
            Shl(a, b) => format!("{} << {}", o(a), o(b)),
            Shr(a, b) => format!("{} >> {}", o(a), o(b)),
            Sra(a, b) => format!("$signed({}) >>> {}", o(a), o(b)),
            Mux(s, a, b) => format!("{} ? {} : {}", o(s), o(a), o(b)),
            Slice(a, lo) => {
                let aw = self.width(a);
                if let Some(v) = self.konst(a) {
                    literal((v >> lo) & mask(w), w)
                } else if aw == 1 {
                    o(a)
                } else if w == 1 {
                    format!("{}[{}]", o(a), lo)
                } else {
                    format!("{}[{}:{}]", o(a), lo + w - 1, lo)
                }
            }
            Cat(a, b) => format!("{{{}, {}}}", o(a), o(b)),
            Zext(a) => {
                let aw = self.width(a);
                if aw == w {
                    o(a)
                } else {
                    format!("{{{}, {}}}", literal(0, w - aw), o(a))
                }
            }
            Sext(a) => {
                let aw = self.width(a);
                if let Some(v) = self.konst(a) {
                    literal(sext64(v, aw) as u64 & mask(w), w)
                } else if aw == w {
                    o(a)
                } else if aw == 1 {
                    format!("{{{}{{{}}}}}", w, o(a))
                } else {
                    format!("{{{{{}{{{}[{}]}}}}, {}}}", w - aw, o(a), aw - 1, o(a))
                }
            }
            RedOr(a) => format!("|{}", o(a)),
            RedAnd(a) => format!("&{}", o(a)),
            RedXor(a) => format!("^{}", o(a)),
        }
    }

    fn mem_name(&self, idx: usize) -> String {
        format!("{}_mem", mangle(&self.d.mem_name(idx)))
    }
}

/// Emit a design as one Verilog module with ports `clk`, `rst`, then the
/// design's inputs and outputs.
pub fn emit(d: &Design) -> VerilogOut {
    let mut used: HashSet<String> = HashSet::new();
    used.insert("clk".into());
    used.insert("rst".into());
    for p in &d.outputs {
        used.insert(mangle(&p.name));
    }
    for i in 0..d.mems.len() {
        used.insert(format!("{}_mem", mangle(&d.mem_name(i))));
    }
    let mut names = vec![String::new(); d.nodes.len()];
    // Inputs keep their port names.
    for p in &d.inputs {
        let n = mangle(&p.name);
        assert!(used.insert(n.clone()), "port name '{}' is used twice", p.name);
        names[p.node as usize] = n;
    }
    for (i, n) in d.nodes.iter().enumerate() {
        if !names[i].is_empty() {
            continue;
        }
        if matches!(n.op, Op::Const(_)) && n.name.is_none() {
            continue; // emitted inline as a literal
        }
        let mut cand = mangle(&d.name_of(i as NodeId));
        if used.contains(&cand) {
            cand = format!("{cand}_n{i}");
        }
        used.insert(cand.clone());
        names[i] = cand;
    }
    let e = Emit { d, names };

    let mut t = String::new();
    let mut files = Vec::new();
    writeln!(t, "// Generated by quarry from design \"{}\". Do not edit.", d.name).unwrap();
    writeln!(t, "// One operator per assign, explicit widths everywhere.").unwrap();
    writeln!(t, "module {} (", mangle(&d.name)).unwrap();
    write!(t, "  input wire clk,\n  input wire rst").unwrap();
    for p in &d.inputs {
        write!(t, ",\n  input wire {}{}", range(p.w as u32), e.names[p.node as usize]).unwrap();
    }
    for p in &d.outputs {
        write!(t, ",\n  output wire {}{}", range(p.w as u32), mangle(&p.name)).unwrap();
    }
    writeln!(t, "\n);").unwrap();

    // Declarations.
    for (i, n) in d.nodes.iter().enumerate() {
        if e.names[i].is_empty() || matches!(n.op, Op::Input(_)) {
            continue;
        }
        let sync_rd = match n.op {
            Op::MemRd(m, p) => d.mems[m as usize].rports[p as usize].en.is_some(),
            _ => false,
        };
        let kind = if matches!(n.op, Op::RegQ(_)) || sync_rd { "reg" } else { "wire" };
        writeln!(t, "  {} {}{}; // {}", kind, range(n.w as u32), e.names[i], d.loc_of(i as NodeId))
            .unwrap();
    }
    for (mi, m) in d.mems.iter().enumerate() {
        let l = m.loc;
        writeln!(
            t,
            "  reg {}{} [0:{}]; // {}:{}:{}",
            range(m.w as u32),
            e.mem_name(mi),
            m.depth - 1,
            d.files[l.file as usize],
            l.line,
            l.col
        )
        .unwrap();
    }
    writeln!(t).unwrap();

    // Combinational logic, in dependency order for readability.
    for (i, n) in d.nodes.iter().enumerate() {
        if let Op::Const(_) = n.op {
            if !e.names[i].is_empty() {
                writeln!(t, "  assign {} = {};", e.names[i], e.expr(i as NodeId)).unwrap();
            }
        }
    }
    for &id in &d.order {
        writeln!(t, "  assign {} = {};", e.names[id as usize], e.expr(id)).unwrap();
    }
    writeln!(t).unwrap();

    // Registers.
    if !d.regs.is_empty() {
        writeln!(t, "  always @(posedge clk) begin").unwrap();
        writeln!(t, "    if (rst) begin").unwrap();
        for r in &d.regs {
            writeln!(t, "      {} <= {};", e.names[r.q as usize], literal(r.init, r.w as u32)).unwrap();
        }
        writeln!(t, "    end else begin").unwrap();
        for r in &d.regs {
            writeln!(t, "      {} <= {};", e.names[r.q as usize], e.opnd(r.next)).unwrap();
        }
        writeln!(t, "    end").unwrap();
        writeln!(t, "  end").unwrap();
    }

    // Memories.
    for (mi, m) in d.mems.iter().enumerate() {
        let name = e.mem_name(mi);
        if !m.wports.is_empty() {
            writeln!(t, "  always @(posedge clk) begin").unwrap();
            for p in &m.wports {
                writeln!(
                    t,
                    "    if ({}) {}[{}] <= {};",
                    e.opnd(p.en),
                    name,
                    e.opnd(p.addr),
                    e.opnd(p.data)
                )
                .unwrap();
            }
            writeln!(t, "  end").unwrap();
        }
        for p in &m.rports {
            let Some(en) = p.en else { continue };
            let q = &e.names[p.node as usize];
            writeln!(t, "  always @(posedge clk) begin").unwrap();
            writeln!(t, "    if (rst) begin").unwrap();
            writeln!(t, "      {} <= {};", q, literal(0, m.w as u32)).unwrap();
            writeln!(t, "    end else begin").unwrap();
            writeln!(t, "      if ({}) {} <= {}[{}];", e.opnd(en), q, name, e.opnd(p.addr)).unwrap();
            writeln!(t, "    end").unwrap();
            writeln!(t, "  end").unwrap();
        }
        if !m.init.is_empty() {
            let file = format!("{}_{}.hex", mangle(&d.name), name);
            let mut hex = String::new();
            let digits = (m.w as usize + 3) / 4;
            for a in 0..m.depth as usize {
                let v = m.init.get(a).copied().unwrap_or(0);
                writeln!(hex, "{v:0digits$x}").unwrap();
            }
            writeln!(t, "  initial begin").unwrap();
            writeln!(t, "    $readmemh(\"{file}\", {name});").unwrap();
            writeln!(t, "  end").unwrap();
            files.push((file, hex));
        }
    }
    writeln!(t).unwrap();

    for p in &d.outputs {
        writeln!(t, "  assign {} = {};", mangle(&p.name), e.opnd(p.node)).unwrap();
    }
    writeln!(t, "endmodule").unwrap();

    VerilogOut { text: t, files, names: e.names }
}
