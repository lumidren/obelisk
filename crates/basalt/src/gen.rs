//! Code generation: typed tree to RV32IM assembly text.
//!
//! Deliberately plain. Every variable lives in the stack frame; expressions
//! are evaluated into the temporaries `t0` to `t6` used as a stack; a call
//! saves the live temporaries. Nothing is optimised: the generated code is
//! meant to be obviously what the source says, and the source map is exact.
//!
//! Frame, with `s0` holding the caller's stack pointer:
//!
//! ```text
//!   s0 - 4      return address
//!   s0 - 8      caller's s0
//!   s0 - 8 - k  local at offset k (k = 4, 8, ...)
//! ```
//!
//! Run-time checks call `__panic` with `a0` = kind (1 out of bounds,
//! 2 division by zero) and `a1` = source line.

use crate::ast::*;
use crate::check::*;
use std::fmt::Write;

pub const PANIC_BOUNDS: u32 = 1;
pub const PANIC_DIVIDE: u32 = 2;
/// Device address written by `trace(x)`. A write there has no effect on the
/// hardware; it appears on the retire port and in the model's device log.
pub const TRACE_ADDR: u32 = 0x1000_0014;
pub const HALT_ADDR: u32 = 0x1000_0010;

const TEMPS: [&str; 7] = ["t0", "t1", "t2", "t3", "t4", "t5", "t6"];

pub struct Gen {
    pub asm: String,
    /// For each line of `asm`: the source position it was generated for.
    pub line_pos: Vec<Pos>,
    cur: Pos,
    label: u32,
    bounds_checks: bool,
    func: String,
    loop_labels: Vec<(String, String)>,
}

impl Gen {
    pub fn new(bounds_checks: bool) -> Gen {
        Gen {
            asm: String::new(),
            line_pos: Vec::new(),
            cur: Pos::default(),
            label: 0,
            bounds_checks,
            func: String::new(),
            loop_labels: Vec::new(),
        }
    }

    fn emit(&mut self, text: &str) {
        writeln!(self.asm, "    {text}").unwrap();
        self.line_pos.push(self.cur);
    }

    fn label(&mut self, name: &str) {
        writeln!(self.asm, "{name}:").unwrap();
        self.line_pos.push(self.cur);
    }

    fn fresh(&mut self, what: &str) -> String {
        self.label += 1;
        format!(".L{}_{}", what, self.label)
    }

    /// `reg = s0 - 8 - off`, the address of a frame slot.
    fn slot_addr(&mut self, reg: &str, off: u32) {
        let d = off as i64 + 8;
        if d <= 2040 {
            self.emit(&format!("addi {reg}, s0, -{d}"));
        } else {
            self.emit(&format!("li {reg}, {d}"));
            self.emit(&format!("sub {reg}, s0, {reg}"));
        }
    }

    fn load_slot(&mut self, reg: &str, off: u32) {
        let d = off as i64 + 8;
        if d <= 2040 {
            self.emit(&format!("lw {reg}, -{d}(s0)"));
        } else {
            self.slot_addr(reg, off);
            self.emit(&format!("lw {reg}, 0({reg})"));
        }
    }

    /// Store `reg` to a frame slot, using `scratch` for far offsets.
    fn store_slot(&mut self, reg: &str, off: u32, scratch: &str) {
        let d = off as i64 + 8;
        if d <= 2040 {
            self.emit(&format!("sw {reg}, -{d}(s0)"));
        } else {
            self.slot_addr(scratch, off);
            self.emit(&format!("sw {reg}, 0({scratch})"));
        }
    }

    fn push(&mut self, reg: &str) {
        self.emit("addi sp, sp, -4");
        self.emit(&format!("sw {reg}, 0(sp)"));
    }

    fn panic(&mut self, kind: u32) {
        self.emit(&format!("li a0, {kind}"));
        self.emit(&format!("li a1, {}", self.cur.line));
        self.emit("j __panic");
    }

