//! A subset of IEC 61131-3 Structured Text, lowered onto the Basalt tree.
//!
//! The front end parses a `PROGRAM`, checks the Structured Text types and
//! produces a Basalt [`Program`] whose nodes carry the Structured Text source
//! positions. From there the ordinary checker and code generator take over,
//! so a control program gets the same bounds checks, the same defined
//! arithmetic and the same source map as everything else.
//!
//! What is supported:
//!
//! * `PROGRAM name ... END_PROGRAM` with `VAR ... END_VAR` blocks.
//! * Types `BOOL`, `INT`, `DINT`, `TIME`, `REAL`. `INT` and `DINT` are both
//!   32-bit signed (a deviation: IEC `INT` is 16 bits). `TIME` is a count of
//!   milliseconds. `REAL` is fixed point with 16 fractional bits; there is no
//!   floating-point hardware.
//! * Direct addresses: `%IXw.b` (input bit), `%IWw` (input word), `%QXw.b`
//!   (output bit), `%QWw` (output word), over the process images `__in` and
//!   `__out`. The program reads inputs and writes its output image; the
//!   runtime copies devices to and from the images around each scan.
//! * Statements: assignment, `IF`/`ELSIF`/`ELSE`, `CASE` with values and
//!   ranges, `FOR` with a constant `BY`, `WHILE`, `EXIT`, function block calls.
//! * Function blocks `TON`, `TOF`, `R_TRIG`, `F_TRIG`, `SR`, `RS`, `CTU`,
//!   expanded in place over per-instance state. Timers advance by the scan
//!   period `__dt_ms`.
//! * Operators `+ - * / MOD`, comparisons, `AND OR XOR NOT`, and the
//!   conversions `INT_TO_REAL`, `REAL_TO_INT`.

use crate::ast::*;
use std::collections::HashMap;

pub const IMAGE_WORDS: u32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StType {
    Bool,
    Int,
    Time,
    Real,
}

impl StType {
    fn name(self) -> &'static str {
        match self {
            StType::Bool => "BOOL",
            StType::Int => "INT",
            StType::Time => "TIME",
            StType::Real => "REAL",
        }
    }
    fn basalt(self) -> Type {
        if self == StType::Bool {
            Type::Bool
        } else {
            Type::I32
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Id(String),
    Int(i64),
    /// A REAL literal, already in Q16.16.
    Real(i64),
    /// A TIME literal in milliseconds.
    Time(i64),
    /// `%IX0.3` and friends: (output?, word?, word index, bit).
    Addr(bool, bool, u32, u32),
    P(&'static str),
    Eof,
}

const PUNCT: &[&str] = &[":=", "<=", ">=", "<>", "..", "(", ")", ";", ":", ",", "+", "-", "*", "/", "=", "<", ">", "."];

type R<T> = Result<T, String>;

fn lex(src: &str) -> R<Vec<(Tok, Pos)>> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let (mut i, mut line, mut col) = (0usize, 1u32, 1u32);
    let err = |line: u32, col: u32, m: &str| -> String { format!("{line}:{col}: {m}") };
    while i < b.len() {
        let c = b[i];
        let pos = Pos { line, col };
        if c == b'\n' {
            i += 1;
            line += 1;
            col = 1;
            continue;
        }
        if c.is_ascii_whitespace() {
            i += 1;
            col += 1;
            continue;
        }
        let start = i;
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'(' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b')') {
                if b[i] == b'\n' {
                    line += 1;
                    col = 0;
                }
                i += 1;
                col += 1;
            }
            i += 2;
            col += 2;
            continue;
        }
        if c == b'%' {
            // %IX0.3  %QW2
            let s: String = src[i + 1..].chars().take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '.').collect();
            let up = s.to_ascii_uppercase();
            let (output, rest) = match up.as_bytes().first() {
                Some(b'I') => (false, &up[1..]),
                Some(b'Q') => (true, &up[1..]),
                _ => return Err(err(line, col, "a direct address starts with %I or %Q")),
            };
            let (word, nums) = match rest.as_bytes().first() {
                Some(b'X') => (false, &rest[1..]),
                Some(b'W') => (true, &rest[1..]),
                _ => return Err(err(line, col, "use %IX, %IW, %QX or %QW")),
            };
            let mut parts = nums.split('.');
            let w: u32 = parts.next().and_then(|p| p.parse().ok()).ok_or_else(|| err(line, col, "bad direct address"))?;
            let bit: u32 = match (word, parts.next()) {
                (true, None) => 0,
                (false, Some(p)) => p.parse().map_err(|_| err(line, col, "bad bit number"))?,
                _ => return Err(err(line, col, "a bit address is %IXw.b, a word address is %IWw")),
            };
            if w >= IMAGE_WORDS || bit > 31 {
                return Err(err(line, col, "direct address is outside the process image"));
            }
            i += 1 + s.len();
            out.push((Tok::Addr(output, word, w, bit), pos));
        } else if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
                i += 1;
            }
            let whole: i64 = src[start..i].replace('_', "").parse().map_err(|_| err(line, col, "bad number"))?;
            if i + 1 < b.len() && b[i] == b'.' && b[i + 1].is_ascii_digit() {
                i += 1;
                let fs = i;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
                // Decimal fraction to 16 binary places, rounded to nearest.
                let digits = &src[fs..i];
                let num: u128 = digits.parse().unwrap();
                let den: u128 = 10u128.pow(digits.len() as u32);
                let frac = ((num << 16) + den / 2) / den;
                let v = (whole << 16) + frac as i64;
                if v > i32::MAX as i64 {
                    return Err(err(line, col, "REAL literal out of range"));
                }
                out.push((Tok::Real(v), pos));
            } else {
                if whole > u32::MAX as i64 {
                    return Err(err(line, col, "number does not fit in 32 bits"));
                }
                out.push((Tok::Int(whole), pos));
            }
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            let word = src[start..i].to_ascii_lowercase();
            if (word == "t" || word == "time") && b.get(i) == Some(&b'#') {
                // T#1m30s500ms
                i += 1;
                let ts = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                let text = src[ts..i].to_ascii_lowercase().replace('_', "");
                let mut ms: i64 = 0;
                let mut num = String::new();
                let mut unit = String::new();
                let flush = |num: &mut String, unit: &mut String, ms: &mut i64| -> R<()> {
                    if num.is_empty() && unit.is_empty() {
                        return Ok(());
                    }
                    let n: i64 = num.parse().map_err(|_| err(line, col, "bad TIME literal"))?;
                    let scale = match unit.as_str() {
                        "ms" => 1,
                        "s" => 1000,
                        "m" => 60_000,
                        "h" => 3_600_000,
                        _ => return Err(err(line, col, "TIME units are ms, s, m, h")),
                    };
                    *ms += n * scale;
                    num.clear();
                    unit.clear();
                    Ok(())
                };
                for ch in text.chars() {
                    if ch.is_ascii_digit() {
                        if !unit.is_empty() {
                            flush(&mut num, &mut unit, &mut ms)?;
                        }
                        num.push(ch);
                    } else {
                        unit.push(ch);
                    }
                }
                flush(&mut num, &mut unit, &mut ms)?;
                if ms > i32::MAX as i64 {
                    return Err(err(line, col, "TIME literal out of range"));
                }
                out.push((Tok::Time(ms), pos));
            } else {
                out.push((Tok::Id(word), pos));
            }
        } else {
            let rest = &src[i..];
            let p = PUNCT.iter().find(|p| rest.starts_with(**p)).ok_or_else(|| err(line, col, "unexpected character"))?;
            i += p.len();
            out.push((Tok::P(p), pos));
        }
        col += (i - start) as u32;
    }
    out.push((Tok::Eof, Pos { line, col }));
    Ok(out)
}

