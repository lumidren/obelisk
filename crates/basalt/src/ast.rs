//! The syntax tree of Basalt.

/// A position in a source file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type {
    U32,
    I32,
    U8,
    Bool,
    /// `[T; N]`
    Array(Box<Type>, u32),
    /// `&[T]` or `&mut [T]`: a view of an array, only as a parameter.
    Slice(Box<Type>, bool),
    /// No value (a function without a return type).
    Unit,
}

impl Type {
    pub fn is_int(&self) -> bool {
        matches!(self, Type::U32 | Type::I32 | Type::U8)
    }
    pub fn is_scalar(&self) -> bool {
        matches!(self, Type::U32 | Type::I32 | Type::U8 | Type::Bool)
    }
    /// Size in bytes of a value of this type in memory.
    pub fn size(&self) -> u32 {
        match self {
            Type::U32 | Type::I32 => 4,
            Type::U8 | Type::Bool => 1,
            Type::Array(t, n) => t.size() * n,
            Type::Slice(..) => 8,
            Type::Unit => 0,
        }
    }
    pub fn name(&self) -> String {
        match self {
            Type::U32 => "u32".into(),
            Type::I32 => "i32".into(),
            Type::U8 => "u8".into(),
            Type::Bool => "bool".into(),
            Type::Array(t, n) => format!("[{}; {n}]", t.name()),
            Type::Slice(t, false) => format!("&[{}]", t.name()),
            Type::Slice(t, true) => format!("&mut [{}]", t.name()),
            Type::Unit => "()".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    And,
    Or,
    Xor,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    /// Short-circuit `&&`
    LogAnd,
    /// Short-circuit `||`
    LogOr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    /// Bitwise complement of an integer.
    Not,
    /// Logical not of a bool.
    LogNot,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub pos: Pos,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExprKind {
    /// An integer literal; its type is fixed by the type checker.
    Int(u64),
    Bool(bool),
    Name(String),
    /// `a[i]`
    Index(Box<Expr>, Box<Expr>),
    /// `a[lo..hi]`, only as an argument.
    Range(Box<Expr>, Box<Expr>, Box<Expr>),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    /// `e as T`
    Cast(Box<Expr>, Type),
    Call(String, Vec<Expr>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    pub kind: StmtKind,
    pub pos: Pos,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StmtKind {
    /// `var x: T = e;`
    Var(String, Type, Option<Expr>),
    /// `target = e;`
    Assign(Expr, Expr),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    While(Expr, Vec<Stmt>),
    Return(Option<Expr>),
    Break,
    Continue,
    /// An expression evaluated for its effect (a call).
    Expr(Expr),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: String,
    pub ty: Type,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Func {
    pub name: String,
    pub params: Vec<Param>,
    pub ret: Type,
    pub body: Vec<Stmt>,
    pub pos: Pos,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// `const NAME: T = value;`
    Const { name: String, ty: Type, value: Expr, pos: Pos },
    /// `var name: T = init;` at top level. Arrays may list their elements.
    Global { name: String, ty: Type, init: Vec<Expr>, pos: Pos },
    /// `reg NAME: u32 @ address;` a memory-mapped device register.
    Reg { name: String, addr: Expr, pos: Pos },
    Func(Func),
    /// `extern fn name(...) -> T;` a function written in assembly.
    Extern { name: String, params: Vec<Param>, ret: Type, pos: Pos },
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Program {
    pub items: Vec<Item>,
}
