//! The embedded hardware description language.
//!
//! A design is described by ordinary Rust code that runs once, inside
//! [`build`]. Every operation adds a node to the design under construction
//! and records the source line that asked for it (`#[track_caller]`), so a
//! signal seen in a waveform can always be traced to the line that made it.
//!
//! ```
//! use quarry::dsl::*;
//! let d = build("counter", || {
//!     let en = input("en", 1);
//!     let count = reg("count", 8, 0);
//!     count.when(en, *count + 1);
//!     output("count", *count);
//! });
//! assert_eq!(d.regs.len(), 1);
//! ```
//!
//! A width error is a programming error in the design, so it panics with the
//! source location of the offending line.

use crate::ir::*;
use std::cell::RefCell;
use std::ops;
use std::panic::Location;

thread_local! {
    static CUR: RefCell<Option<Builder>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Builder) -> R) -> R {
    CUR.with(|c| {
        let mut b = c.borrow_mut();
        let b = b.as_mut().expect("quarry: no design is being built (call inside build())");
        f(b)
    })
}

fn here(b: &mut Builder, l: &Location) -> SrcLoc {
    b.loc(l.file(), l.line(), l.column())
}

fn die<T>(r: Result<T, String>, l: &Location) -> T {
    match r {
        Ok(v) => v,
        Err(e) => panic!("quarry design error at {}:{}:{}: {e}", l.file(), l.line(), l.column()),
    }
}

/// Run `f` to describe a design and return it, checked and ordered.
#[track_caller]
pub fn build(name: &str, f: impl FnOnce()) -> Design {
    let l = Location::caller();
    let prev = CUR.with(|c| c.borrow_mut().replace(Builder::new(name)));
    f();
    let b = CUR.with(|c| std::mem::replace(&mut *c.borrow_mut(), prev)).unwrap();
    die(b.finish(), l)
}

/// Like [`build`] but returns the error instead of panicking on a loop or an
/// unassigned wire.
pub fn try_build(name: &str, f: impl FnOnce()) -> Result<Design, String> {
    let prev = CUR.with(|c| c.borrow_mut().replace(Builder::new(name)));
    f();
    let b = CUR.with(|c| std::mem::replace(&mut *c.borrow_mut(), prev)).unwrap();
    b.finish()
}

/// Create everything inside `f` under the module scope `name`.
pub fn scope<R>(name: &str, f: impl FnOnce() -> R) -> R {
    with(|b| b.push_scope(name));
    let r = f();
    with(|b| b.pop_scope());
    r
}

#[track_caller]
fn mk(op: Op, w: u32) -> Sig {
    let l = Location::caller();
    die(
        with(|b| {
            let loc = here(b, l);
            b.node(op, w, loc)
        }),
        l,
    )
}

/// A constant of `w` bits.
#[track_caller]
pub fn lit(v: u64, w: u32) -> Sig {
    mk(Op::Const(v), w)
}

/// A constant from a signed value, truncated to `w` bits.
#[track_caller]
pub fn lit_i(v: i64, w: u32) -> Sig {
    mk(Op::Const(v as u64 & mask(w)), w)
}

#[track_caller]
pub fn input(name: &str, w: u32) -> Sig {
    let l = Location::caller();
    die(
        with(|b| {
            let loc = here(b, l);
            b.input(name, w, loc)
        }),
        l,
    )
}

#[track_caller]
pub fn output(name: &str, s: impl Into<Sig>) {
    let l = Location::caller();
    let s = s.into();
    die(with(|b| b.output(name, s)), l)
}

/// Something that can stand where a signal of a known width is expected:
/// a signal, or an integer that becomes a constant of that width.
pub trait Operand: Copy {
    #[track_caller]
    fn to_sig(self, w: u32) -> Sig;
}

impl Operand for Sig {
    fn to_sig(self, _w: u32) -> Sig {
        self
    }
}
impl Operand for Reg {
    fn to_sig(self, _w: u32) -> Sig {
        self.q
    }
}
impl Operand for Wire {
    fn to_sig(self, _w: u32) -> Sig {
        self.s
    }
}
macro_rules! int_operand {
    ($($t:ty),*) => {$(
        impl Operand for $t {
            #[track_caller]
            #[allow(unused_comparisons)]
            fn to_sig(self, w: u32) -> Sig {
                if self < 0 {
                    panic!("quarry: negative literal {self}; use lit_i");
                }
                lit(self as u64, w)
            }
        }
    )*};
}
int_operand!(u64, u32, i32, usize, u8);