    /// Put the address and length of an array in `addr` and `len`.
    fn base(&mut self, b: &Base, addr: &str, len: &str) {
        match b {
            Base::Local { off, len: n } => {
                self.slot_addr(addr, *off);
                self.emit(&format!("li {len}, {n}"));
            }
            Base::Global { label, len: n } => {
                self.emit(&format!("la {addr}, g_{label}"));
                self.emit(&format!("li {len}, {n}"));
            }
            Base::Slice { ptr_off, len_off } => {
                self.load_slot(addr, *ptr_off);
                self.load_slot(len, *len_off);
            }
        }
    }

    /// Address of element `idx` (in `TEMPS[d]`) of `base`, bounds checked.
    /// Leaves the address in `a2`. Uses a0 to a2.
    fn elem_addr(&mut self, base: &Base, d: usize, elem: &Type) {
        let t = TEMPS[d];
        self.base(base, "a2", "a0");
        if self.bounds_checks {
            let ok = self.fresh("inb");
            self.emit(&format!("bltu {t}, a0, {ok}"));
            self.panic(PANIC_BOUNDS);
            self.label(&ok);
        }
        if elem.size() == 4 {
            self.emit(&format!("slli a1, {t}, 2"));
            self.emit("add a2, a2, a1");
        } else {
            self.emit(&format!("add a2, a2, {t}"));
        }
    }

    fn mask(&mut self, reg: &str, ty: &Type) {
        if *ty == Type::U8 {
            self.emit(&format!("andi {reg}, {reg}, 255"));
        }
    }

    /// Evaluate `e` into `TEMPS[d]`.
    fn expr(&mut self, e: &TExpr, d: usize) {
        assert!(d < TEMPS.len(), "{}:{}: expression too deeply nested", e.pos.line, e.pos.col);
        let t = TEMPS[d];
        match &e.kind {
            TE::Const(v) => self.emit(&format!("li {t}, {v}")),
            TE::Local(off) => self.load_slot(t, *off),
            TE::Global(name) => {
                self.emit(&format!("la {t}, g_{name}"));
                self.emit(&format!("lw {t}, 0({t})"));
            }
            TE::Reg(addr) => {
                self.emit(&format!("li {t}, {addr}"));
                self.emit(&format!("lw {t}, 0({t})"));
            }
            TE::Index { base, idx } => {
                self.expr(idx, d);
                self.elem_addr(base, d, &e.ty);
                let op = if e.ty.size() == 4 { "lw" } else { "lbu" };
                self.emit(&format!("{op} {t}, 0(a2)"));
            }
            TE::Len(base) => {
                self.base(base, "a2", t);
            }
            TE::Unary(op, x) => {
                self.expr(x, d);
                match op {
                    UnOp::Neg => self.emit(&format!("neg {t}, {t}")),
                    UnOp::Not => self.emit(&format!("not {t}, {t}")),
                    UnOp::LogNot => self.emit(&format!("seqz {t}, {t}")),
                }
                self.mask(t, &e.ty);
            }
            TE::Cast(x) => {
                self.expr(x, d);
                self.mask(t, &e.ty);
            }
            TE::Binary(op, l, r) => self.binary(*op, l, r, &e.ty, d),
            TE::Call(name, args) => self.call(name, args, d, e.ty != Type::Unit),
            TE::AddrOf(base) => self.base(base, t, "a0"),
            TE::Special(which, args) => self.special(*which, args, d),
            TE::Trace(x) | TE::Halt(x) => {
                self.expr(x, d);
                let addr = if matches!(e.kind, TE::Trace(_)) { TRACE_ADDR } else { HALT_ADDR };
                self.emit(&format!("li a0, {addr}"));
                self.emit(&format!("sw {t}, 0(a0)"));
                if matches!(e.kind, TE::Halt(_)) {
                    let spin = self.fresh("halt");
                    self.label(&spin);
                    self.emit(&format!("j {spin}"));
                }
            }
        }
    }

