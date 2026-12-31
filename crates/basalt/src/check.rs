//! The type checker. It turns the syntax tree into a typed tree in which
//! every name is resolved, every literal has a type and every array access
//! knows where its array lives and how long it is.
//!
//! The rules, all of them:
//!
//! * No implicit conversions. Both sides of an operator have the same type;
//!   an expression made only of integer literals (`5`, `-5`, `~0`, `1 << 3`)
//!   takes the type of the other side, or of the place it is assigned to
//!   (`u32` if there is none). `as` converts between integer types and from `bool` to integers;
//!   its operand is typed without regard to the target.
//! * Arithmetic wraps. `u8` arithmetic wraps at 8 bits.
//! * `/` and `%` by zero trap. Every array index is checked and traps when
//!   out of range. A shift uses the low five bits of its amount.
//! * Every variable starts at zero unless it is given a value.
//! * Arrays are passed to functions as slices (`&[T]`, `&mut [T]`). A slice
//!   exists only as a parameter, so it cannot outlive the array it views.
//! * A function with a return type must return on every path.
//!
//! Raw memory, CSRs and kernel calls are outside those rules. The functions
//! that reach them exist only at a [`Level`] chosen when compiling:
//!
//! | Function | Level | Meaning |
//! |---|---|---|
//! | `ecall(n, a, b, c) -> u32` | task | environment call: `n` in a7, arguments in a0 to a2, result from a0 |
//! | `addr_of(array) -> u32` | task | address of an array or slice, as a number |
//! | `csr_read(N) -> u32`, `csr_write(N, v)` | machine | CSR number `N`, a constant |
//! | `load32(a)`, `load8(a)`, `store32(a, v)`, `store8(a, v)` | machine | memory at an address |
//! | `fence_i()`, `wfi()`, `jump(a)` | machine | the instructions; `jump` does not return |
//! | `extern fn f(...);` | machine | a function written in assembly, label `f_f` |

use crate::ast::*;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct TExpr {
    pub kind: TE,
    pub ty: Type,
    pub pos: Pos,
}

/// Where an array is and how long it is.
#[derive(Clone, Debug)]
pub enum Base {
    /// A local array at this frame offset.
    Local { off: u32, len: u32 },
    Global { label: String, len: u32 },
    /// A slice parameter: pointer and length in two frame slots.
    Slice { ptr_off: u32, len_off: u32 },
}

#[derive(Clone, Debug)]
pub enum TE {
    Const(u32),
    Local(u32),
    Global(String),
    Reg(u32),
    Index { base: Base, idx: Box<TExpr> },
    Len(Base),
    Unary(UnOp, Box<TExpr>),
    Binary(BinOp, Box<TExpr>, Box<TExpr>),
    Cast(Box<TExpr>),
    Call(String, Vec<TArg>),
    /// `trace(x)`: write a value to the trace register.
    Trace(Box<TExpr>),
    /// `halt(code)`: stop the machine.
    Halt(Box<TExpr>),
    AddrOf(Base),
    Special(Special, Vec<TExpr>),
}

/// How much of the machine a program may reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// The safe language only.
    Plain,
    /// Adds kernel calls.
    Task,
    /// Adds CSRs, raw memory and assembly functions. For the boot ROM and the kernel.
    Machine,
}

/// The functions that compile to particular instructions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    Ecall,
    CsrRead(u32),
    CsrWrite(u32),
    Load32,
    Load8,
    Store32,
    Store8,
    FenceI,
    Wfi,
    Jump,
}

/// Name, level, number of arguments, whether it returns a u32.
const SPECIALS: &[(&str, Level, usize, bool)] = &[
    ("addr_of", Level::Task, 1, true),
    ("ecall", Level::Task, 4, true),
    ("csr_read", Level::Machine, 1, true),
    ("csr_write", Level::Machine, 2, false),
    ("load32", Level::Machine, 1, true),
    ("load8", Level::Machine, 1, true),
    ("store32", Level::Machine, 2, false),
    ("store8", Level::Machine, 2, false),
    ("fence_i", Level::Machine, 0, false),
    ("wfi", Level::Machine, 0, false),
    ("jump", Level::Machine, 1, false),
];

#[derive(Clone, Debug)]
pub enum TArg {
    Value(TExpr),
    /// A view of `base[lo..hi]`; the whole array when the bounds are absent.
    Slice { base: Base, range: Option<(TExpr, TExpr)>, elem: Type },
}

