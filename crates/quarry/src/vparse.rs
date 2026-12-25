//! A parser for the Verilog subset that `verilog::emit` writes.
//!
//! It exists for one purpose: to read the emitted file back into a design so
//! that the round trip can be compared against the original (claim C7). It is
//! a real tokenizer and recursive-descent parser with operator precedence,
//! not a pattern match on the emitter's exact layout, so it will also accept
//! hand-written Verilog in the same subset.
//!
//! The subset is strict on purpose. Operands of a binary operator must have
//! equal widths, an assignment must match its target width, and signed and
//! unsigned operands may not be mixed in a comparison. Anything that would
//! need Verilog's implicit sizing rules is rejected instead of guessed at.

use crate::ir::*;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Id(String),
    Sys(String),
    Num { w: Option<u32>, v: u64 },
    Str(String),
    P(&'static str),
    Eof,
}

const PUNCT: &[&str] = &[
    ">>>", "<<<", "<=", ">=", "==", "!=", "&&", "||", "<<", ">>", "(", ")", "[", "]", "{", "}", ",",
    ";", ":", "?", "=", "+", "-", "~", "!", "&", "|", "^", "<", ">", "@", "#", "*", "/", "%", ".",
];

struct Lexed {
    toks: Vec<(Tok, u32)>,
    /// Trailing `//` comment text by line number.
    comments: HashMap<u32, String>,
}

fn lex(text: &str) -> Result<Lexed, String> {
    let b = text.as_bytes();
    let mut i = 0;
    let mut line = 1u32;
    let mut toks = Vec::new();
    let mut comments = HashMap::new();
    while i < b.len() {
        let c = b[i];
        if c == b'\n' {
            line += 1;
            i += 1;
        } else if c.is_ascii_whitespace() {
            i += 1;
        } else if c == b'/' && b.get(i + 1) == Some(&b'/') {
            let s = i + 2;
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            comments.insert(line, text[s..i].trim().to_string());
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                if b[i] == b'\n' {
                    line += 1;
                }
                i += 1;
            }
            i += 2;
        } else if c == b'"' {
            let s = i + 1;
            i += 1;
            while i < b.len() && b[i] != b'"' {
                i += 1;
            }
            if i >= b.len() {
                return Err(format!("line {line}: unterminated string"));
            }
            toks.push((Tok::Str(text[s..i].to_string()), line));
            i += 1;
        } else if c.is_ascii_alphabetic() || c == b'_' || c == b'$' {
            let s = i;
            i += 1;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$') {
                i += 1;
            }
            let word = &text[s..i];
            if c == b'$' {
                toks.push((Tok::Sys(word.to_string()), line));
            } else {
                toks.push((Tok::Id(word.to_string()), line));
            }
        } else if c.is_ascii_digit() || c == b'\'' {
            // [size] ' base digits   or   plain decimal
            let s = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
                i += 1;
            }
            let lead: String = text[s..i].chars().filter(|&ch| ch != '_').collect();
            if i < b.len() && b[i] == b'\'' {
                i += 1;
                if i < b.len() && (b[i] == b's' || b[i] == b'S') {
                    return Err(format!("line {line}: signed literals are outside the subset"));
                }
                let base = match b.get(i).map(|x| x.to_ascii_lowercase()) {
                    Some(b'h') => 16,
                    Some(b'd') => 10,
                    Some(b'b') => 2,
                    Some(b'o') => 8,
                    _ => return Err(format!("line {line}: bad number base")),
                };
                i += 1;
                let ds = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                let digits: String = text[ds..i].chars().filter(|&ch| ch != '_').collect();
                let v = u64::from_str_radix(&digits, base)
                    .map_err(|_| format!("line {line}: bad number '{}'", &text[s..i]))?;
                let w = if lead.is_empty() {
                    None
                } else {
                    Some(lead.parse::<u32>().map_err(|_| format!("line {line}: bad size"))?)
                };
                if let Some(w) = w {
                    if w == 0 || w > 64 || v & !mask(w) != 0 {
                        return Err(format!("line {line}: literal '{}' does not fit", &text[s..i]));
                    }
                }
                toks.push((Tok::Num { w, v }, line));
            } else {
                let v = lead.parse::<u64>().map_err(|_| format!("line {line}: bad number"))?;
                toks.push((Tok::Num { w: None, v }, line));
            }
        } else {
            let rest = &text[i..];
            match PUNCT.iter().find(|p| rest.starts_with(**p)) {
                Some(p) => {
                    toks.push((Tok::P(p), line));
                    i += p.len();
                }
                None => return Err(format!("line {line}: unexpected character '{}'", c as char)),
            }
        }
    }
    toks.push((Tok::Eof, line));
    Ok(Lexed { toks, comments })
}

