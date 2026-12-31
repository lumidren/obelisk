//! Lexer and recursive-descent parser for Basalt.

use crate::ast::*;

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Int(u64),
    Id(String),
    /// Punctuation or operator.
    P(&'static str),
    Eof,
}

const PUNCT: &[&str] = &[
    "&&", "||", "==", "!=", "<=", ">=", "<<", ">>", "->", "..", "(", ")", "{", "}", "[", "]", ",",
    ";", ":", "=", "+", "-", "*", "/", "%", "&", "|", "^", "~", "!", "<", ">", "@",
];

pub const KEYWORDS: &[&str] = &[
    "fn", "var", "const", "reg", "if", "else", "while", "return", "break", "continue", "true",
    "false", "as", "mut", "u32", "i32", "u8", "bool",
];

fn lex(src: &str) -> Result<Vec<(Tok, Pos)>, String> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let (mut i, mut line, mut col) = (0usize, 1u32, 1u32);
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
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let start = i;
        if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            let text: String = src[start..i].chars().filter(|&ch| ch != '_').collect();
            let v = if let Some(h) = text.strip_prefix("0x") {
                u64::from_str_radix(h, 16)
            } else if let Some(bn) = text.strip_prefix("0b") {
                u64::from_str_radix(bn, 2)
            } else {
                text.parse::<u64>()
            }
            .map_err(|_| format!("{}:{}: bad number '{}'", line, col, &src[start..i]))?;
            if v > u32::MAX as u64 {
                return Err(format!("{line}:{col}: number {v} does not fit in 32 bits"));
            }
            out.push((Tok::Int(v), pos));
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            out.push((Tok::Id(src[start..i].to_string()), pos));
        } else if c == b'\'' {
            // 'c' or '\n'
            let (v, len) = match (b.get(i + 1), b.get(i + 2), b.get(i + 3)) {
                (Some(b'\\'), Some(e), Some(b'\'')) => {
                    let v = match e {
                        b'n' => 10,
                        b'r' => 13,
                        b't' => 9,
                        b'0' => 0,
                        b'\\' => 92,
                        b'\'' => 39,
                        _ => return Err(format!("{line}:{col}: bad character escape")),
                    };
                    (v, 4)
                }
                (Some(ch), Some(b'\''), _) => (*ch as u64, 3),
                _ => return Err(format!("{line}:{col}: bad character literal")),
            };
            i += len;
            out.push((Tok::Int(v), pos));
        } else {
            let rest = &src[i..];
            let p = PUNCT
                .iter()
                .find(|p| rest.starts_with(**p))
                .ok_or_else(|| format!("{line}:{col}: unexpected character '{}'", c as char))?;
            i += p.len();
            out.push((Tok::P(p), pos));
        }
        col += (i - start) as u32;
    }
    out.push((Tok::Eof, Pos { line, col }));
    Ok(out)
}

struct Parser {
    toks: Vec<(Tok, Pos)>,
    i: usize,
}