#[derive(Clone, Debug)]
pub enum Place {
    Local(u32),
    Global(String),
    Reg(u32),
    Elem { base: Base, idx: TExpr, elem: Type },
}

#[derive(Clone, Debug)]
pub struct TStmt {
    pub kind: TS,
    pub pos: Pos,
}

#[derive(Clone, Debug)]
pub enum TS {
    Store(Place, TExpr),
    /// Clear `size` bytes of the frame at `off` (a local array coming into scope).
    Zero { off: u32, size: u32 },
    If(TExpr, Vec<TStmt>, Vec<TStmt>),
    While(TExpr, Vec<TStmt>),
    Return(Option<TExpr>),
    Break,
    Continue,
    Expr(TExpr),
}

#[derive(Clone, Debug)]
pub struct TFunc {
    pub name: String,
    pub params: Vec<Type>,
    /// Frame offset of each parameter (a slice takes two consecutive slots).
    pub param_offs: Vec<u32>,
    pub ret: Type,
    /// Bytes of locals below the saved registers.
    pub locals: u32,
    pub body: Vec<TStmt>,
    pub pos: Pos,
}

#[derive(Clone, Debug)]
pub struct TGlobal {
    pub name: String,
    pub ty: Type,
    /// One value per element (or one for a scalar), zero if not given.
    pub init: Vec<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct TProgram {
    pub funcs: Vec<TFunc>,
    pub globals: Vec<TGlobal>,
}

#[derive(Clone)]
enum Sym {
    Local { off: u32, ty: Type },
    /// A slice parameter.
    SliceParam { ptr_off: u32, len_off: u32, elem: Type, mutable: bool },
    Global { ty: Type },
    Const { value: u32, ty: Type },
    Reg { addr: u32 },
}

struct Sig {
    params: Vec<Type>,
    ret: Type,
}

struct Checker {
    globals: HashMap<String, Sym>,
    funcs: HashMap<String, Sig>,
    scopes: Vec<HashMap<String, Sym>>,
    next_off: u32,
    max_off: u32,
    ret: Type,
    loops: u32,
    level: Level,
}

type R<T> = Result<T, String>;

fn err<T>(pos: Pos, msg: String) -> R<T> {
    Err(format!("{}:{}: {msg}", pos.line, pos.col))
}

fn fits(v: u64, ty: &Type) -> bool {
    match ty {
        Type::U8 => v <= 0xFF,
        Type::U32 | Type::I32 => v <= 0xFFFF_FFFF,
        _ => false,
    }
}

/// Wrap a value to the width of its type.
pub fn wrap(v: u32, ty: &Type) -> u32 {
    match ty {
        Type::U8 => v & 0xFF,
        Type::Bool => (v != 0) as u32,
        _ => v,
    }
}

impl Checker {
    fn lookup(&self, name: &str) -> Option<&Sym> {
        self.scopes.iter().rev().find_map(|s| s.get(name)).or_else(|| self.globals.get(name))
    }

    fn alloc(&mut self, bytes: u32) -> u32 {
        self.next_off += (bytes + 3) & !3;
        self.max_off = self.max_off.max(self.next_off);
        self.next_off
    }

    fn base_of(&self, e: &Expr) -> R<(Base, Type, bool)> {
        let ExprKind::Name(name) = &e.kind else {
            return err(e.pos, "only a named array or slice can be indexed or passed".into());
        };
        match self.lookup(name) {
            Some(Sym::Local { off, ty: Type::Array(t, n) }) => {
                Ok((Base::Local { off: *off, len: *n }, (**t).clone(), true))
            }
            Some(Sym::Global { ty: Type::Array(t, n) }) => {
                Ok((Base::Global { label: name.clone(), len: *n }, (**t).clone(), true))
            }
            Some(Sym::SliceParam { ptr_off, len_off, elem, mutable }) => {
                Ok((Base::Slice { ptr_off: *ptr_off, len_off: *len_off }, elem.clone(), *mutable))
            }
            Some(_) => err(e.pos, format!("'{name}' is not an array")),
            None => err(e.pos, format!("unknown name '{name}'")),
        }
    }