/// How a Structured Text name is stored.
#[derive(Clone, Debug)]
enum Var {
    /// An ordinary variable: a Basalt global of this name.
    Plain(StType),
    /// A direct address: (type, output?, whole word?, word, bit).
    Direct(StType, bool, bool, u32, u32),
    /// A function block instance.
    Block(&'static str),
}

const BLOCKS: &[&str] = &["ton", "tof", "r_trig", "f_trig", "sr", "rs", "ctu"];
const RESERVED: &[&str] = &["fn", "var", "const", "reg", "if", "else", "while", "return", "break", "continue", "true", "false", "as", "mut", "u32", "i32", "u8", "bool", "trace", "halt", "len", "scan", "main"];

struct Lower {
    toks: Vec<(Tok, Pos)>,
    i: usize,
    vars: HashMap<String, Var>,
    items: Vec<Item>,
    temp: u32,
    /// Line of the statement being lowered, for a trap inside a helper.
    line: u32,
}

fn ex(kind: ExprKind, pos: Pos) -> Expr {
    Expr { kind, pos }
}
fn name(n: &str, pos: Pos) -> Expr {
    ex(ExprKind::Name(n.to_string()), pos)
}
fn int(v: i64, pos: Pos) -> Expr {
    if v < 0 {
        ex(ExprKind::Unary(UnOp::Neg, Box::new(ex(ExprKind::Int((-v) as u64), pos))), pos)
    } else {
        ex(ExprKind::Int(v as u64), pos)
    }
}
fn bin(op: BinOp, a: Expr, b: Expr, pos: Pos) -> Expr {
    ex(ExprKind::Binary(op, Box::new(a), Box::new(b)), pos)
}
fn not(a: Expr, pos: Pos) -> Expr {
    ex(ExprKind::Unary(UnOp::LogNot, Box::new(a)), pos)
}
fn cast(a: Expr, t: Type, pos: Pos) -> Expr {
    ex(ExprKind::Cast(Box::new(a), t), pos)
}
fn st(kind: StmtKind, pos: Pos) -> Stmt {
    Stmt { kind, pos }
}
fn assign(target: Expr, value: Expr, pos: Pos) -> Stmt {
    st(StmtKind::Assign(target, value), pos)
}
fn image(output: bool, w: u32, pos: Pos) -> Expr {
    ex(ExprKind::Index(Box::new(name(if output { "__out" } else { "__in" }, pos)), Box::new(int(w as i64, pos))), pos)
}

impl Lower {
    fn peek(&self) -> &Tok {
        &self.toks[self.i].0
    }
    fn pos(&self) -> Pos {
        self.toks[self.i].1
    }
    fn err<T>(&self, msg: &str) -> R<T> {
        let p = self.pos();
        Err(format!("{}:{}: {msg}", p.line, p.col))
    }
    fn is_kw(&self, k: &str) -> bool {
        matches!(self.peek(), Tok::Id(x) if x == k)
    }
    fn eat_kw(&mut self, k: &str) -> bool {
        let hit = self.is_kw(k);
        if hit {
            self.i += 1;
        }
        hit
    }
    fn need_kw(&mut self, k: &str) -> R<()> {
        if self.eat_kw(k) {
            Ok(())
        } else {
            self.err(&format!("expected {}", k.to_ascii_uppercase()))
        }
    }
    fn is(&self, p: &str) -> bool {
        matches!(self.peek(), Tok::P(x) if *x == p)
    }
    fn eat(&mut self, p: &str) -> bool {
        let hit = self.is(p);
        if hit {
            self.i += 1;
        }
        hit
    }
    fn need(&mut self, p: &str) -> R<()> {
        if self.eat(p) {
            Ok(())
        } else {
            self.err(&format!("expected '{p}'"))
        }
    }
    fn ident(&mut self) -> R<String> {
        match self.peek().clone() {
            Tok::Id(s) => {
                self.i += 1;
                Ok(s)
            }
            _ => self.err("expected a name"),
        }
    }
    fn fresh(&mut self, what: &str) -> String {
        self.temp += 1;
        format!("__{what}{}", self.temp)
    }
    fn global(&mut self, n: &str, ty: Type, init: Vec<Expr>, pos: Pos) {
        self.items.push(Item::Global { name: n.to_string(), ty, init, pos });
    }