type R<T> = Result<T, String>;

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.i].0
    }
    fn pos(&self) -> Pos {
        self.toks[self.i].1
    }
    fn err<T>(&self, msg: &str) -> R<T> {
        let p = self.pos();
        let found = match self.peek() {
            Tok::Int(v) => format!("number {v}"),
            Tok::Id(s) => format!("'{s}'"),
            Tok::P(p) => format!("'{p}'"),
            Tok::Eof => "end of file".into(),
        };
        Err(format!("{}:{}: {msg}, found {found}", p.line, p.col))
    }
    fn is(&self, p: &str) -> bool {
        matches!(self.peek(), Tok::P(x) if *x == p)
    }
    fn is_kw(&self, k: &str) -> bool {
        matches!(self.peek(), Tok::Id(x) if x == k)
    }
    fn eat(&mut self, p: &str) -> bool {
        let hit = self.is(p);
        if hit {
            self.i += 1;
        }
        hit
    }
    fn eat_kw(&mut self, k: &str) -> bool {
        let hit = self.is_kw(k);
        if hit {
            self.i += 1;
        }
        hit
    }
    fn expect(&mut self, p: &str) -> R<()> {
        if self.eat(p) {
            Ok(())
        } else {
            self.err(&format!("expected '{p}'"))
        }
    }
    fn ident(&mut self) -> R<String> {
        match self.peek().clone() {
            Tok::Id(s) if !KEYWORDS.contains(&s.as_str()) => {
                self.i += 1;
                Ok(s)
            }
            _ => self.err("expected a name"),
        }
    }

    fn ty(&mut self) -> R<Type> {
        if self.eat("&") {
            let mutable = self.eat_kw("mut");
            self.expect("[")?;
            let elem = self.ty()?;
            self.expect("]")?;
            if !elem.is_scalar() {
                return self.err("a slice holds scalars");
            }
            return Ok(Type::Slice(Box::new(elem), mutable));
        }
        if self.eat("[") {
            let elem = self.ty()?;
            self.expect(";")?;
            let n = match self.peek().clone() {
                Tok::Int(v) if v > 0 => {
                    self.i += 1;
                    v as u32
                }
                _ => return self.err("expected a positive array length"),
            };
            self.expect("]")?;
            if !elem.is_scalar() {
                return self.err("arrays hold scalars");
            }
            return Ok(Type::Array(Box::new(elem), n));
        }
        for (k, t) in [("u32", Type::U32), ("i32", Type::I32), ("u8", Type::U8), ("bool", Type::Bool)] {
            if self.eat_kw(k) {
                return Ok(t);
            }
        }
        self.err("expected a type")
    }

    fn program(&mut self) -> R<Program> {
        let mut items = Vec::new();
        while *self.peek() != Tok::Eof {
            let pos = self.pos();
            if self.eat_kw("const") {
                let name = self.ident()?;
                self.expect(":")?;
                let ty = self.ty()?;
                self.expect("=")?;
                let value = self.expr()?;
                self.expect(";")?;
                items.push(Item::Const { name, ty, value, pos });
            } else if self.eat_kw("var") {
                let name = self.ident()?;
                self.expect(":")?;
                let ty = self.ty()?;
                let mut init = Vec::new();
                if self.eat("=") {
                    if self.eat("[") {
                        while !self.is("]") {
                            init.push(self.expr()?);
                            if !self.eat(",") {
                                break;
                            }
                        }
                        self.expect("]")?;
                    } else {
                        init.push(self.expr()?);
                    }
                }
                self.expect(";")?;
                items.push(Item::Global { name, ty, init, pos });
            } else if self.eat_kw("reg") {
                let name = self.ident()?;
                self.expect(":")?;
                if !self.eat_kw("u32") {
                    return self.err("a device register is u32");
                }
                self.expect("@")?;
                let addr = self.expr()?;
                self.expect(";")?;
                items.push(Item::Reg { name, addr, pos });
            } else if self.is_kw("fn") || self.is_kw("extern") {
                let external = self.eat_kw("extern");
                if !self.eat_kw("fn") {
                    return self.err("expected 'fn' after 'extern'");
                }
                let name = self.ident()?;
                self.expect("(")?;
                let mut params = Vec::new();
                while !self.is(")") {
                    let pname = self.ident()?;
                    self.expect(":")?;
                    let ty = self.ty()?;
                    params.push(Param { name: pname, ty });
                    if !self.eat(",") {
                        break;
                    }
                }
                self.expect(")")?;
                let ret = if self.eat("->") { self.ty()? } else { Type::Unit };
                if external {
                    self.expect(";")?;
                    items.push(Item::Extern { name, params, ret, pos });
                    continue;
                }
                let body = self.block()?;
                items.push(Item::Func(Func { name, params, ret, body, pos }));
            } else {
                return self.err("expected 'fn', 'var', 'const' or 'reg'");
            }
        }
        Ok(Program { items })
    }

    fn block(&mut self) -> R<Vec<Stmt>> {
        self.expect("{")?;
        let mut v = Vec::new();
        while !self.eat("}") {
            v.push(self.stmt()?);
        }
        Ok(v)
    }

    fn stmt(&mut self) -> R<Stmt> {
        let pos = self.pos();
        let kind = if self.eat_kw("var") {
            let name = self.ident()?;
            self.expect(":")?;
            let ty = self.ty()?;
            let init = if self.eat("=") { Some(self.expr()?) } else { None };
            self.expect(";")?;
            StmtKind::Var(name, ty, init)
        } else if self.eat_kw("if") {
            return self.if_stmt(pos);
        } else if self.eat_kw("while") {
            let c = self.expr()?;
            let body = self.block()?;
            StmtKind::While(c, body)
        } else if self.eat_kw("return") {
            let e = if self.is(";") { None } else { Some(self.expr()?) };
            self.expect(";")?;
            StmtKind::Return(e)
        } else if self.eat_kw("break") {
            self.expect(";")?;
            StmtKind::Break
        } else if self.eat_kw("continue") {
            self.expect(";")?;
            StmtKind::Continue
        } else {
            let e = self.expr()?;
            if self.eat("=") {
                let rhs = self.expr()?;
                self.expect(";")?;
                StmtKind::Assign(e, rhs)
            } else {
                self.expect(";")?;
                StmtKind::Expr(e)
            }
        };
        Ok(Stmt { kind, pos })
    }

    fn if_stmt(&mut self, pos: Pos) -> R<Stmt> {
        let c = self.expr()?;
        let then = self.block()?;
        let els = if self.eat_kw("else") {
            if self.is_kw("if") {
                let p = self.pos();
                self.i += 1;
                vec![self.if_stmt(p)?]
            } else {
                self.block()?
            }
        } else {
            Vec::new()
        };
        Ok(Stmt { kind: StmtKind::If(c, then, els), pos })
    }

    fn expr(&mut self) -> R<Expr> {
        self.binary(0)
    }

    fn binary(&mut self, level: usize) -> R<Expr> {
        // Lowest precedence first. Comparisons do not chain.
        const LEVELS: &[&[(&str, BinOp)]] = &[
            &[("||", BinOp::LogOr)],
            &[("&&", BinOp::LogAnd)],
            &[("==", BinOp::Eq), ("!=", BinOp::Ne), ("<=", BinOp::Le), (">=", BinOp::Ge), ("<", BinOp::Lt), (">", BinOp::Gt)],
            &[("|", BinOp::Or)],
            &[("^", BinOp::Xor)],
            &[("&", BinOp::And)],
            &[("<<", BinOp::Shl), (">>", BinOp::Shr)],
            &[("+", BinOp::Add), ("-", BinOp::Sub)],
            &[("*", BinOp::Mul), ("/", BinOp::Div), ("%", BinOp::Rem)],
        ];
        if level == LEVELS.len() {
            return self.cast();
        }
        let mut lhs = self.binary(level + 1)?;
        loop {
            let pos = self.pos();
            let op = match self.peek() {
                Tok::P(p) => LEVELS[level].iter().find(|(s, _)| s == p).map(|(_, o)| *o),
                _ => None,
            };
            let Some(op) = op else { break };
            self.i += 1;
            let rhs = self.binary(level + 1)?;
            lhs = Expr { kind: ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)), pos };
            if level == 2 {
                break; // a < b < c is not allowed
            }
        }
        Ok(lhs)
    }

    fn cast(&mut self) -> R<Expr> {
        let mut e = self.unary()?;
        while self.is_kw("as") {
            let pos = self.pos();
            self.i += 1;
            let t = self.ty()?;
            e = Expr { kind: ExprKind::Cast(Box::new(e), t), pos };
        }
        Ok(e)
    }

    fn unary(&mut self) -> R<Expr> {
        let pos = self.pos();
        for (p, op) in [("-", UnOp::Neg), ("~", UnOp::Not), ("!", UnOp::LogNot)] {
            if self.eat(p) {
                let e = self.unary()?;
                return Ok(Expr { kind: ExprKind::Unary(op, Box::new(e)), pos });
            }
        }
        self.postfix()
    }

    fn postfix(&mut self) -> R<Expr> {
        let pos = self.pos();
        let mut e = match self.peek().clone() {
            Tok::Int(v) => {
                self.i += 1;
                Expr { kind: ExprKind::Int(v), pos }
            }
            Tok::P("(") => {
                self.i += 1;
                let e = self.expr()?;
                self.expect(")")?;
                e
            }
            Tok::Id(s) if s == "true" || s == "false" => {
                self.i += 1;
                Expr { kind: ExprKind::Bool(s == "true"), pos }
            }
            Tok::Id(_) => {
                let name = self.ident()?;
                if self.eat("(") {
                    let mut args = Vec::new();
                    while !self.is(")") {
                        args.push(self.expr()?);
                        if !self.eat(",") {
                            break;
                        }
                    }
                    self.expect(")")?;
                    Expr { kind: ExprKind::Call(name, args), pos }
                } else {
                    Expr { kind: ExprKind::Name(name), pos }
                }
            }
            _ => return self.err("expected an expression"),
        };
        while self.is("[") {
            let pos = self.pos();
            self.i += 1;
            let idx = self.expr()?;
            if self.eat("..") {
                let hi = self.expr()?;
                self.expect("]")?;
                e = Expr { kind: ExprKind::Range(Box::new(e), Box::new(idx), Box::new(hi)), pos };
            } else {
                self.expect("]")?;
                e = Expr { kind: ExprKind::Index(Box::new(e), Box::new(idx)), pos };
            }
        }
        Ok(e)
    }
}

/// Parse a Basalt source file.
pub fn parse(src: &str) -> Result<Program, String> {
    let toks = lex(src)?;
    let mut p = Parser { toks, i: 0 };
    p.program()
}