    /// Check an expression. `want` guides the type of integer literals.
    fn expr(&mut self, e: &Expr, want: Option<&Type>) -> R<TExpr> {
        let pos = e.pos;
        let mk = |kind, ty| Ok(TExpr { kind, ty, pos });
        match &e.kind {
            ExprKind::Int(v) => {
                let ty = match want {
                    Some(t) if t.is_int() => t.clone(),
                    _ => Type::U32,
                };
                if !fits(*v, &ty) {
                    return err(pos, format!("{v} does not fit in {}", ty.name()));
                }
                mk(TE::Const(*v as u32), ty)
            }
            ExprKind::Bool(b) => mk(TE::Const(*b as u32), Type::Bool),
            ExprKind::Name(name) => match self.lookup(name).cloned() {
                Some(Sym::Local { off, ty }) if ty.is_scalar() => mk(TE::Local(off), ty),
                Some(Sym::Global { ty }) if ty.is_scalar() => mk(TE::Global(name.clone()), ty),
                Some(Sym::Const { value, ty }) => mk(TE::Const(value), ty),
                Some(Sym::Reg { addr }) => mk(TE::Reg(addr), Type::U32),
                Some(_) => err(pos, format!("'{name}' is an array; index it or pass it to a function")),
                None => err(pos, format!("unknown name '{name}'")),
            },
            ExprKind::Index(base, idx) => {
                let (b, elem, _) = self.base_of(base)?;
                let i = self.expr(idx, Some(&Type::U32))?;
                if i.ty != Type::U32 {
                    return err(idx.pos, format!("an index is u32, not {}", i.ty.name()));
                }
                mk(TE::Index { base: b, idx: Box::new(i) }, elem)
            }
            ExprKind::Range(..) => err(pos, "a range can only be passed to a function".into()),
            ExprKind::Unary(op, inner) => {
                let x = self.expr(inner, want)?;
                match op {
                    UnOp::LogNot if x.ty == Type::Bool => {}
                    UnOp::Neg | UnOp::Not if x.ty.is_int() => {}
                    _ => return err(pos, format!("operator does not apply to {}", x.ty.name())),
                }
                let ty = x.ty.clone();
                mk(TE::Unary(*op, Box::new(x)), ty)
            }
            ExprKind::Binary(op, l, r) => {
                use BinOp::*;
                if matches!(op, LogAnd | LogOr) {
                    let (a, b) = (self.expr(l, None)?, self.expr(r, None)?);
                    if a.ty != Type::Bool || b.ty != Type::Bool {
                        return err(pos, "&& and || take bool operands".into());
                    }
                    return mk(TE::Binary(*op, Box::new(a), Box::new(b)), Type::Bool);
                }
                if matches!(op, Shl | Shr) {
                    let a = self.expr(l, want)?;
                    let b = self.expr(r, Some(&Type::U32))?;
                    if !a.ty.is_int() || b.ty != Type::U32 {
                        return err(pos, "a shift takes an integer and a u32 amount".into());
                    }
                    let ty = a.ty.clone();
                    return mk(TE::Binary(*op, Box::new(a), Box::new(b)), ty);
                }
                let compare = matches!(op, Eq | Ne | Lt | Le | Gt | Ge);
                let hint = if compare { None } else { want };
                // A constant expression takes its type from the other side.
                let (a, b) = if is_literal(l) && !is_literal(r) {
                    let b = self.expr(r, hint)?;
                    let a = self.expr(l, Some(&b.ty))?;
                    (a, b)
                } else {
                    let a = self.expr(l, hint)?;
                    let b = self.expr(r, Some(&a.ty))?;
                    (a, b)
                };
                if a.ty != b.ty {
                    return err(pos, format!("operands are {} and {}", a.ty.name(), b.ty.name()));
                }
                let ok = if matches!(op, Eq | Ne) { a.ty.is_scalar() } else { a.ty.is_int() };
                if !ok {
                    return err(pos, format!("operator does not apply to {}", a.ty.name()));
                }
                let ty = if compare { Type::Bool } else { a.ty.clone() };
                mk(TE::Binary(*op, Box::new(a), Box::new(b)), ty)
            }
            ExprKind::Cast(inner, to) => {
                // The operand is typed on its own: a literal under a cast is u32.
                let x = self.expr(inner, None)?;
                if !to.is_int() || !x.ty.is_scalar() {
                    return err(pos, format!("cannot cast {} to {}", x.ty.name(), to.name()));
                }
                mk(TE::Cast(Box::new(x)), to.clone())
            }
            ExprKind::Call(name, args) => self.call(name, args, pos),
        }
    }