    fn ty(&mut self) -> R<Result<StType, &'static str>> {
        let n = self.ident()?;
        Ok(match n.as_str() {
            "bool" => Ok(StType::Bool),
            "int" | "dint" => Ok(StType::Int),
            "time" => Ok(StType::Time),
            "real" => Ok(StType::Real),
            other => match BLOCKS.iter().find(|b| **b == other) {
                Some(b) => Err(*b),
                None => {
                    self.i -= 1;
                    return self.err("unknown type");
                }
            },
        })
    }

    fn declarations(&mut self) -> R<()> {
        while !self.eat_kw("end_var") {
            let pos = self.pos();
            // One or more names: `a, b : INT;`
            let mut names = Vec::new();
            loop {
                let p = self.pos();
                let n = self.ident()?;
                if RESERVED.contains(&n.as_str()) || n.starts_with("__") {
                    return Err(format!("{}:{}: '{n}' is a reserved name", p.line, p.col));
                }
                if self.vars.contains_key(&n) || names.contains(&n) {
                    return Err(format!("{}:{}: '{n}' is declared twice", p.line, p.col));
                }
                names.push(n);
                if !self.eat(",") {
                    break;
                }
            }
            let direct = if self.eat_kw("at") {
                match self.peek().clone() {
                    Tok::Addr(o, w, word, bit) => {
                        self.i += 1;
                        Some((o, w, word, bit))
                    }
                    _ => return self.err("expected a direct address such as %IX0.0"),
                }
            } else {
                None
            };
            self.need(":")?;
            let ty = self.ty()?;
            if names.len() > 1 && (direct.is_some() || ty.is_err()) {
                return self.err("declare addressed variables and function blocks one per line");
            }
            let init_at = self.i;
            for n in names {
            self.i = init_at;
            match (ty, direct) {
                (Err(block), None) => {
                    // Per-instance state of the function block.
                    let fields: &[(&str, Type)] = match block {
                        "ton" | "tof" => &[("et", Type::I32), ("q", Type::Bool)],
                        "r_trig" | "f_trig" => &[("q", Type::Bool), ("m", Type::Bool)],
                        "sr" | "rs" => &[("q1", Type::Bool)],
                        _ => &[("cv", Type::I32), ("q", Type::Bool), ("m", Type::Bool)],
                    };
                    for (f, t) in fields {
                        self.global(&format!("{n}__{f}"), t.clone(), vec![], pos);
                    }
                    self.vars.insert(n, Var::Block(block));
                }
                (Err(_), Some(_)) => return self.err("a function block cannot sit at a direct address"),
                (Ok(t), Some((o, w, word, bit))) => {
                    if w != (t != StType::Bool) {
                        return self.err("a bit address holds a BOOL, a word address holds a number");
                    }
                    if self.is(":=") {
                        return self.err("a direct address takes no initial value");
                    }
                    self.vars.insert(n, Var::Direct(t, o, w, word, bit));
                }
                (Ok(t), None) => {
                    let init = if self.eat(":=") {
                        let (e, et) = self.expr()?;
                        if et != t {
                            return self.err(&format!("initial value is {}, variable is {}", et.name(), t.name()));
                        }
                        vec![e]
                    } else {
                        vec![]
                    };
                    self.global(&n, t.basalt(), init, pos);
                    self.vars.insert(n, Var::Plain(t));
                }
            }
            }
            self.need(";")?;
        }
        Ok(())
    }