    /// One of the functions that stand for particular instructions.
    fn special(&mut self, which: Special, args: &[TExpr], d: usize) {
        assert!(d + args.len() <= TEMPS.len(), "{}:{}: expression too deeply nested", self.cur.line, self.cur.col);
        for (i, a) in args.iter().enumerate() {
            self.expr(a, d + i);
        }
        let t = TEMPS[d];
        let u = TEMPS[(d + 1).min(TEMPS.len() - 1)];
        match which {
            Special::Ecall => {
                self.emit(&format!("mv a7, {t}"));
                for i in 0..3 {
                    self.emit(&format!("mv a{i}, {}", TEMPS[d + 1 + i]));
                }
                self.emit("ecall");
                self.emit(&format!("mv {t}, a0"));
            }
            Special::CsrRead(n) => self.emit(&format!("csrr {t}, {n}")),
            Special::CsrWrite(n) => self.emit(&format!("csrw {n}, {t}")),
            Special::Load32 => self.emit(&format!("lw {t}, 0({t})")),
            Special::Load8 => self.emit(&format!("lbu {t}, 0({t})")),
            Special::Store32 => self.emit(&format!("sw {u}, 0({t})")),
            Special::Store8 => self.emit(&format!("sb {u}, 0({t})")),
            Special::FenceI => self.emit("fence.i"),
            Special::Wfi => self.emit("wfi"),
            Special::Jump => self.emit(&format!("jr {t}")),
        }
    }