    fn call(&mut self, name: &str, args: &[Expr], pos: Pos) -> R<TExpr> {
        let mk = |kind, ty| Ok(TExpr { kind, ty, pos });
        let one = |args: &[Expr]| -> R<()> {
            if args.len() == 1 {
                Ok(())
            } else {
                err(pos, format!("{name} takes one argument"))
            }
        };
        match name {
            "trace" | "halt" => {
                one(args)?;
                let x = self.expr(&args[0], Some(&Type::U32))?;
                if x.ty != Type::U32 {
                    return err(pos, format!("{name} takes a u32"));
                }
                let kind = if name == "trace" { TE::Trace(Box::new(x)) } else { TE::Halt(Box::new(x)) };
                return mk(kind, Type::Unit);
            }
            "len" => {
                one(args)?;
                let (b, _, _) = self.base_of(&args[0])?;
                return mk(TE::Len(b), Type::U32);
            }
            _ => {}
        }
        if let Some(&(_, level, argc, value)) = SPECIALS.iter().find(|s| s.0 == name) {
            if self.level >= level {
                if args.len() != argc {
                    return err(pos, format!("{name} takes {argc} argument(s)"));
                }
                return self.special(name, args, value, pos);
            }
            if !self.funcs.contains_key(name) {
                return err(pos, format!("'{name}' is not available at this level"));
            }
        }
        let Some(sig) = self.funcs.get(name) else {
            return err(pos, format!("unknown function '{name}'"));
        };
        let (params, ret) = (sig.params.clone(), sig.ret.clone());
        if params.len() != args.len() {
            return err(pos, format!("'{name}' takes {} argument(s), got {}", params.len(), args.len()));
        }
        let mut out = Vec::new();
        for (p, a) in params.iter().zip(args) {
            match p {
                Type::Slice(elem, mutable) => {
                    let (src, range) = match &a.kind {
                        ExprKind::Range(b, lo, hi) => (b.as_ref(), Some((lo.as_ref(), hi.as_ref()))),
                        _ => (a, None),
                    };
                    let (base, have, base_mut) = self.base_of(src)?;
                    if have != **elem {
                        return err(a.pos, format!("expected a slice of {}, got {}", elem.name(), have.name()));
                    }
                    if *mutable && !base_mut {
                        return err(a.pos, "a read-only slice cannot be passed as &mut".into());
                    }
                    let range = match range {
                        Some((lo, hi)) => {
                            let lo = self.expr(lo, Some(&Type::U32))?;
                            let hi = self.expr(hi, Some(&Type::U32))?;
                            if lo.ty != Type::U32 || hi.ty != Type::U32 {
                                return err(a.pos, "range bounds are u32".into());
                            }
                            Some((lo, hi))
                        }
                        None => None,
                    };
                    out.push(TArg::Slice { base, range, elem: (**elem).clone() });
                }
                _ => {
                    let x = self.expr(a, Some(p))?;
                    if x.ty != *p {
                        return err(a.pos, format!("expected {}, got {}", p.name(), x.ty.name()));
                    }
                    out.push(TArg::Value(x));
                }
            }
        }
        mk(TE::Call(name.to_string(), out), ret)
    }

    fn special(&mut self, name: &str, args: &[Expr], value: bool, pos: Pos) -> R<TExpr> {
        let ty = if value { Type::U32 } else { Type::Unit };
        if name == "addr_of" {
            let (b, _, _) = self.base_of(&args[0])?;
            return Ok(TExpr { kind: TE::AddrOf(b), ty, pos });
        }
        let mut args = args;
        let which = match name {
            "csr_read" | "csr_write" => {
                let n = const_eval(&args[0], &Type::U32, &self.globals)?;
                if n > 0xFFF {
                    return err(pos, format!("{n:#x} is not a CSR number"));
                }
                args = &args[1..];
                if name == "csr_read" {
                    Special::CsrRead(n)
                } else {
                    Special::CsrWrite(n)
                }
            }
            "ecall" => Special::Ecall,
            "load32" => Special::Load32,
            "load8" => Special::Load8,
            "store32" => Special::Store32,
            "store8" => Special::Store8,
            "fence_i" => Special::FenceI,
            "wfi" => Special::Wfi,
            _ => Special::Jump,
        };
        let mut out = Vec::new();
        for a in args {
            let x = self.expr(a, Some(&Type::U32))?;
            if x.ty != Type::U32 {
                return err(a.pos, format!("{name} takes u32 values, got {}", x.ty.name()));
            }
            out.push(x);
        }
        Ok(TExpr { kind: TE::Special(which, out), ty, pos })
    }