    // ---- expressions: each returns the Basalt expression and its ST type ----

    fn expr(&mut self) -> R<(Expr, StType)> {
        self.level(0)
    }

    fn level(&mut self, lv: usize) -> R<(Expr, StType)> {
        const LEVELS: &[&[&str]] = &[&["or"], &["xor"], &["and"], &["=", "<>"], &["<", "<=", ">", ">="], &["+", "-"], &["*", "/", "mod"]];
        if lv == LEVELS.len() {
            return self.unary();
        }
        let (mut a, mut at) = self.level(lv + 1)?;
        loop {
            let pos = self.pos();
            let op = match self.peek() {
                Tok::P(p) => LEVELS[lv].iter().find(|o| *o == p).copied(),
                Tok::Id(k) => LEVELS[lv].iter().find(|o| *o == k).copied(),
                _ => None,
            };
            let Some(op) = op else { break };
            self.i += 1;
            let (b, bt) = self.level(lv + 1)?;
            if at != bt {
                return Err(format!("{}:{}: operands are {} and {}", pos.line, pos.col, at.name(), bt.name()));
            }
            let bad = || -> R<(Expr, StType)> { Err(format!("{}:{}: {} does not apply to {}", pos.line, pos.col, op.to_ascii_uppercase(), at.name())) };
            let (e, t) = match op {
                "or" | "and" | "xor" => {
                    if at != StType::Bool {
                        return bad();
                    }
                    let o = match op {
                        "or" => BinOp::LogOr,
                        "and" => BinOp::LogAnd,
                        _ => BinOp::Ne,
                    };
                    (bin(o, a, b, pos), StType::Bool)
                }
                "=" => (bin(BinOp::Eq, a, b, pos), StType::Bool),
                "<>" => (bin(BinOp::Ne, a, b, pos), StType::Bool),
                "<" | "<=" | ">" | ">=" => {
                    if at == StType::Bool {
                        return bad();
                    }
                    let o = match op {
                        "<" => BinOp::Lt,
                        "<=" => BinOp::Le,
                        ">" => BinOp::Gt,
                        _ => BinOp::Ge,
                    };
                    (bin(o, a, b, pos), StType::Bool)
                }
                "+" | "-" => {
                    if at == StType::Bool {
                        return bad();
                    }
                    (bin(if op == "+" { BinOp::Add } else { BinOp::Sub }, a, b, pos), at)
                }
                "*" | "/" => match at {
                    StType::Int => (bin(if op == "*" { BinOp::Mul } else { BinOp::Div }, a, b, pos), at),
                    StType::Real => {
                        let call = if op == "*" {
                            ExprKind::Call("__fmul".into(), vec![a, b])
                        } else {
                            // The helper has no source position: tell it the line to blame.
                            ExprKind::Call("__fdiv".into(), vec![a, b, int(self.line as i64, pos)])
                        };
                        (ex(call, pos), at)
                    }
                    _ => return bad(),
                },
                _ => {
                    if at != StType::Int {
                        return bad();
                    }
                    (bin(BinOp::Rem, a, b, pos), at)
                }
            };
            a = e;
            at = t;
        }
        Ok((a, at))
    }

    fn unary(&mut self) -> R<(Expr, StType)> {
        let pos = self.pos();
        if self.eat_kw("not") {
            let (e, t) = self.unary()?;
            if t != StType::Bool {
                return Err(format!("{}:{}: NOT applies to BOOL", pos.line, pos.col));
            }
            return Ok((not(e, pos), t));
        }
        if self.eat("-") {
            let (e, t) = self.unary()?;
            if t == StType::Bool {
                return Err(format!("{}:{}: - does not apply to BOOL", pos.line, pos.col));
            }
            return Ok((ex(ExprKind::Unary(UnOp::Neg, Box::new(e)), pos), t));
        }
        self.primary()
    }