/// A shift amount: a signal of any width or an integer.
pub trait ShiftAmount: Copy {
    #[track_caller]
    fn to_amount(self) -> Sig;
}
impl ShiftAmount for Sig {
    fn to_amount(self) -> Sig {
        self
    }
}
macro_rules! int_shift {
    ($($t:ty),*) => {$(
        impl ShiftAmount for $t {
            #[track_caller]
            fn to_amount(self) -> Sig {
                let v = self as u64;
                let w = (64 - v.leading_zeros()).max(1);
                lit(v, w)
            }
        }
    )*};
}
int_shift!(u64, u32, i32, usize);

impl Sig {
    /// Give the signal a name. A signal that already has one gets a named
    /// wire in front of it, so both names stay visible.
    #[track_caller]
    pub fn named(self, name: &str) -> Sig {
        let has = with(|b| b.name(self.id).is_some());
        if has {
            let s = mk(Op::Buf(self.id), self.width());
            with(|b| b.set_name(s.id, name));
            s
        } else {
            with(|b| b.set_name(self.id, name));
            self
        }
    }

    /// Bit `i` as a 1-bit signal.
    #[track_caller]
    pub fn bit(self, i: u32) -> Sig {
        mk(Op::Slice(self.id, i), 1)
    }

    /// Bits `hi..=lo`.
    #[track_caller]
    pub fn bits(self, hi: u32, lo: u32) -> Sig {
        if hi < lo {
            panic!("quarry: bits({hi}, {lo}): high index below low index");
        }
        mk(Op::Slice(self.id, lo), hi - lo + 1)
    }

    /// Zero-extend to `w` bits.
    #[track_caller]
    pub fn zext(self, w: u32) -> Sig {
        if w == self.width() {
            self
        } else {
            mk(Op::Zext(self.id), w)
        }
    }

    /// Sign-extend to `w` bits.
    #[track_caller]
    pub fn sext(self, w: u32) -> Sig {
        if w == self.width() {
            self
        } else {
            mk(Op::Sext(self.id), w)
        }
    }

    /// Keep the low `w` bits.
    #[track_caller]
    pub fn trunc(self, w: u32) -> Sig {
        if w == self.width() {
            self
        } else {
            mk(Op::Slice(self.id, 0), w)
        }
    }

    #[track_caller]
    pub fn eq(self, rhs: impl Operand) -> Sig {
        let r = rhs.to_sig(self.width());
        mk(Op::Eq(self.id, r.id), 1)
    }

    #[track_caller]
    pub fn ne(self, rhs: impl Operand) -> Sig {
        let r = rhs.to_sig(self.width());
        let e = mk(Op::Eq(self.id, r.id), 1);
        mk(Op::Not(e.id), 1)
    }

    /// Unsigned less-than.
    #[track_caller]
    pub fn ltu(self, rhs: impl Operand) -> Sig {
        let r = rhs.to_sig(self.width());
        mk(Op::Ltu(self.id, r.id), 1)
    }

    /// Signed less-than.
    #[track_caller]
    pub fn lts(self, rhs: impl Operand) -> Sig {
        let r = rhs.to_sig(self.width());
        mk(Op::Lts(self.id, r.id), 1)
    }

    /// Unsigned greater-or-equal.
    #[track_caller]
    pub fn geu(self, rhs: impl Operand) -> Sig {
        let r = rhs.to_sig(self.width());
        let lt = mk(Op::Ltu(self.id, r.id), 1);
        mk(Op::Not(lt.id), 1)
    }

    /// Signed greater-or-equal.
    #[track_caller]
    pub fn ges(self, rhs: impl Operand) -> Sig {
        let r = rhs.to_sig(self.width());
        let lt = mk(Op::Lts(self.id, r.id), 1);
        mk(Op::Not(lt.id), 1)
    }

    /// Unsigned greater-than.
    #[track_caller]
    pub fn gtu(self, rhs: impl Operand) -> Sig {
        let r = rhs.to_sig(self.width());
        mk(Op::Ltu(r.id, self.id), 1)
    }

    /// Unsigned less-or-equal.
    #[track_caller]
    pub fn leu(self, rhs: impl Operand) -> Sig {
        let r = rhs.to_sig(self.width());
        let gt = mk(Op::Ltu(r.id, self.id), 1);
        mk(Op::Not(gt.id), 1)
    }