    fn block(&mut self, stmts: &[Stmt]) -> R<Vec<TStmt>> {
        self.scopes.push(HashMap::new());
        let saved = self.next_off;
        let mut out = Vec::new();
        for s in stmts {
            self.stmt(s, &mut out)?;
        }
        self.scopes.pop();
        self.next_off = saved; // slots are reused by sibling blocks
        Ok(out)
    }

    fn stmt(&mut self, s: &Stmt, out: &mut Vec<TStmt>) -> R<()> {
        let pos = s.pos;
        let mut push = |kind| out.push(TStmt { kind, pos });
        match &s.kind {
            StmtKind::Var(name, ty, init) => {
                if matches!(ty, Type::Slice(..) | Type::Unit) {
                    return err(pos, "a slice exists only as a parameter".into());
                }
                if self.scopes.last().unwrap().contains_key(name) {
                    return err(pos, format!("'{name}' is already declared in this block"));
                }
                // The initialiser is checked before the name comes into scope.
                let value = match (init, ty.is_scalar()) {
                    (Some(e), true) => {
                        let x = self.expr(e, Some(ty))?;
                        if x.ty != *ty {
                            return err(e.pos, format!("expected {}, got {}", ty.name(), x.ty.name()));
                        }
                        Some(x)
                    }
                    (Some(e), false) => return err(e.pos, "a local array starts at zero; assign its elements".into()),
                    (None, _) => None,
                };
                let off = self.alloc(if ty.is_scalar() { 4 } else { ty.size() });
                self.scopes.last_mut().unwrap().insert(name.clone(), Sym::Local { off, ty: ty.clone() });
                if ty.is_scalar() {
                    let v = value.unwrap_or(TExpr { kind: TE::Const(0), ty: ty.clone(), pos });
                    push(TS::Store(Place::Local(off), v));
                } else {
                    push(TS::Zero { off, size: (ty.size() + 3) & !3 });
                }
            }
            StmtKind::Assign(target, value) => {
                let (place, ty) = match &target.kind {
                    ExprKind::Name(name) => match self.lookup(name).cloned() {
                        Some(Sym::Local { off, ty }) if ty.is_scalar() => (Place::Local(off), ty),
                        Some(Sym::Global { ty }) if ty.is_scalar() => (Place::Global(name.clone()), ty),
                        Some(Sym::Reg { addr }) => (Place::Reg(addr), Type::U32),
                        Some(Sym::Const { .. }) => return err(pos, format!("'{name}' is a constant")),
                        Some(_) => return err(pos, format!("'{name}' is an array; assign its elements")),
                        None => return err(pos, format!("unknown name '{name}'")),
                    },
                    ExprKind::Index(base, idx) => {
                        let (b, elem, mutable) = self.base_of(base)?;
                        if !mutable {
                            return err(pos, "cannot assign through a read-only slice".into());
                        }
                        let i = self.expr(idx, Some(&Type::U32))?;
                        if i.ty != Type::U32 {
                            return err(idx.pos, "an index is u32".into());
                        }
                        (Place::Elem { base: b, idx: i, elem: elem.clone() }, elem)
                    }
                    _ => return err(pos, "cannot assign to this".into()),
                };
                let v = self.expr(value, Some(&ty))?;
                if v.ty != ty {
                    return err(value.pos, format!("expected {}, got {}", ty.name(), v.ty.name()));
                }
                push(TS::Store(place, v));
            }
            StmtKind::If(c, t, e) => {
                let c = self.expr(c, None)?;
                if c.ty != Type::Bool {
                    return err(pos, "a condition is bool".into());
                }
                let t = self.block(t)?;
                let e = self.block(e)?;
                push(TS::If(c, t, e));
            }
            StmtKind::While(c, body) => {
                let c = self.expr(c, None)?;
                if c.ty != Type::Bool {
                    return err(pos, "a condition is bool".into());
                }
                self.loops += 1;
                let body = self.block(body)?;
                self.loops -= 1;
                push(TS::While(c, body));
            }
            StmtKind::Return(e) => {
                let ret = self.ret.clone();
                let v = match (e, &ret) {
                    (None, Type::Unit) => None,
                    (Some(e), t) if *t != Type::Unit => {
                        let x = self.expr(e, Some(t))?;
                        if x.ty != *t {
                            return err(e.pos, format!("expected {}, got {}", t.name(), x.ty.name()));
                        }
                        Some(x)
                    }
                    (None, t) => return err(pos, format!("this function returns {}", t.name())),
                    (Some(_), _) => return err(pos, "this function returns nothing".into()),
                };
                push(TS::Return(v));
            }
            StmtKind::Break | StmtKind::Continue => {
                if self.loops == 0 {
                    return err(pos, "break and continue belong inside a loop".into());
                }
                push(if s.kind == StmtKind::Break { TS::Break } else { TS::Continue });
            }
            StmtKind::Expr(e) => {
                if !matches!(e.kind, ExprKind::Call(..)) {
                    return err(pos, "this expression has no effect".into());
                }
                let x = self.expr(e, None)?;
                push(TS::Expr(x));
            }
        }
        Ok(())
    }
}

/// Does this expression have no type of its own? True for integer literals,
/// for operators applied to such expressions, and for a shift of one (a shift
/// has the type of its left operand). It takes its type from its surroundings.
fn is_literal(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(_) => true,
        ExprKind::Unary(UnOp::Neg | UnOp::Not, x) => is_literal(x),
        ExprKind::Binary(op, a, b) => {
            use BinOp::*;
            match op {
                // A shift has the type of its left operand, whatever the amount is.
                Shl | Shr => is_literal(a),
                Add | Sub | Mul | Div | Rem | And | Or | Xor => is_literal(a) && is_literal(b),
                _ => false,
            }
        }
        _ => false,
    }
}