    fn primary(&mut self) -> R<(Expr, StType)> {
        let pos = self.pos();
        match self.peek().clone() {
            Tok::Int(v) => {
                self.i += 1;
                // Typed i32 here, so that an all-literal comparison is signed.
                Ok((cast(int(v, pos), Type::I32, pos), StType::Int))
            }
            Tok::Real(v) => {
                self.i += 1;
                Ok((cast(int(v, pos), Type::I32, pos), StType::Real))
            }
            Tok::Time(v) => {
                self.i += 1;
                Ok((cast(int(v, pos), Type::I32, pos), StType::Time))
            }
            Tok::P("(") => {
                self.i += 1;
                let r = self.expr()?;
                self.need(")")?;
                Ok(r)
            }
            Tok::Id(n) => {
                self.i += 1;
                match n.as_str() {
                    "true" => return Ok((ex(ExprKind::Bool(true), pos), StType::Bool)),
                    "false" => return Ok((ex(ExprKind::Bool(false), pos), StType::Bool)),
                    "int_to_real" | "real_to_int" => {
                        self.need("(")?;
                        let (e, t) = self.expr()?;
                        self.need(")")?;
                        let (from, to, op) = if n == "int_to_real" { (StType::Int, StType::Real, BinOp::Mul) } else { (StType::Real, StType::Int, BinOp::Div) };
                        if t != from {
                            return Err(format!("{}:{}: {} takes {}", pos.line, pos.col, n.to_ascii_uppercase(), from.name()));
                        }
                        return Ok((bin(op, e, cast(int(65536, pos), Type::I32, pos), pos), to));
                    }
                    _ => {}
                }
                match self.vars.get(&n).cloned() {
                    Some(Var::Plain(t)) => Ok((name(&n, pos), t)),
                    Some(Var::Direct(t, o, word, w, bit)) => {
                        let img = image(o, w, pos);
                        if word {
                            Ok((cast(img, Type::I32, pos), t))
                        } else {
                            let shifted = bin(BinOp::Shr, img, int(bit as i64, pos), pos);
                            let masked = bin(BinOp::And, shifted, int(1, pos), pos);
                            Ok((bin(BinOp::Ne, masked, int(0, pos), pos), t))
                        }
                    }
                    Some(Var::Block(block)) => {
                        self.need(".")?;
                        let field = self.ident()?;
                        let ty = match (block, field.as_str()) {
                            ("ton" | "tof", "q") | ("r_trig" | "f_trig", "q") | ("ctu", "q") | ("sr" | "rs", "q1") => StType::Bool,
                            ("ton" | "tof", "et") => StType::Time,
                            ("ctu", "cv") => StType::Int,
                            _ => return Err(format!("{}:{}: {} has no output {}", pos.line, pos.col, block.to_ascii_uppercase(), field.to_ascii_uppercase())),
                        };
                        Ok((name(&format!("{n}__{field}"), pos), ty))
                    }
                    None => Err(format!("{}:{}: unknown name '{n}'", pos.line, pos.col)),
                }
            }
            _ => self.err("expected an expression"),
        }
    }

    // ---- statements ----

    fn block(&mut self, ends: &[&str]) -> R<Vec<Stmt>> {
        let mut out = Vec::new();
        loop {
            if let Tok::Id(k) = self.peek() {
                if ends.contains(&k.as_str()) {
                    return Ok(out);
                }
            }
            const CLOSERS: &[&str] = &["end_if", "end_case", "end_for", "end_while", "end_program", "elsif", "else", "end_var"];
            let stray = matches!(self.peek(), Tok::Id(k) if CLOSERS.contains(&k.as_str()));
            if *self.peek() == Tok::Eof || stray {
                return self.err(&format!("expected {}", ends[0].to_ascii_uppercase()));
            }
            self.stmt(&mut out)?;
        }
    }

    fn typed(&mut self, want: StType) -> R<Expr> {
        let pos = self.pos();
        let (e, t) = self.expr()?;
        if t != want {
            return Err(format!("{}:{}: expected {}, found {}", pos.line, pos.col, want.name(), t.name()));
        }
        Ok(e)
    }