    /// Logical shift left.
    #[track_caller]
    pub fn shl(self, amount: impl ShiftAmount) -> Sig {
        let a = amount.to_amount();
        mk(Op::Shl(self.id, a.id), self.width())
    }

    /// Logical shift right.
    #[track_caller]
    pub fn shr(self, amount: impl ShiftAmount) -> Sig {
        let a = amount.to_amount();
        mk(Op::Shr(self.id, a.id), self.width())
    }

    /// Arithmetic shift right.
    #[track_caller]
    pub fn sra(self, amount: impl ShiftAmount) -> Sig {
        let a = amount.to_amount();
        mk(Op::Sra(self.id, a.id), self.width())
    }

    /// True if any bit is set.
    #[track_caller]
    pub fn any(self) -> Sig {
        if self.width() == 1 {
            self
        } else {
            mk(Op::RedOr(self.id), 1)
        }
    }

    /// True if every bit is set.
    #[track_caller]
    pub fn all(self) -> Sig {
        if self.width() == 1 {
            self
        } else {
            mk(Op::RedAnd(self.id), 1)
        }
    }

    /// XOR of all bits.
    #[track_caller]
    pub fn parity(self) -> Sig {
        if self.width() == 1 {
            self
        } else {
            mk(Op::RedXor(self.id), 1)
        }
    }

    /// True if the value is zero.
    #[track_caller]
    pub fn is_zero(self) -> Sig {
        let a = self.any();
        mk(Op::Not(a.id), 1)
    }

    /// Repeat a 1-bit signal `n` times.
    #[track_caller]
    pub fn repeat(self, n: u32) -> Sig {
        if self.width() != 1 {
            panic!("quarry: repeat() needs a 1-bit signal");
        }
        self.sext(n)
    }
}

/// `sel ? a : b`. An integer arm takes the width of the other arm.
#[track_caller]
pub fn mux(sel: impl Into<Sig>, a: impl Into<Sig>, b: impl Into<Sig>) -> Sig {
    let (sel, a, b) = (sel.into(), a.into(), b.into());
    mk(Op::Mux(sel.id, a.id, b.id), a.width())
}

/// Concatenate, most significant part first.
#[track_caller]
pub fn cat(parts: &[Sig]) -> Sig {
    assert!(!parts.is_empty(), "quarry: cat of nothing");
    let mut acc = parts[0];
    for p in &parts[1..] {
        acc = mk(Op::Cat(acc.id, p.id), acc.width() + p.width());
    }
    acc
}

/// Priority select: the value of the first true condition, else `default`.
#[track_caller]
pub fn select(default: Sig, cases: &[(Sig, Sig)]) -> Sig {
    let mut acc = default;
    for (c, v) in cases.iter().rev() {
        acc = mk(Op::Mux(c.id, v.id, acc.id), acc.width());
    }
    acc
}

/// OR of a list of 1-bit signals. False for an empty list.
#[track_caller]
pub fn any_of(parts: &[Sig]) -> Sig {
    let mut acc = match parts.first() {
        Some(p) => *p,
        None => return lit(0, 1),
    };
    for p in &parts[1..] {
        acc = mk(Op::Or(acc.id, p.id), 1);
    }
    acc
}

/// AND of a list of 1-bit signals. True for an empty list.
#[track_caller]
pub fn all_of(parts: &[Sig]) -> Sig {
    let mut acc = match parts.first() {
        Some(p) => *p,
        None => return lit(1, 1),
    };
    for p in &parts[1..] {
        acc = mk(Op::And(acc.id, p.id), 1);
    }
    acc
}

macro_rules! binop {
    ($trait:ident, $fn:ident, $op:ident) => {
        impl<T: Operand> ops::$trait<T> for Sig {
            type Output = Sig;
            #[track_caller]
            fn $fn(self, rhs: T) -> Sig {
                let r = rhs.to_sig(self.width());
                mk(Op::$op(self.id, r.id), self.width())
            }
        }
    };
}
binop!(Add, add, Add);
binop!(Sub, sub, Sub);
binop!(BitAnd, bitand, And);
binop!(BitOr, bitor, Or);
binop!(BitXor, bitxor, Xor);

impl ops::Not for Sig {
    type Output = Sig;
    #[track_caller]
    fn not(self) -> Sig {
        mk(Op::Not(self.id), self.width())
    }
}

/// A register. Dereferences to its current value.
#[derive(Clone, Copy, Debug)]
pub struct Reg {
    idx: u32,
    q: Sig,
}