#[derive(Clone, Debug)]
enum Ex {
    Num(Option<u32>, u64),
    Id(String),
    Index(String, Box<Ex>),
    Range(String, u32, u32),
    Cat(Vec<Ex>),
    Rep(u32, Box<Ex>),
    Un(&'static str, Box<Ex>),
    Bin(&'static str, Box<Ex>, Box<Ex>),
    Tern(Box<Ex>, Box<Ex>, Box<Ex>),
    Signed(Box<Ex>),
}

#[derive(Clone, Debug)]
enum St {
    Block(Vec<St>),
    If(Ex, Box<St>, Option<Box<St>>),
    Assign { target: String, index: Option<Ex>, rhs: Ex, line: u32 },
    Readmem { file: String, mem: String, line: u32 },
}

#[derive(Clone, Debug)]
struct Decl {
    is_reg: bool,
    w: u32,
    name: String,
    depth: Option<u32>,
    line: u32,
}

#[derive(Clone, Debug)]
struct PortDecl {
    output: bool,
    w: u32,
    name: String,
    line: u32,
}

struct Module {
    name: String,
    ports: Vec<PortDecl>,
    decls: Vec<Decl>,
    assigns: Vec<(String, Ex, u32)>,
    always: Vec<(St, u32)>,
    initials: Vec<St>,
}

struct Parser {
    toks: Vec<(Tok, u32)>,
    i: usize,
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.i].0
    }
    fn line(&self) -> u32 {
        self.toks[self.i].1
    }
    fn next(&mut self) -> Tok {
        let t = self.toks[self.i].0.clone();
        if self.i + 1 < self.toks.len() {
            self.i += 1;
        }
        t
    }
    fn err<T>(&self, msg: &str) -> Result<T, String> {
        Err(format!("line {}: {} (found {:?})", self.line(), msg, self.peek()))
    }
    fn is(&self, p: &str) -> bool {
        matches!(self.peek(), Tok::P(x) if *x == p)
    }
    fn is_kw(&self, k: &str) -> bool {
        matches!(self.peek(), Tok::Id(x) if x == k)
    }
    fn eat(&mut self, p: &str) -> bool {
        if self.is(p) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn eat_kw(&mut self, k: &str) -> bool {
        if self.is_kw(k) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, p: &str) -> Result<(), String> {
        if self.eat(p) {
            Ok(())
        } else {
            self.err(&format!("expected '{p}'"))
        }
    }
    fn expect_kw(&mut self, k: &str) -> Result<(), String> {
        if self.eat_kw(k) {
            Ok(())
        } else {
            self.err(&format!("expected '{k}'"))
        }
    }
    fn ident(&mut self) -> Result<String, String> {
        match self.next() {
            Tok::Id(s) => Ok(s),
            _ => {
                self.i -= 1;
                self.err("expected an identifier")
            }
        }
    }
    fn number(&mut self) -> Result<u64, String> {
        match self.next() {
            Tok::Num { v, .. } => Ok(v),
            _ => {
                self.i -= 1;
                self.err("expected a number")
            }
        }
    }

    /// Optional `[msb:0]`, returning the width.
    fn opt_range(&mut self) -> Result<u32, String> {
        if !self.eat("[") {
            return Ok(1);
        }
        let hi = self.number()?;
        self.expect(":")?;
        let lo = self.number()?;
        self.expect("]")?;
        if lo != 0 || hi > 63 {
            return self.err("ranges must be [msb:0] with msb <= 63");
        }
        Ok(hi as u32 + 1)
    }

    fn module(&mut self) -> Result<Module, String> {
        self.expect_kw("module")?;
        let name = self.ident()?;
        let mut m = Module {
            name,
            ports: Vec::new(),
            decls: Vec::new(),
            assigns: Vec::new(),
            always: Vec::new(),
            initials: Vec::new(),
        };
        self.expect("(")?;
        while !self.is(")") {
            let line = self.line();
            let output = if self.eat_kw("input") {
                false
            } else if self.eat_kw("output") {
                true
            } else {
                return self.err("expected 'input' or 'output'");
            };
            self.eat_kw("wire");
            let w = self.opt_range()?;
            let name = self.ident()?;
            m.ports.push(PortDecl { output, w, name, line });
            if !self.eat(",") {
                break;
            }
        }
        self.expect(")")?;
        self.expect(";")?;
        loop {
            let line = self.line();
            if self.eat_kw("endmodule") {
                break;
            } else if self.is_kw("wire") || self.is_kw("reg") {
                let is_reg = self.is_kw("reg");
                self.i += 1;
                let w = self.opt_range()?;
                let name = self.ident()?;
                let mut depth = None;
                if self.eat("[") {
                    let lo = self.number()?;
                    self.expect(":")?;
                    let hi = self.number()?;
                    self.expect("]")?;
                    if lo != 0 || !is_reg {
                        return self.err("a memory is 'reg [w:0] name [0:depth-1]'");
                    }
                    depth = Some(hi as u32 + 1);
                }
                if self.eat("=") {
                    if is_reg {
                        return self.err("reg initialisers are outside the subset");
                    }
                    let e = self.expr()?;
                    m.assigns.push((name.clone(), e, line));
                }
                self.expect(";")?;
                m.decls.push(Decl { is_reg, w, name, depth, line });
            } else if self.eat_kw("assign") {
                let name = self.ident()?;
                self.expect("=")?;
                let e = self.expr()?;
                self.expect(";")?;
                m.assigns.push((name, e, line));
            } else if self.eat_kw("always") {
                self.expect("@")?;
                self.expect("(")?;
                self.expect_kw("posedge")?;
                let clk = self.ident()?;
                if clk != "clk" {
                    return self.err("the only clock is 'clk'");
                }
                self.expect(")")?;
                let s = self.stmt()?;
                m.always.push((s, line));
            } else if self.eat_kw("initial") {
                let s = self.stmt()?;
                m.initials.push(s);
            } else {
                return self.err("expected a module item");
            }
        }
        Ok(m)
    }

    fn stmt(&mut self) -> Result<St, String> {
        let line = self.line();
        if self.eat_kw("begin") {
            let mut v = Vec::new();
            while !self.eat_kw("end") {
                v.push(self.stmt()?);
            }
            return Ok(St::Block(v));
        }
        if self.eat_kw("if") {
            self.expect("(")?;
            let c = self.expr()?;
            self.expect(")")?;
            let t = self.stmt()?;
            let e = if self.eat_kw("else") { Some(Box::new(self.stmt()?)) } else { None };
            return Ok(St::If(c, Box::new(t), e));
        }
        if let Tok::Sys(s) = self.peek().clone() {
            if s != "$readmemh" {
                return self.err("the only system task is $readmemh");
            }
            self.i += 1;
            self.expect("(")?;
            let file = match self.next() {
                Tok::Str(f) => f,
                _ => return self.err("expected a file name string"),
            };
            self.expect(",")?;
            let mem = self.ident()?;
            self.expect(")")?;
            self.expect(";")?;
            return Ok(St::Readmem { file, mem, line });
        }
        let target = self.ident()?;
        let index = if self.eat("[") {
            let e = self.expr()?;
            self.expect("]")?;
            Some(e)
        } else {
            None
        };
        self.expect("<=")?;
        let rhs = self.expr()?;
        self.expect(";")?;
        Ok(St::Assign { target, index, rhs, line })
    }

    fn expr(&mut self) -> Result<Ex, String> {
        let c = self.binary(0)?;
        if self.eat("?") {
            let a = self.expr()?;
            self.expect(":")?;
            let b = self.expr()?;
            return Ok(Ex::Tern(Box::new(c), Box::new(a), Box::new(b)));
        }
        Ok(c)
    }

    fn binary(&mut self, level: usize) -> Result<Ex, String> {
        const LEVELS: &[&[&str]] = &[
            &["||"],
            &["&&"],
            &["|"],
            &["^"],
            &["&"],
            &["==", "!="],
            &["<", "<=", ">", ">="],
            &["<<", ">>", ">>>"],
            &["+", "-"],
        ];
        if level == LEVELS.len() {
            return self.unary();
        }
        let mut lhs = self.binary(level + 1)?;
        loop {
            let op = match self.peek() {
                Tok::P(p) => LEVELS[level].iter().find(|o| *o == p).copied(),
                _ => None,
            };
            let Some(op) = op else { break };
            self.i += 1;
            let rhs = self.binary(level + 1)?;
            lhs = Ex::Bin(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Ex, String> {
        for op in ["~", "!", "-", "&", "|", "^"] {
            if self.is(op) {
                self.i += 1;
                let e = self.unary()?;
                return Ok(Ex::Un(op, Box::new(e)));
            }
        }
        self.primary()
    }

    fn primary(&mut self) -> Result<Ex, String> {
        match self.peek().clone() {
            Tok::Num { w, v } => {
                self.i += 1;
                Ok(Ex::Num(w, v))
            }
            Tok::P("(") => {
                self.i += 1;
                let e = self.expr()?;
                self.expect(")")?;
                Ok(e)
            }
            Tok::P("{") => {
                self.i += 1;
                // Replication {n{expr}} or concatenation {a, b, ...}.
                if let (Tok::Num { w: None, v }, Tok::P("{")) =
                    (self.peek().clone(), self.toks[self.i + 1].0.clone())
                {
                    self.i += 2;
                    let e = self.expr()?;
                    self.expect("}")?;
                    self.expect("}")?;
                    if v == 0 || v > 64 {
                        return self.err("replication count must be 1..=64");
                    }
                    return Ok(Ex::Rep(v as u32, Box::new(e)));
                }
                let mut parts = vec![self.expr()?];
                while self.eat(",") {
                    parts.push(self.expr()?);
                }
                self.expect("}")?;
                Ok(Ex::Cat(parts))
            }
            Tok::Sys(s) => {
                if s != "$signed" {
                    return self.err("the only system function is $signed");
                }
                self.i += 1;
                self.expect("(")?;
                let e = self.expr()?;
                self.expect(")")?;
                Ok(Ex::Signed(Box::new(e)))
            }
            Tok::Id(name) => {
                self.i += 1;
                if self.eat("[") {
                    // name[hi:lo] with constant bounds, or name[expr].
                    if let (Tok::Num { w: None, v: hi }, Tok::P(":")) =
                        (self.peek().clone(), self.toks[self.i + 1].0.clone())
                    {
                        self.i += 2;
                        let lo = self.number()?;
                        self.expect("]")?;
                        if lo > hi || hi > 63 {
                            return self.err("bad part select");
                        }
                        return Ok(Ex::Range(name, hi as u32, lo as u32));
                    }
                    let e = self.expr()?;
                    self.expect("]")?;
                    return Ok(Ex::Index(name, Box::new(e)));
                }
                Ok(Ex::Id(name))
            }
            _ => self.err("expected an expression"),
        }
    }
}

/// A lowered expression: a signal, or a number that has not been given a
/// width yet.
#[derive(Clone, Copy)]
enum Val {
    S(Sig, bool),
    Unsized(u64),
}

struct Lowerer<'a> {
    b: Builder,
    file: &'a str,
    comments: &'a HashMap<u32, String>,
    sigs: HashMap<String, Sig>,
    mems: HashMap<String, u32>,
    /// Memory index to (address width, data width).
    mem_shape: HashMap<u32, (u32, u32)>,
}

impl<'a> Lowerer<'a> {
    /// The location to give nodes made for the item on `line`: the original
    /// source location if the line carries one as a comment, else the
    /// Verilog file and line.
    fn loc(&mut self, line: u32) -> SrcLoc {
        if let Some(c) = self.comments.get(&line) {
            let mut it = c.rsplitn(3, ':');
            if let (Some(col), Some(ln), Some(file)) = (it.next(), it.next(), it.next()) {
                if let (Ok(col), Ok(ln)) = (col.parse::<u32>(), ln.parse::<u32>()) {
                    if !file.is_empty() && !file.contains(' ') {
                        return self.b.loc(file, ln, col);
                    }
                }
            }
        }
        self.b.loc(self.file, line, 1)
    }

    fn sized(&mut self, v: Val, w: u32, loc: SrcLoc) -> Result<Sig, String> {
        match v {
            Val::S(s, _) => {
                if s.width() != w {
                    return Err(format!("width {} where {} is needed", s.width(), w));
                }
                Ok(s)
            }
            Val::Unsized(n) => {
                if n & !mask(w) != 0 {
                    return Err(format!("number {n} does not fit in {w} bits"));
                }
                self.b.konst(n, w, loc)
            }
        }
    }

    /// Give both operands a width: an unsized number takes the width of the
    /// other side; two unsized numbers are 32 bits, as in Verilog.
    fn pair(&mut self, a: Val, b: Val, loc: SrcLoc) -> Result<(Sig, bool, Sig, bool), String> {
        let w = match (a, b) {
            (Val::S(s, _), _) => s.width(),
            (_, Val::S(s, _)) => s.width(),
            _ => 32,
        };
        let sa = matches!(a, Val::S(_, true));
        let sb = matches!(b, Val::S(_, true));
        let x = self.sized(a, w, loc)?;
        let y = self.sized(b, w, loc)?;
        Ok((x, sa, y, sb))
    }

    fn truthy(&mut self, v: Val, loc: SrcLoc) -> Result<Sig, String> {
        match v {
            Val::Unsized(n) => self.b.konst((n != 0) as u64, 1, loc),
            Val::S(s, _) => {
                if s.width() == 1 {
                    Ok(s)
                } else {
                    self.b.node(Op::RedOr(s.id()), 1, loc)
                }
            }
        }
    }

    fn self_sized(&mut self, v: Val, loc: SrcLoc) -> Result<Sig, String> {
        match v {
            Val::S(s, _) => Ok(s),
            Val::Unsized(n) => {
                if n > u32::MAX as u64 {
                    return Err(format!("unsized number {n} is wider than 32 bits"));
                }
                self.b.konst(n, 32, loc)
            }
        }
    }

    fn expr(&mut self, e: &Ex, loc: SrcLoc) -> Result<Val, String> {
        Ok(match e {
            Ex::Num(Some(w), v) => Val::S(self.b.konst(*v, *w, loc)?, false),
            Ex::Num(None, v) => Val::Unsized(*v),
            Ex::Id(name) => match self.sigs.get(name) {
                Some(s) => Val::S(*s, false),
                None => return Err(format!("unknown signal '{name}'")),
            },
            Ex::Index(name, idx) => {
                if let Some(&m) = self.mems.get(name) {
                    let aw = {
                        let v = self.expr(idx, loc)?;
                        let aw = self.b_mem_aw(m);
                        self.sized(v, aw, loc)?
                    };
                    Val::S(self.b.mem_read(m, aw, None, loc)?, false)
                } else {
                    let base = *self.sigs.get(name).ok_or(format!("unknown signal '{name}'"))?;
                    match **idx {
                        Ex::Num(None, bit) => {
                            Val::S(self.b.node(Op::Slice(base.id(), bit as u32), 1, loc)?, false)
                        }
                        _ => return Err("a bit select needs a constant index".into()),
                    }
                }
            }
            Ex::Range(name, hi, lo) => {
                let base = *self.sigs.get(name).ok_or(format!("unknown signal '{name}'"))?;
                Val::S(self.b.node(Op::Slice(base.id(), *lo), hi - lo + 1, loc)?, false)
            }
            Ex::Cat(parts) => {
                let mut acc: Option<Sig> = None;
                for p in parts {
                    let s = match self.expr(p, loc)? {
                        Val::S(s, _) => s,
                        Val::Unsized(_) => {
                            return Err("an unsized number in a concatenation".into())
                        }
                    };
                    acc = Some(match acc {
                        None => s,
                        Some(a) => self.b.node(Op::Cat(a.id(), s.id()), a.width() + s.width(), loc)?,
                    });
                }
                Val::S(acc.ok_or("empty concatenation")?, false)
            }
            Ex::Rep(n, inner) => {
                let s = match self.expr(inner, loc)? {
                    Val::S(s, _) => s,
                    Val::Unsized(_) => return Err("an unsized number in a replication".into()),
                };
                let mut acc = s;
                for _ in 1..*n {
                    acc = self.b.node(Op::Cat(acc.id(), s.id()), acc.width() + s.width(), loc)?;
                }
                Val::S(acc, false)
            }
            Ex::Signed(inner) => {
                let v = self.expr(inner, loc)?;
                Val::S(self.self_sized(v, loc)?, true)
            }
            Ex::Un(op, inner) => {
                let v = self.expr(inner, loc)?;
                let s = self.self_sized(v, loc)?;
                let w = s.width();
                Val::S(
                    match *op {
                        "~" => self.b.node(Op::Not(s.id()), w, loc)?,
                        "!" => {
                            let t = self.truthy(Val::S(s, false), loc)?;
                            self.b.node(Op::Not(t.id()), 1, loc)?
                        }
                        "-" => {
                            let z = self.b.konst(0, w, loc)?;
                            self.b.node(Op::Sub(z.id(), s.id()), w, loc)?
                        }
                        "|" => self.b.node(Op::RedOr(s.id()), 1, loc)?,
                        "&" => self.b.node(Op::RedAnd(s.id()), 1, loc)?,
                        "^" => self.b.node(Op::RedXor(s.id()), 1, loc)?,
                        _ => unreachable!(),
                    },
                    false,
                )
            }
            Ex::Bin(op, l, r) => {
                let lv = self.expr(l, loc)?;
                let rv = self.expr(r, loc)?;
                match *op {
                    "&&" | "||" => {
                        let a = self.truthy(lv, loc)?;
                        let b = self.truthy(rv, loc)?;
                        let o = if *op == "&&" { Op::And(a.id(), b.id()) } else { Op::Or(a.id(), b.id()) };
                        Val::S(self.b.node(o, 1, loc)?, false)
                    }
                    "<<" | ">>" | ">>>" => {
                        let a_signed = matches!(lv, Val::S(_, true));
                        let a = self.self_sized(lv, loc)?;
                        let amt = match rv {
                            Val::S(s, _) => s,
                            Val::Unsized(n) => {
                                let w = (64 - n.leading_zeros()).max(1);
                                self.b.konst(n, w, loc)?
                            }
                        };
                        let o = match *op {
                            "<<" => Op::Shl(a.id(), amt.id()),
                            ">>>" if a_signed => Op::Sra(a.id(), amt.id()),
                            _ => Op::Shr(a.id(), amt.id()),
                        };
                        Val::S(self.b.node(o, a.width(), loc)?, a_signed)
                    }
                    _ => {
                        let (a, sa, b, sb) = self.pair(lv, rv, loc)?;
                        let w = a.width();
                        let both = sa && sb;
                        let cmp = |s: &mut Self, x: Sig, y: Sig| -> Result<Sig, String> {
                            if sa != sb {
                                return Err("signed and unsigned operands in one comparison".into());
                            }
                            let o = if sa { Op::Lts(x.id(), y.id()) } else { Op::Ltu(x.id(), y.id()) };
                            s.b.node(o, 1, loc)
                        };
                        match *op {
                            "+" => Val::S(self.b.node(Op::Add(a.id(), b.id()), w, loc)?, both),
                            "-" => Val::S(self.b.node(Op::Sub(a.id(), b.id()), w, loc)?, both),
                            "&" => Val::S(self.b.node(Op::And(a.id(), b.id()), w, loc)?, both),
                            "|" => Val::S(self.b.node(Op::Or(a.id(), b.id()), w, loc)?, both),
                            "^" => Val::S(self.b.node(Op::Xor(a.id(), b.id()), w, loc)?, both),
                            "==" => Val::S(self.b.node(Op::Eq(a.id(), b.id()), 1, loc)?, false),
                            "!=" => {
                                let e = self.b.node(Op::Eq(a.id(), b.id()), 1, loc)?;
                                Val::S(self.b.node(Op::Not(e.id()), 1, loc)?, false)
                            }
                            "<" => Val::S(cmp(self, a, b)?, false),
                            ">" => Val::S(cmp(self, b, a)?, false),
                            "<=" => {
                                let gt = cmp(self, b, a)?;
                                Val::S(self.b.node(Op::Not(gt.id()), 1, loc)?, false)
                            }
                            ">=" => {
                                let lt = cmp(self, a, b)?;
                                Val::S(self.b.node(Op::Not(lt.id()), 1, loc)?, false)
                            }
                            other => return Err(format!("operator '{other}' is outside the subset")),
                        }
                    }
                }
            }
            Ex::Tern(c, a, b) => {
                let cv = self.expr(c, loc)?;
                let sel = self.truthy(cv, loc)?;
                let av = self.expr(a, loc)?;
                let bv = self.expr(b, loc)?;
                let (x, sa, y, sb) = self.pair(av, bv, loc)?;
                Val::S(self.b.node(Op::Mux(sel.id(), x.id(), y.id()), x.width(), loc)?, sa && sb)
            }
        })
    }

    fn b_mem_aw(&self, m: u32) -> u32 {
        self.mem_shape[&m].0
    }
}

/// What an always block does to each register, found by walking it.
struct Exec {
    /// Register name to its next-value signal.
    next: HashMap<String, Sig>,
}

/// Parse `text` and build the design it describes.
///
/// `file` names the Verilog file, for source locations of items that carry
/// no location comment. `read_file` supplies the contents of `$readmemh`
/// files by name.
pub fn parse(
    text: &str,
    file: &str,
    read_file: &dyn Fn(&str) -> Option<String>,
) -> Result<Design, String> {
    let lexed = lex(text)?;
    let mut p = Parser { toks: lexed.toks, i: 0 };
    let m = p.module()?;
    if *p.peek() != Tok::Eof {
        return p.err("text after endmodule");
    }
    build(&m, file, &lexed.comments, read_file)
}

/// If `s` is `if (rst) A else B` return `(A, B)`.
fn split_reset(s: &St) -> Option<(&St, &St)> {
    let s = unwrap_block(s);
    if let St::If(Ex::Id(c), a, Some(b)) = s {
        if c == "rst" {
            return Some((a, b));
        }
    }
    None
}

fn unwrap_block(s: &St) -> &St {
    match s {
        St::Block(v) if v.len() == 1 => unwrap_block(&v[0]),
        other => other,
    }
}

/// Collect constant reset assignments `r <= number`.
fn reset_values(s: &St, out: &mut HashMap<String, u64>) -> Result<(), String> {
    match s {
        St::Block(v) => {
            for x in v {
                reset_values(x, out)?;
            }
            Ok(())
        }
        St::Assign { target, index: None, rhs: Ex::Num(_, v), .. } => {
            out.insert(target.clone(), *v);
            Ok(())
        }
        St::Assign { line, .. } => Err(format!("line {line}: a reset value must be a constant")),
        _ => Err("only constant assignments are allowed in a reset branch".into()),
    }
}

/// Is `body` exactly `if (en) q <= mem[addr];` ? Returns (q, en, mem, addr).
fn sync_read_shape<'s>(
    body: &'s St,
    mems: &HashMap<String, u32>,
) -> Option<(&'s str, &'s Ex, &'s str, &'s Ex)> {
    if let St::If(en, t, None) = unwrap_block(body) {
        if let St::Assign { target, index: None, rhs: Ex::Index(mem, addr), .. } = unwrap_block(t) {
            if mems.contains_key(mem) {
                return Some((target, en, mem, addr));
            }
        }
    }
    None
}

fn build(
    m: &Module,
    file: &str,
    comments: &HashMap<u32, String>,
    read_file: &dyn Fn(&str) -> Option<String>,
) -> Result<Design, String> {
    let mut lw = LowererFull {
        l: Lowerer {
            b: Builder::new(&m.name),
            file,
            comments,
            sigs: HashMap::new(),
            mems: HashMap::new(),
            mem_shape: HashMap::new(),
        },
    };
    lw.run(m, read_file)?;
    lw.l.b.finish()
}

struct LowererFull<'a> {
    l: Lowerer<'a>,
}

impl<'a> LowererFull<'a> {
    fn run(&mut self, m: &Module, read_file: &dyn Fn(&str) -> Option<String>) -> Result<(), String> {
        let l = &mut self.l;

        // Ports. `clk` and `rst` are implicit in a design.
        let mut outputs = Vec::new();
        let mut saw_clk = false;
        let mut saw_rst = false;
        for p in &m.ports {
            let loc = l.loc(p.line);
            if !p.output && p.name == "clk" {
                saw_clk = true;
            } else if !p.output && p.name == "rst" {
                saw_rst = true;
            } else if p.output {
                let s = l.b.wire(&p.name, p.w, loc)?;
                l.sigs.insert(p.name.clone(), s);
                outputs.push((p.name.clone(), s));
            } else {
                let s = l.b.input(&p.name, p.w, loc)?;
                l.sigs.insert(p.name.clone(), s);
            }
        }
        if !saw_clk || !saw_rst {
            return Err("a module needs 'clk' and 'rst' inputs".into());
        }

        // Memories first, so always blocks can be classified.
        for d in &m.decls {
            if let Some(depth) = d.depth {
                let loc = l.loc(d.line);
                let idx = l.b.mem(&d.name, depth, d.w, loc).map_err(|e| format!("line {}: {e}", d.line))?;
                l.mems.insert(d.name.clone(), idx);
                l.mem_shape.insert(idx, (depth.trailing_zeros(), d.w));
            }
        }

        // Classify always blocks and collect reset values.
        let mut resets: HashMap<String, u64> = HashMap::new();
        let mut sync_regs: HashMap<String, usize> = HashMap::new();
        for (bi, (s, _)) in m.always.iter().enumerate() {
            let body = match split_reset(s) {
                Some((r, body)) => {
                    reset_values(r, &mut resets)?;
                    body
                }
                None => s,
            };
            if let Some((q, _, _, _)) = sync_read_shape(body, &l.mems) {
                sync_regs.insert(q.to_string(), bi);
            }
        }

        // Signals. A synchronous read output is declared as a wire and tied
        // to its read port later.
        let mut reg_idx: HashMap<String, u32> = HashMap::new();
        for d in &m.decls {
            if d.depth.is_some() {
                continue;
            }
            if l.sigs.contains_key(&d.name) {
                return Err(format!("line {}: '{}' declared twice", d.line, d.name));
            }
            let loc = l.loc(d.line);
            if d.is_reg && !sync_regs.contains_key(&d.name) {
                let init = resets.get(&d.name).copied().unwrap_or(0);
                let (idx, q) = l.b.reg(&d.name, d.w, init, loc).map_err(|e| format!("line {}: {e}", d.line))?;
                reg_idx.insert(d.name.clone(), idx);
                l.sigs.insert(d.name.clone(), q);
            } else {
                if d.is_reg && resets.get(&d.name).copied().unwrap_or(0) != 0 {
                    return Err(format!("line {}: a memory read register resets to zero", d.line));
                }
                let s = l.b.wire(&d.name, d.w, loc)?;
                l.sigs.insert(d.name.clone(), s);
            }
        }

        // Continuous assignments.
        for (name, e, line) in &m.assigns {
            let target = *l.sigs.get(name).ok_or(format!("line {line}: unknown wire '{name}'"))?;
            let loc = l.loc(*line);
            let v = l.expr(e, loc).map_err(|x| format!("line {line}: {x}"))?;
            let s = l.sized(v, target.width(), loc).map_err(|x| format!("line {line}: {x}"))?;
            l.b.assign(target, s).map_err(|x| format!("line {line}: {x}"))?;
        }

        // Always blocks.
        let mut assigned: HashMap<String, u32> = HashMap::new();
        for (bi, (s, line)) in m.always.iter().enumerate() {
            let l = &mut self.l;
            let body = match split_reset(s) {
                Some((_, body)) => body,
                None => s,
            };
            let loc = l.loc(*line);
            if sync_regs.values().any(|&x| x == bi) {
                let (q, en, mem, addr) = sync_read_shape(body, &l.mems).unwrap();
                let midx = l.mems[mem];
                let env = l.expr(en, loc).map_err(|x| format!("line {line}: {x}"))?;
                let en_s = l.truthy(env, loc)?;
                let av = l.expr(addr, loc).map_err(|x| format!("line {line}: {x}"))?;
                let aw = l.b_mem_aw(midx);
                let a_s = l.sized(av, aw, loc).map_err(|x| format!("line {line}: {x}"))?;
                let port = l.b.mem_read(midx, a_s, Some(en_s), loc)?;
                let target = l.sigs[q];
                l.b.assign(target, port).map_err(|x| format!("line {line}: {x}"))?;
                continue;
            }
            let mut ex = Exec { next: HashMap::new() };
            self.exec(body, None, &mut ex, &reg_idx)?;
            let l = &mut self.l;
            for (name, v) in ex.next {
                if assigned.insert(name.clone(), *line).is_some() {
                    return Err(format!("line {line}: '{name}' is driven by two always blocks"));
                }
                l.b.reg_next(reg_idx[&name], v).map_err(|x| format!("line {line}: {x}"))?;
            }
        }
        let l = &mut self.l;

        for s in &m.initials {
            let items: Vec<&St> = match s {
                St::Block(v) => v.iter().collect(),
                other => vec![other],
            };
            for it in items {
                let St::Readmem { file, mem, line } = it else {
                    return Err("an initial block may only hold $readmemh".into());
                };
                let idx = *l.mems.get(mem).ok_or(format!("line {line}: unknown memory '{mem}'"))?;
                let text = read_file(file).ok_or(format!("line {line}: cannot read '{file}'"))?;
                let mut data = Vec::new();
                for tok in text.split_whitespace() {
                    let v = u64::from_str_radix(&tok.replace('_', ""), 16)
                        .map_err(|_| format!("{file}: bad hex word '{tok}'"))?;
                    data.push(v);
                }
                l.b.mem_init(idx, &data).map_err(|x| format!("line {line}: {x}"))?;
            }
        }

        for (name, s) in outputs {
            l.b.output(&name, s)?;
        }
        Ok(())
    }