    fn stmt(&mut self, out: &mut Vec<Stmt>) -> R<()> {
        let pos = self.pos();
        self.line = pos.line;
        if self.eat(";") {
            return Ok(());
        }
        if self.eat_kw("if") {
            let c = self.typed(StType::Bool)?;
            self.need_kw("then")?;
            let then = self.block(&["elsif", "else", "end_if"])?;
            let mut arms = vec![(c, then, pos)];
            let mut els = Vec::new();
            loop {
                let p = self.pos();
                if self.eat_kw("elsif") {
                    self.line = p.line;
                    let c = self.typed(StType::Bool)?;
                    self.need_kw("then")?;
                    let b = self.block(&["elsif", "else", "end_if"])?;
                    arms.push((c, b, p));
                } else if self.eat_kw("else") {
                    els = self.block(&["end_if"])?;
                } else {
                    self.need_kw("end_if")?;
                    break;
                }
            }
            for (c, b, p) in arms.into_iter().rev() {
                els = vec![st(StmtKind::If(c, b, els), p)];
            }
            out.extend(els);
            self.eat(";");
            return Ok(());
        }
        if self.eat_kw("while") {
            let c = self.typed(StType::Bool)?;
            self.need_kw("do")?;
            let body = self.block(&["end_while"])?;
            self.need_kw("end_while")?;
            self.eat(";");
            out.push(st(StmtKind::While(c, body), pos));
            return Ok(());
        }
        if self.eat_kw("exit") {
            self.need(";")?;
            out.push(st(StmtKind::Break, pos));
            return Ok(());
        }
        if self.eat_kw("for") {
            let v = self.ident()?;
            if !matches!(self.vars.get(&v), Some(Var::Plain(StType::Int))) {
                return Err(format!("{}:{}: a FOR counter is an INT variable", pos.line, pos.col));
            }
            self.need(":=")?;
            let from = self.typed(StType::Int)?;
            self.need_kw("to")?;
            let to = self.typed(StType::Int)?;
            let step = if self.eat_kw("by") {
                let neg = self.eat("-");
                match self.peek().clone() {
                    Tok::Int(s) if s != 0 => {
                        self.i += 1;
                        if neg {
                            -s
                        } else {
                            s
                        }
                    }
                    _ => return self.err("BY takes a non-zero integer constant"),
                }
            } else {
                1
            };
            self.need_kw("do")?;
            let mut body = self.block(&["end_for"])?;
            self.need_kw("end_for")?;
            self.eat(";");
            // The limit is evaluated once, as the standard says.
            let limit = self.fresh("for");
            self.global(&limit, Type::I32, vec![], pos);
            out.push(assign(name(&v, pos), from, pos));
            out.push(assign(name(&limit, pos), to, pos));
            let cond = bin(if step > 0 { BinOp::Le } else { BinOp::Ge }, name(&v, pos), name(&limit, pos), pos);
            body.push(assign(name(&v, pos), bin(BinOp::Add, name(&v, pos), cast(int(step, pos), Type::I32, pos), pos), pos));
            out.push(st(StmtKind::While(cond, body), pos));
            return Ok(());
        }
        if self.eat_kw("case") {
            let sel = self.typed(StType::Int)?;
            self.need_kw("of")?;
            let tmp = self.fresh("case");
            self.global(&tmp, Type::I32, vec![], pos);
            out.push(assign(name(&tmp, pos), sel, pos));
            let mut arms: Vec<(Expr, Vec<Stmt>, Pos)> = Vec::new();
            let mut els = Vec::new();
            loop {
                let p = self.pos();
                if self.eat_kw("else") {
                    els = self.block(&["end_case"])?;
                    self.need_kw("end_case")?;
                    break;
                }
                if self.eat_kw("end_case") {
                    break;
                }
                // value, value..value, ... :
                let mut cond: Option<Expr> = None;
                loop {
                    let lo = self.case_label()?;
                    let one = if self.eat("..") {
                        let hi = self.case_label()?;
                        let a = bin(BinOp::Ge, name(&tmp, p), cast(int(lo, p), Type::I32, p), p);
                        let b = bin(BinOp::Le, name(&tmp, p), cast(int(hi, p), Type::I32, p), p);
                        bin(BinOp::LogAnd, a, b, p)
                    } else {
                        bin(BinOp::Eq, name(&tmp, p), cast(int(lo, p), Type::I32, p), p)
                    };
                    cond = Some(match cond {
                        None => one,
                        Some(c) => bin(BinOp::LogOr, c, one, p),
                    });
                    if !self.eat(",") {
                        break;
                    }
                }
                self.need(":")?;
                // The arm runs to the next label, ELSE or END_CASE.
                let mut body = Vec::new();
                while !self.at_case_label() {
                    if *self.peek() == Tok::Eof {
                        return self.err("expected END_CASE");
                    }
                    self.stmt(&mut body)?;
                }
                arms.push((cond.unwrap(), body, p));
            }
            self.eat(";");
            for (c, b, p) in arms.into_iter().rev() {
                els = vec![st(StmtKind::If(c, b, els), p)];
            }
            out.extend(els);
            return Ok(());
        }
        // Assignment or function block call.
        let n = self.ident()?;
        match self.vars.get(&n).cloned() {
            Some(Var::Block(block)) => {
                self.block_call(&n, block, pos, out)?;
            }
            Some(Var::Plain(t)) => {
                self.need(":=")?;
                let v = self.typed(t)?;
                out.push(assign(name(&n, pos), v, pos));
            }
            Some(Var::Direct(t, output, word, w, bit)) => {
                if !output {
                    return Err(format!("{}:{}: '{n}' is an input", pos.line, pos.col));
                }
                self.need(":=")?;
                let v = self.typed(t)?;
                let img = image(true, w, pos);
                let value = if word {
                    cast(v, Type::U32, pos)
                } else {
                    // Clear the bit, then set it from the BOOL.
                    let keep = bin(BinOp::And, img.clone(), ex(ExprKind::Unary(UnOp::Not, Box::new(bin(BinOp::Shl, int(1, pos), int(bit as i64, pos), pos))), pos), pos);
                    bin(BinOp::Or, keep, bin(BinOp::Shl, cast(v, Type::U32, pos), int(bit as i64, pos), pos), pos)
                };
                out.push(assign(img, value, pos));
            }
            None => return Err(format!("{}:{}: unknown name '{n}'", pos.line, pos.col)),
        }
        self.need(";")?;
        Ok(())
    }

    fn case_label(&mut self) -> R<i64> {
        let neg = self.eat("-");
        match self.peek().clone() {
            Tok::Int(v) => {
                self.i += 1;
                Ok(if neg { -v } else { v })
            }
            _ => self.err("a CASE label is an integer constant"),
        }
    }

    /// Does a new CASE arm (or the end of the CASE) start here?
    fn at_case_label(&self) -> bool {
        if self.is_kw("else") || self.is_kw("end_case") {
            return true;
        }
        // An integer, optionally negative, followed by ':' ',' or '..'
        let mut k = self.i;
        if matches!(self.toks[k].0, Tok::P("-")) {
            k += 1;
        }
        matches!(self.toks[k].0, Tok::Int(_)) && matches!(self.toks[k + 1].0, Tok::P(":") | Tok::P(",") | Tok::P(".."))
    }