/// Create a register of `w` bits that resets to `init`.
#[track_caller]
pub fn reg(name: &str, w: u32, init: u64) -> Reg {
    let l = Location::caller();
    let (idx, q) = die(
        with(|b| {
            let loc = here(b, l);
            b.reg(name, w, init, loc)
        }),
        l,
    );
    Reg { idx, q }
}

impl Reg {
    /// The current value.
    pub fn q(self) -> Sig {
        self.q
    }

    pub fn index(self) -> u32 {
        self.idx
    }

    /// The value loaded on every clock edge, unless a `when` overrides it.
    #[track_caller]
    pub fn next(self, v: impl Operand) {
        let l = Location::caller();
        let v = v.to_sig(self.q.width());
        die(with(|b| b.reg_next(self.idx, v)), l)
    }

    /// Load `v` when `cond` is true. Later `when`s win over earlier ones.
    /// A register with no `next` holds its value otherwise.
    #[track_caller]
    pub fn when(self, cond: impl Into<Sig>, v: impl Operand) {
        let l = Location::caller();
        let cond = cond.into();
        let v = v.to_sig(self.q.width());
        die(
            with(|b| {
                let loc = here(b, l);
                b.reg_when(self.idx, cond, v, loc)
            }),
            l,
        )
    }
}

impl ops::Deref for Reg {
    type Target = Sig;
    fn deref(&self) -> &Sig {
        &self.q
    }
}

impl From<Reg> for Sig {
    fn from(r: Reg) -> Sig {
        r.q
    }
}

/// A wire declared before its driver, for signals that feed backwards
/// (stall, flush, forwarding). Must be assigned exactly once.
#[derive(Clone, Copy, Debug)]
pub struct Wire {
    s: Sig,
}

#[track_caller]
pub fn wire(name: &str, w: u32) -> Wire {
    let l = Location::caller();
    let s = die(
        with(|b| {
            let loc = here(b, l);
            b.wire(name, w, loc)
        }),
        l,
    );
    Wire { s }
}

impl Wire {
    pub fn sig(self) -> Sig {
        self.s
    }

    #[track_caller]
    pub fn assign(self, v: impl Operand) {
        let l = Location::caller();
        let v = v.to_sig(self.s.width());
        die(with(|b| b.assign(self.s, v)), l)
    }
}

impl ops::Deref for Wire {
    type Target = Sig;
    fn deref(&self) -> &Sig {
        &self.s
    }
}

impl From<Wire> for Sig {
    fn from(w: Wire) -> Sig {
        w.s
    }
}

/// A memory of `depth` words (a power of two) of `w` bits.
#[derive(Clone, Copy, Debug)]
pub struct Mem {
    idx: u32,
}

#[track_caller]
pub fn mem(name: &str, depth: u32, w: u32) -> Mem {
    let l = Location::caller();
    let idx = die(
        with(|b| {
            let loc = here(b, l);
            b.mem(name, depth, w, loc)
        }),
        l,
    );
    Mem { idx }
}

impl Mem {
    pub fn index(self) -> u32 {
        self.idx
    }

    /// Initial contents. Words not given are zero.
    #[track_caller]
    pub fn init(self, data: &[u64]) {
        let l = Location::caller();
        die(with(|b| b.mem_init(self.idx, data)), l)
    }

    /// Asynchronous read: the data follows the address in the same cycle.
    #[track_caller]
    pub fn read(self, addr: impl Into<Sig>) -> Sig {
        let l = Location::caller();
        let addr = addr.into();
        die(
            with(|b| {
                let loc = here(b, l);
                b.mem_read(self.idx, addr, None, loc)
            }),
            l,
        )
    }

    /// Synchronous read: the data appears the cycle after `en` was high.
    #[track_caller]
    pub fn read_sync(self, addr: impl Into<Sig>, en: impl Into<Sig>) -> Sig {
        let l = Location::caller();
        let (addr, en) = (addr.into(), en.into());
        die(
            with(|b| {
                let loc = here(b, l);
                b.mem_read(self.idx, addr, Some(en), loc)
            }),
            l,
        )
    }

    /// Write `data` to `addr` at the clock edge when `en` is high.
    #[track_caller]
    pub fn write(self, en: impl Into<Sig>, addr: impl Into<Sig>, data: impl Into<Sig>) {
        let l = Location::caller();
        let (en, addr, data) = (en.into(), addr.into(), data.into());
        die(with(|b| b.mem_write(self.idx, en, addr, data)), l)
    }
}