    /// Walk a statement, tracking each register's next value. `cond` is the
    /// path condition, needed for memory write enables.
    fn exec(
        &mut self,
        s: &St,
        cond: Option<Sig>,
        ex: &mut Exec,
        regs: &HashMap<String, u32>,
    ) -> Result<(), String> {
        match s {
            St::Block(v) => {
                for x in v {
                    self.exec(x, cond, ex, regs)?;
                }
                Ok(())
            }
            St::Readmem { line, .. } => Err(format!("line {line}: $readmemh outside initial")),
            St::If(c, t, e) => {
                let l = &mut self.l;
                let loc = l.b.loc(l.file, 0, 1);
                let cv = l.expr(c, loc)?;
                let cs = l.truthy(cv, loc)?;
                let ncs = l.b.node(Op::Not(cs.id()), 1, loc)?;
                let and = |l: &mut Lowerer, a: Option<Sig>, b: Sig| -> Result<Sig, String> {
                    match a {
                        None => Ok(b),
                        Some(a) => l.b.node(Op::And(a.id(), b.id()), 1, loc),
                    }
                };
                let ct = and(l, cond, cs)?;
                let ce = and(l, cond, ncs)?;
                let mut et = Exec { next: ex.next.clone() };
                let mut ee = Exec { next: ex.next.clone() };
                self.exec(t, Some(ct), &mut et, regs)?;
                if let Some(e) = e {
                    self.exec(e, Some(ce), &mut ee, regs)?;
                }
                let l = &mut self.l;
                let mut names: Vec<&String> = et.next.keys().chain(ee.next.keys()).collect();
                names.sort();
                names.dedup();
                for name in names {
                    let q = l.sigs[name];
                    let vt = et.next.get(name).copied().unwrap_or(q);
                    let ve = ee.next.get(name).copied().unwrap_or(q);
                    let merged = if vt.id() == ve.id() {
                        vt
                    } else {
                        l.b.node(Op::Mux(cs.id(), vt.id(), ve.id()), q.width(), loc)?
                    };
                    ex.next.insert(name.clone(), merged);
                }
                Ok(())
            }
            St::Assign { target, index, rhs, line } => {
                let l = &mut self.l;
                let loc = l.loc(*line);
                if let Some(idx) = index {
                    let m = *l.mems.get(target).ok_or(format!("line {line}: '{target}' is not a memory"))?;
                    let (aw, w) = l.mem_shape[&m];
                    let av = l.expr(idx, loc).map_err(|x| format!("line {line}: {x}"))?;
                    let a = l.sized(av, aw, loc).map_err(|x| format!("line {line}: {x}"))?;
                    let dv = l.expr(rhs, loc).map_err(|x| format!("line {line}: {x}"))?;
                    let dsig = l.sized(dv, w, loc).map_err(|x| format!("line {line}: {x}"))?;
                    let en = match cond {
                        Some(c) => c,
                        None => l.b.konst(1, 1, loc)?,
                    };
                    l.b.mem_write(m, en, a, dsig).map_err(|x| format!("line {line}: {x}"))
                } else {
                    if !regs.contains_key(target) {
                        return Err(format!("line {line}: '{target}' is not a register"));
                    }
                    let w = l.sigs[target].width();
                    let v = l.expr(rhs, loc).map_err(|x| format!("line {line}: {x}"))?;
                    let s = l.sized(v, w, loc).map_err(|x| format!("line {line}: {x}"))?;
                    ex.next.insert(target.clone(), s);
                    Ok(())
                }
            }
        }
    }
}