    /// `inst(IN := x, PT := T#2s);` expanded in place.
    fn block_call(&mut self, inst: &str, block: &'static str, pos: Pos, out: &mut Vec<Stmt>) -> R<()> {
        let params: &[(&str, StType)] = match block {
            "ton" | "tof" => &[("in", StType::Bool), ("pt", StType::Time)],
            "r_trig" | "f_trig" => &[("clk", StType::Bool)],
            "sr" => &[("s1", StType::Bool), ("r", StType::Bool)],
            "rs" => &[("s", StType::Bool), ("r1", StType::Bool)],
            _ => &[("cu", StType::Bool), ("r", StType::Bool), ("pv", StType::Int)],
        };
        let mut args: HashMap<&str, Expr> = HashMap::new();
        self.need("(")?;
        while !self.is(")") {
            let p = self.ident()?;
            let Some((pname, pty)) = params.iter().find(|(n, _)| *n == p) else {
                return self.err(&format!("{} has no input {}", block.to_ascii_uppercase(), p.to_ascii_uppercase()));
            };
            self.need(":=")?;
            let e = self.typed(*pty)?;
            args.insert(pname, e);
            if !self.eat(",") {
                break;
            }
        }
        self.need(")")?;
        // Inputs are evaluated once, into temporaries, in declaration order.
        let mut arg = |me: &mut Lower, n: &str, out: &mut Vec<Stmt>| -> Expr {
            let (_, ty) = params.iter().find(|(p, _)| *p == n).unwrap();
            let tmp = me.fresh("arg");
            me.global(&tmp, ty.basalt(), vec![], pos);
            let default = if *ty == StType::Bool { ex(ExprKind::Bool(false), pos) } else { cast(int(0, pos), Type::I32, pos) };
            let value = args.remove(n).unwrap_or(default);
            out.push(assign(name(&tmp, pos), value, pos));
            name(&tmp, pos)
        };
        let f = |field: &str| name(&format!("{inst}__{field}"), pos);
        let ifs = |c: Expr, t: Vec<Stmt>, e: Vec<Stmt>| st(StmtKind::If(c, t, e), pos);
        let i0 = || cast(int(0, pos), Type::I32, pos);
        match block {
            "ton" | "tof" => {
                let input = arg(self, "in", out);
                let pt = arg(self, "pt", out);
                // Advance the elapsed time by one scan period, stopping at PT.
                let advance = ifs(
                    bin(BinOp::Lt, f("et"), pt.clone(), pos),
                    vec![
                        assign(f("et"), bin(BinOp::Add, f("et"), name("__dt_ms", pos), pos), pos),
                        ifs(bin(BinOp::Gt, f("et"), pt.clone(), pos), vec![assign(f("et"), pt.clone(), pos)], vec![]),
                    ],
                    vec![],
                );
                let reached = bin(BinOp::Ge, f("et"), pt.clone(), pos);
                if block == "ton" {
                    out.push(ifs(
                        input,
                        vec![advance, assign(f("q"), reached, pos)],
                        vec![assign(f("et"), i0(), pos), assign(f("q"), ex(ExprKind::Bool(false), pos), pos)],
                    ));
                } else {
                    out.push(ifs(
                        input,
                        vec![assign(f("q"), ex(ExprKind::Bool(true), pos), pos), assign(f("et"), i0(), pos)],
                        vec![advance, ifs(reached, vec![assign(f("q"), ex(ExprKind::Bool(false), pos), pos)], vec![])],
                    ));
                }
            }
            "r_trig" | "f_trig" => {
                let clk = arg(self, "clk", out);
                let edge = if block == "r_trig" {
                    bin(BinOp::LogAnd, clk.clone(), not(f("m"), pos), pos)
                } else {
                    bin(BinOp::LogAnd, not(clk.clone(), pos), f("m"), pos)
                };
                out.push(assign(f("q"), edge, pos));
                out.push(assign(f("m"), clk, pos));
            }
            "sr" => {
                let s1 = arg(self, "s1", out);
                let r = arg(self, "r", out);
                let hold = bin(BinOp::LogAnd, not(r, pos), f("q1"), pos);
                out.push(assign(f("q1"), bin(BinOp::LogOr, s1, hold, pos), pos));
            }
            "rs" => {
                let s = arg(self, "s", out);
                let r1 = arg(self, "r1", out);
                let set = bin(BinOp::LogOr, s, f("q1"), pos);
                out.push(assign(f("q1"), bin(BinOp::LogAnd, not(r1, pos), set, pos), pos));
            }
            _ => {
                let cu = arg(self, "cu", out);
                let r = arg(self, "r", out);
                let pv = arg(self, "pv", out);
                let rising = bin(BinOp::LogAnd, cu.clone(), not(f("m"), pos), pos);
                let room = bin(BinOp::Lt, f("cv"), cast(int(i32::MAX as i64, pos), Type::I32, pos), pos);
                out.push(ifs(
                    r,
                    vec![assign(f("cv"), i0(), pos)],
                    vec![ifs(bin(BinOp::LogAnd, rising, room, pos), vec![assign(f("cv"), bin(BinOp::Add, f("cv"), cast(int(1, pos), Type::I32, pos), pos), pos)], vec![])],
                ));
                out.push(assign(f("m"), cu, pos));
                out.push(assign(f("q"), bin(BinOp::Ge, f("cv"), pv, pos), pos));
            }
        }
        Ok(())
    }
}