    fn binary(&mut self, op: BinOp, l: &TExpr, r: &TExpr, ty: &Type, d: usize) {
        let t = TEMPS[d];
        if matches!(op, BinOp::LogAnd | BinOp::LogOr) {
            // Short circuit: the right side runs only if it can change the answer.
            let done = self.fresh("sc");
            self.expr(l, d);
            let skip = if op == BinOp::LogAnd { "beqz" } else { "bnez" };
            let go = self.fresh("scgo");
            self.emit(&format!("{} {t}, {go}", if skip == "beqz" { "bnez" } else { "beqz" }));
            self.emit(&format!("j {done}"));
            self.label(&go);
            self.expr(r, d);
            self.label(&done);
            return;
        }
        assert!(d + 1 < TEMPS.len(), "{}:{}: expression too deeply nested", l.pos.line, l.pos.col);
        let u = TEMPS[d + 1];
        self.expr(l, d);
        self.expr(r, d + 1);
        let signed = l.ty == Type::I32;
        match op {
            BinOp::Add => self.emit(&format!("add {t}, {t}, {u}")),
            BinOp::Sub => self.emit(&format!("sub {t}, {t}, {u}")),
            BinOp::Mul => self.emit(&format!("mul {t}, {t}, {u}")),
            BinOp::Div | BinOp::Rem => {
                let ok = self.fresh("nz");
                self.emit(&format!("bnez {u}, {ok}"));
                self.panic(PANIC_DIVIDE);
                self.label(&ok);
                let ins = match (op, signed) {
                    (BinOp::Div, true) => "div",
                    (BinOp::Div, false) => "divu",
                    (_, true) => "rem",
                    (_, false) => "remu",
                };
                self.emit(&format!("{ins} {t}, {t}, {u}"));
            }
            BinOp::And => self.emit(&format!("and {t}, {t}, {u}")),
            BinOp::Or => self.emit(&format!("or {t}, {t}, {u}")),
            BinOp::Xor => self.emit(&format!("xor {t}, {t}, {u}")),
            BinOp::Shl => self.emit(&format!("sll {t}, {t}, {u}")),
            BinOp::Shr => self.emit(&format!("{} {t}, {t}, {u}", if signed { "sra" } else { "srl" })),
            BinOp::Eq => {
                self.emit(&format!("xor {t}, {t}, {u}"));
                self.emit(&format!("seqz {t}, {t}"));
            }
            BinOp::Ne => {
                self.emit(&format!("xor {t}, {t}, {u}"));
                self.emit(&format!("snez {t}, {t}"));
            }
            BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge => {
                let slt = if signed { "slt" } else { "sltu" };
                // a < b, b < a, !(b < a), !(a < b)
                let (x, y) = if matches!(op, BinOp::Lt | BinOp::Ge) { (t, u) } else { (u, t) };
                self.emit(&format!("{slt} {t}, {x}, {y}"));
                if matches!(op, BinOp::Le | BinOp::Ge) {
                    self.emit(&format!("xori {t}, {t}, 1"));
                }
            }
            BinOp::LogAnd | BinOp::LogOr => unreachable!(),
        }
        if !matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge) {
            self.mask(t, ty);
        }
    }

    fn call(&mut self, name: &str, args: &[TArg], d: usize, has_result: bool) {
        // Temporaries below `d` are live across the call.
        for reg in TEMPS.iter().take(d) {
            self.push(reg);
        }
        let mut words = 0;
        for a in args {
            match a {
                TArg::Value(x) => {
                    self.expr(x, 0);
                    self.push("t0");
                    words += 1;
                }
                TArg::Slice { base, range, elem } => {
                    match range {
                        None => self.base(base, "t0", "t1"),
                        Some((lo, hi)) => {
                            // base[lo..hi]: requires lo <= hi <= len.
                            self.expr(lo, 0);
                            self.expr(hi, 1);
                            self.base(base, "a2", "a0");
                            if self.bounds_checks {
                                let ok1 = self.fresh("rng");
                                self.emit(&format!("bgeu a0, t1, {ok1}"));
                                self.panic(PANIC_BOUNDS);
                                self.label(&ok1);
                                let ok2 = self.fresh("rng");
                                self.emit(&format!("bgeu t1, t0, {ok2}"));
                                self.panic(PANIC_BOUNDS);
                                self.label(&ok2);
                            }
                            self.emit("sub t1, t1, t0");
                            if elem.size() == 4 {
                                self.emit("slli t0, t0, 2");
                            }
                            self.emit("add t0, a2, t0");
                        }
                    }
                    self.push("t0");
                    self.push("t1");
                    words += 2;
                }
            }
        }
        for i in 0..words {
            self.emit(&format!("lw a{i}, {}(sp)", 4 * (words - 1 - i)));
        }
        if words > 0 {
            self.emit(&format!("addi sp, sp, {}", 4 * words));
        }
        self.emit(&format!("call f_{name}"));
        for (i, reg) in TEMPS.iter().take(d).enumerate().rev() {
            let _ = i;
            self.emit(&format!("lw {reg}, 0(sp)"));
            self.emit("addi sp, sp, 4");
        }
        if has_result {
            self.emit(&format!("mv {}, a0", TEMPS[d]));
        }
    }

    /// Branch to `target` when `TEMPS[0]` is zero; always in range.
    fn branch_if_zero(&mut self, target: &str) {
        let go = self.fresh("go");
        self.emit(&format!("bnez t0, {go}"));
        self.emit(&format!("j {target}"));
        self.label(&go);
    }

    fn block(&mut self, stmts: &[TStmt]) {
        for s in stmts {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &TStmt) {
        self.cur = s.pos;
        match &s.kind {
            TS::Store(place, value) => match place {
                Place::Local(off) => {
                    self.expr(value, 0);
                    self.store_slot("t0", *off, "a0");
                }
                Place::Global(name) => {
                    self.expr(value, 0);
                    self.emit(&format!("la a0, g_{name}"));
                    self.emit("sw t0, 0(a0)");
                }
                Place::Reg(addr) => {
                    self.expr(value, 0);
                    self.emit(&format!("li a0, {addr}"));
                    self.emit("sw t0, 0(a0)");
                }
                Place::Elem { base, idx, elem } => {
                    // Value first, then index: the store is the last thing that happens.
                    self.expr(value, 0);
                    self.expr(idx, 1);
                    self.elem_addr(base, 1, elem);
                    let op = if elem.size() == 4 { "sw" } else { "sb" };
                    self.emit(&format!("{op} t0, 0(a2)"));
                }
            },
            TS::Zero { off, size } => {
                self.slot_addr("a0", *off);
                self.emit(&format!("li a1, {}", size / 4));
                let top = self.fresh("zero");
                self.label(&top);
                self.emit("sw zero, 0(a0)");
                self.emit("addi a0, a0, 4");
                self.emit("addi a1, a1, -1");
                self.emit(&format!("bnez a1, {top}"));
            }
            TS::If(c, t, e) => {
                let (els, end) = (self.fresh("else"), self.fresh("endif"));
                self.expr(c, 0);
                self.branch_if_zero(&els);
                self.block(t);
                self.cur = s.pos;
                self.emit(&format!("j {end}"));
                self.label(&els);
                self.block(e);
                self.label(&end);
            }
            TS::While(c, body) => {
                let (top, end) = (self.fresh("while"), self.fresh("endwhile"));
                self.label(&top);
                self.expr(c, 0);
                self.branch_if_zero(&end);
                self.loop_labels.push((top.clone(), end.clone()));
                self.block(body);
                self.loop_labels.pop();
                self.cur = s.pos;
                self.emit(&format!("j {top}"));
                self.label(&end);
            }
            TS::Return(v) => {
                if let Some(v) = v {
                    self.expr(v, 0);
                    self.emit("mv a0, t0");
                }
                self.emit(&format!("j .Lret_{}", self.func));
            }
            TS::Break => {
                let end = self.loop_labels.last().unwrap().1.clone();
                self.emit(&format!("j {end}"));
            }
            TS::Continue => {
                let top = self.loop_labels.last().unwrap().0.clone();
                self.emit(&format!("j {top}"));
            }
            TS::Expr(e) => self.expr(e, 0),
        }
    }

    pub fn func(&mut self, f: &TFunc) {
        self.cur = f.pos;
        self.func = f.name.clone();
        let frame = (f.locals + 8 + 15) & !15;
        self.label(&format!("f_{}", f.name));
        if frame <= 2040 {
            self.emit(&format!("addi sp, sp, -{frame}"));
            self.emit(&format!("sw ra, {}(sp)", frame - 4));
            self.emit(&format!("sw s0, {}(sp)", frame - 8));
            self.emit(&format!("addi s0, sp, {frame}"));
        } else {
            // a0 to a7 hold arguments here; t5 and t6 are free.
            self.emit("mv t6, sp");
            self.emit(&format!("li t5, {frame}"));
            self.emit("sub sp, sp, t5");
            self.emit("sw ra, -4(t6)");
            self.emit("sw s0, -8(t6)");
            self.emit("mv s0, t6");
        }
        // Parameters arrive in a0.. and move to their frame slots.
        let mut reg = 0;
        for (ty, off) in f.params.iter().zip(&f.param_offs) {
            self.store_slot(&format!("a{reg}"), *off, "t0");
            reg += 1;
            if matches!(ty, Type::Slice(..)) {
                self.store_slot(&format!("a{reg}"), *off + 4, "t0");
                reg += 1;
            }
        }
        self.block(&f.body);
        self.cur = f.pos;
        self.label(&format!(".Lret_{}", f.name));
        self.emit("lw ra, -4(s0)");
        self.emit("mv a7, s0");
        self.emit("lw s0, -8(s0)");
        self.emit("mv sp, a7");
        self.emit("ret");
    }

    /// The data section: one word per scalar, packed bytes for byte arrays.
    pub fn globals(&mut self, globals: &[TGlobal]) {
        self.cur = Pos::default();
        for g in globals {
            self.label(&format!("g_{}", g.name));
            match &g.ty {
                Type::Array(elem, _) if elem.size() == 1 => {
                    let mut padded = g.init.clone();
                    while padded.len() % 4 != 0 {
                        padded.push(0);
                    }
                    for chunk in padded.chunks(4) {
                        let w = chunk.iter().enumerate().fold(0u32, |acc, (i, b)| acc | (b & 0xFF) << (8 * i));
                        self.emit(&format!(".word {w}"));
                    }
                }
                _ => {
                    for v in &g.init {
                        self.emit(&format!(".word {v}"));
                    }
                }
            }
        }
    }
}