/// Does every path through `body` end in a return (or never end)?
fn returns(body: &[TStmt]) -> bool {
    match body.last().map(|s| &s.kind) {
        Some(TS::Return(_)) => true,
        Some(TS::If(_, t, e)) => returns(t) && returns(e),
        Some(TS::Expr(TExpr { kind: TE::Halt(_) | TE::Special(Special::Jump, _), .. })) => true,
        Some(TS::While(TExpr { kind: TE::Const(1), .. }, body)) => !has_break(body),
        _ => false,
    }
}

fn has_break(body: &[TStmt]) -> bool {
    body.iter().any(|s| match &s.kind {
        TS::Break => true,
        TS::If(_, t, e) => has_break(t) || has_break(e),
        _ => false,
    })
}

/// Evaluate a constant expression made of literals, earlier constants and operators.
fn const_eval(e: &Expr, ty: &Type, consts: &HashMap<String, Sym>) -> R<u32> {
    let v = match &e.kind {
        ExprKind::Int(v) => *v as u32,
        ExprKind::Bool(b) => *b as u32,
        ExprKind::Name(n) => match consts.get(n) {
            Some(Sym::Const { value, .. }) => *value,
            _ => return err(e.pos, format!("'{n}' is not a constant")),
        },
        ExprKind::Unary(op, x) => {
            let x = const_eval(x, ty, consts)?;
            match op {
                UnOp::Neg => x.wrapping_neg(),
                UnOp::Not => !x,
                UnOp::LogNot => (x == 0) as u32,
            }
        }
        ExprKind::Binary(op, l, r) => {
            let (a, b) = (const_eval(l, ty, consts)?, const_eval(r, ty, consts)?);
            match op {
                BinOp::Add => a.wrapping_add(b),
                BinOp::Sub => a.wrapping_sub(b),
                BinOp::Mul => a.wrapping_mul(b),
                BinOp::And => a & b,
                BinOp::Or => a | b,
                BinOp::Xor => a ^ b,
                BinOp::Shl => a << (b & 31),
                BinOp::Shr => a >> (b & 31),
                _ => return err(e.pos, "this operator is not allowed in a constant".into()),
            }
        }
        // A cast of a constant: the operand is evaluated as 32 bits, then narrowed.
        ExprKind::Cast(x, to) => wrap(const_eval(x, &Type::U32, consts)?, to),
        _ => return err(e.pos, "not a constant expression".into()),
    };
    Ok(wrap(v, ty))
}