/// Fixed-point helpers, written in Basalt. `REAL` has 16 fractional bits.
const RUNTIME: &str = "
fn __fmul(a: i32, b: i32) -> i32 {
    var neg: bool = (a < 0) != (b < 0);
    var x: u32 = a as u32;
    if a < 0 { x = 0 - x; }
    var y: u32 = b as u32;
    if b < 0 { y = 0 - y; }
    var xh: u32 = x >> 16;
    var xl: u32 = x & 0xFFFF;
    var yh: u32 = y >> 16;
    var yl: u32 = y & 0xFFFF;
    var r: u32 = ((xh * yh) << 16) + xh * yl + xl * yh + ((xl * yl) >> 16);
    if neg { r = 0 - r; }
    return r as i32;
}
fn __fdiv(a: i32, b: i32, line: u32) -> i32 {
    if b == 0 { halt((2 << 12) | line); }
    var neg: bool = (a < 0) != (b < 0);
    var x: u32 = a as u32;
    if a < 0 { x = 0 - x; }
    var y: u32 = b as u32;
    if b < 0 { y = 0 - y; }
    var q: u32 = x / y;
    var r: u32 = x % y;
    var res: u32 = q << 16;
    var i: u32 = 0;
    while i < 16 {
        r = r << 1;
        if r >= y { r = r - y; res = res | (1 << (15 - i)); }
        i = i + 1;
    }
    if neg { res = 0 - res; }
    return res as i32;
}
";

fn zero_pos_expr(e: &mut Expr) {
    e.pos = Pos::default();
    match &mut e.kind {
        ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) => {
            zero_pos_expr(a);
            zero_pos_expr(b);
        }
        ExprKind::Range(a, b, c) => {
            zero_pos_expr(a);
            zero_pos_expr(b);
            zero_pos_expr(c);
        }
        ExprKind::Unary(_, a) | ExprKind::Cast(a, _) => zero_pos_expr(a),
        ExprKind::Call(_, args) => args.iter_mut().for_each(zero_pos_expr),
        _ => {}
    }
}

fn zero_pos(stmts: &mut [Stmt]) {
    for s in stmts {
        s.pos = Pos::default();
        match &mut s.kind {
            StmtKind::Var(_, _, Some(e)) | StmtKind::Return(Some(e)) | StmtKind::Expr(e) => zero_pos_expr(e),
            StmtKind::Assign(a, b) => {
                zero_pos_expr(a);
                zero_pos_expr(b);
            }
            StmtKind::If(c, t, e) => {
                zero_pos_expr(c);
                zero_pos(t);
                zero_pos(e);
            }
            StmtKind::While(c, b) => {
                zero_pos_expr(c);
                zero_pos(b);
            }
            _ => {}
        }
    }
}

/// Remove source positions from every function body, so that helper code
/// does not appear in a source map.
pub fn strip_positions(items: &mut [Item]) {
    for item in items {
        if let Item::Func(f) = item {
            f.pos = Pos::default();
            zero_pos(&mut f.body);
        }
    }
}

/// The result of lowering: a Basalt program with a `scan` function, and the
/// name of the Structured Text program.
pub struct Lowered {
    pub name: String,
    pub program: Program,
}

/// Parse Structured Text and lower it to Basalt.
///
/// The program gets the globals `__in` and `__out` (the process images),
/// `__dt_ms` (the scan period in milliseconds, initially `dt_ms`) and one
/// global per variable, and a function `scan()` holding the body.
pub fn lower(src: &str, dt_ms: u32) -> Result<Lowered, String> {
    let toks = lex(src)?;
    let mut l = Lower { toks, i: 0, vars: HashMap::new(), items: Vec::new(), temp: 0, line: 0 };
    let zero = Pos::default();
    l.global("__in", Type::Array(Box::new(Type::U32), IMAGE_WORDS), vec![], zero);
    l.global("__out", Type::Array(Box::new(Type::U32), IMAGE_WORDS), vec![], zero);
    l.global("__dt_ms", Type::I32, vec![int(dt_ms as i64, zero)], zero);
    l.need_kw("program")?;
    let pname = l.ident()?;
    while l.eat_kw("var") {
        l.declarations()?;
    }
    let body = l.block(&["end_program"])?;
    l.need_kw("end_program")?;
    if *l.peek() != Tok::Eof {
        return l.err("text after END_PROGRAM");
    }
    let mut program = crate::parse::parse(RUNTIME).expect("the runtime helpers parse");
    // Helper code is not part of the control program's source map.
    strip_positions(&mut program.items);
    program.items.extend(l.items);
    program.items.push(Item::Func(Func { name: "scan".into(), params: vec![], ret: Type::Unit, body, pos: zero }));
    Ok(Lowered { name: pname, program })
}