/// Check a program and return its typed form.
pub fn check(p: &Program, level: Level) -> R<TProgram> {
    let mut c = Checker {
        globals: HashMap::new(),
        funcs: HashMap::new(),
        scopes: Vec::new(),
        next_off: 0,
        max_off: 0,
        ret: Type::Unit,
        loops: 0,
        level,
    };
    let mut out = TProgram::default();
    let dup = |name: &str, pos: Pos, c: &Checker| -> R<()> {
        let special = SPECIALS.iter().any(|s| s.0 == name && c.level >= s.1);
        if c.globals.contains_key(name) || c.funcs.contains_key(name) || special || ["trace", "halt", "len"].contains(&name) {
            err(pos, format!("'{name}' is already defined"))
        } else {
            Ok(())
        }
    };
    // Globals, constants and registers, in order; functions may be used before they appear.
    for item in &p.items {
        match item {
            Item::Const { name, ty, value, pos } => {
                dup(name, *pos, &c)?;
                if !ty.is_scalar() {
                    return err(*pos, "a constant is a scalar".into());
                }
                let v = const_eval(value, ty, &c.globals)?;
                c.globals.insert(name.clone(), Sym::Const { value: v, ty: ty.clone() });
            }
            Item::Reg { name, addr, pos } => {
                dup(name, *pos, &c)?;
                let a = const_eval(addr, &Type::U32, &c.globals)?;
                if a % 4 != 0 {
                    return err(*pos, "a device register address is word aligned".into());
                }
                c.globals.insert(name.clone(), Sym::Reg { addr: a });
            }
            Item::Global { name, ty, init, pos } => {
                dup(name, *pos, &c)?;
                let (elem, n) = match ty {
                    Type::Array(t, n) => ((**t).clone(), *n as usize),
                    t if t.is_scalar() => (t.clone(), 1),
                    _ => return err(*pos, "a global is a scalar or an array".into()),
                };
                if init.len() > n {
                    return err(*pos, format!("{} initial values for {n} element(s)", init.len()));
                }
                let mut values = vec![0u32; n];
                for (i, e) in init.iter().enumerate() {
                    values[i] = const_eval(e, &elem, &c.globals)?;
                }
                c.globals.insert(name.clone(), Sym::Global { ty: ty.clone() });
                out.globals.push(TGlobal { name: name.clone(), ty: ty.clone(), init: values });
            }
            Item::Func(Func { name, params, ret, pos, .. }) | Item::Extern { name, params, ret, pos } => {
                if matches!(item, Item::Extern { .. }) && level < Level::Machine {
                    return err(*pos, "'extern fn' is not available at this level".into());
                }
                dup(name, *pos, &c)?;
                if params.iter().map(|p| if matches!(p.ty, Type::Slice(..)) { 2 } else { 1 }).sum::<usize>() > 8 {
                    return err(*pos, "a function takes at most eight argument words".into());
                }
                if !(ret.is_scalar() || *ret == Type::Unit) {
                    return err(*pos, "a function returns a scalar or nothing".into());
                }
                c.funcs.insert(name.clone(), Sig { params: params.iter().map(|p| p.ty.clone()).collect(), ret: ret.clone() });
            }
        }
    }
    for item in &p.items {
        let Item::Func(f) = item else { continue };
        c.scopes = vec![HashMap::new()];
        c.next_off = 0;
        c.max_off = 0;
        c.ret = f.ret.clone();
        let mut param_offs = Vec::new();
        for prm in &f.params {
            if c.scopes[0].contains_key(&prm.name) {
                return err(f.pos, format!("parameter '{}' appears twice", prm.name));
            }
            let sym = match &prm.ty {
                Type::Slice(elem, mutable) => {
                    let ptr_off = c.alloc(4);
                    let len_off = c.alloc(4);
                    param_offs.push(ptr_off);
                    Sym::SliceParam { ptr_off, len_off, elem: (**elem).clone(), mutable: *mutable }
                }
                t if t.is_scalar() => {
                    let off = c.alloc(4);
                    param_offs.push(off);
                    Sym::Local { off, ty: t.clone() }
                }
                _ => return err(f.pos, "pass an array as a slice: &[T] or &mut [T]".into()),
            };
            c.scopes[0].insert(prm.name.clone(), sym);
        }
        let body = c.block(&f.body)?;
        if f.ret != Type::Unit && !returns(&body) {
            return err(f.pos, format!("function '{}' does not return on every path", f.name));
        }
        out.funcs.push(TFunc {
            name: f.name.clone(),
            params: f.params.iter().map(|p| p.ty.clone()).collect(),
            param_offs,
            ret: f.ret.clone(),
            locals: c.max_off,
            body,
            pos: f.pos,
        });
    }
    Ok(out)
}
