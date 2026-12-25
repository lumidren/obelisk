//! Bounded model checking and k-induction.
//!
//! A property is a function that, given the unrolled design and a frame
//! number, returns a literal that must be true in that frame. It may look at
//! earlier frames as well (for "one cycle after X, Y holds").
//!
//! Three kinds of result, never blurred:
//!
//! * **Proven**: the property holds in every reachable state, for all time.
//!   Shown by k-induction: it holds in the first `k` cycles after reset
//!   (base), and whenever it has held for `k` consecutive cycles from *any*
//!   state it holds in the next one (step). Both are UNSAT results with
//!   checked proofs.
//! * **Bounded(n)**: no violation in the first `n` cycles after reset. The
//!   induction step did not go through, so nothing is known beyond `n`.
//! * **Falsified**: a trace from reset that violates the property. Because
//!   memories are abstracted the trace may use memory contents the real
//!   design could not have, and must be read with that in mind.

use crate::unroll::{Init, MemAbs, Unroll};
use crate::{solve_checked, Checked, Lit};
use quarry::gate::Netlist;
use quarry::Design;

pub type Prop<'p> = dyn Fn(&mut Unroll, usize) -> Lit + 'p;

pub struct Problem<'a> {
    pub name: String,
    pub d: &'a Design,
    pub nl: &'a Netlist,
    pub mem_abs: Box<dyn Fn(&str) -> MemAbs + 'a>,
    /// Must hold in every frame.
    pub prop: Box<Prop<'a>>,
    /// Facts assumed in every frame, in addition to the property itself:
    /// invariants that were proven separately. Empty if none.
    pub lemmas: Vec<Box<Prop<'a>>>,
    /// The first frame at which the property is meaningful (a property that
    /// looks one cycle back cannot be evaluated at frame 0).
    pub first_frame: usize,
    /// Signals to report in a counterexample.
    pub watch: Vec<String>,
    /// Conflict budget per solver call. Running out is an error, never a verdict.
    pub budget: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trace {
    /// Frame of the violation.
    pub at: usize,
    /// (signal, value per frame; `None` where the signal was outside the formula).
    pub signals: Vec<(String, Vec<Option<u64>>)>,
}

impl std::fmt::Display for Trace {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        writeln!(f, "violation at frame {}", self.at)?;
        for (name, vals) in &self.signals {
            write!(f, "  {name:<28}")?;
            for v in vals {
                match v {
                    Some(v) => write!(f, " {v:>8x}")?,
                    None => write!(f, " {:>8}", "-")?,
                }
            }
            writeln!(f)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Holds for all time; `k` is the induction depth that closed the proof.
    Proven { k: usize },
    /// Holds for the first `n` cycles after reset; unknown beyond.
    Bounded { n: usize, step_trace: Option<Trace> },
    /// Violated on the abstraction, starting from reset.
    Falsified(Trace),
}

impl Verdict {
    pub fn label(&self) -> String {
        match self {
            Verdict::Proven { k } => format!("proven (induction depth {k})"),
            Verdict::Bounded { n, .. } => format!("bounded({n})"),
            Verdict::Falsified(t) => format!("falsified at cycle {}", t.at),
        }
    }
    pub fn is_proven(&self) -> bool {
        matches!(self, Verdict::Proven { .. })
    }
}

fn trace(u: &mut Unroll, model: &[bool], watch: &[String], frames: usize, at: usize) -> Trace {
    let signals = watch
        .iter()
        .map(|name| (name.clone(), (0..=frames).map(|t| u.sig_value(model, name, t)).collect()))
        .collect();
    Trace { at, signals }
}

impl<'a> Problem<'a> {
    pub fn new(name: &str, d: &'a Design, nl: &'a Netlist, prop: impl Fn(&mut Unroll, usize) -> Lit + 'a) -> Problem<'a> {
        Problem {
            name: name.to_string(),
            d,
            nl,
            mem_abs: Box::new(|_| MemAbs::Free),
            prop: Box::new(prop),
            lemmas: Vec::new(),
            first_frame: 0,
            watch: Vec::new(),
            budget: None,
        }
    }

    pub fn mem(mut self, f: impl Fn(&str) -> MemAbs + 'a) -> Self {
        self.mem_abs = Box::new(f);
        self
    }

    pub fn from_frame(mut self, t: usize) -> Self {
        self.first_frame = t;
        self
    }

    pub fn lemma(mut self, f: impl Fn(&mut Unroll, usize) -> Lit + 'a) -> Self {
        self.lemmas.push(Box::new(f));
        self
    }

    pub fn with_budget(mut self, conflicts: u64) -> Self {
        self.budget = Some(conflicts);
        self
    }

    pub fn watching(mut self, names: &[&str]) -> Self {
        self.watch = names.iter().map(|s| s.to_string()).collect();
        self
    }

    fn assume_lemmas(&self, u: &mut Unroll, t: usize) {
        if t < self.first_frame {
            return;
        }
        for l in &self.lemmas {
            let lit = l(u, t);
            u.assert(lit);
        }
    }

    /// Base case: from reset, is the property violated at frame `t`, given
    /// that it held at all earlier frames? `Ok(None)` means no.
    fn base(&self, t: usize, checked: &mut Checked) -> Result<Option<Trace>, String> {
        let mut u = Unroll::new(self.d, self.nl, Init::Reset, &*self.mem_abs);
        for i in 0..=t {
            self.assume_lemmas(&mut u, i);
        }
        for i in self.first_frame..t {
            let p = (self.prop)(&mut u, i);
            u.assert(p);
        }
        let bad = (self.prop)(&mut u, t);
        u.assert(!bad);
        let mut s = u.solver();
        s.conflict_budget = self.budget;
        match solve_checked(&mut s, checked)? {
            None => Ok(None),
            Some(model) => Ok(Some(trace(&mut u, &model, &self.watch, t, t))),
        }
    }

    /// Induction step of depth `k`: starting from any state in which the
    /// property holds for `k` consecutive frames, can it fail in the next?
    fn step(&self, k: usize, checked: &mut Checked) -> Result<Option<Trace>, String> {
        let mut u = Unroll::new(self.d, self.nl, Init::Free, &*self.mem_abs);
        let last = self.first_frame + k;
        for i in 0..=last {
            self.assume_lemmas(&mut u, i);
        }
        for i in self.first_frame..last {
            let p = (self.prop)(&mut u, i);
            u.assert(p);
        }
        let bad = (self.prop)(&mut u, last);
        u.assert(!bad);
        let mut s = u.solver();
        s.conflict_budget = self.budget;
        match solve_checked(&mut s, checked)? {
            None => Ok(None),
            Some(model) => Ok(Some(trace(&mut u, &model, &self.watch, last, last))),
        }
    }

    /// Bounded model checking: the first `depth` frames after reset.
    pub fn bmc(&self, depth: usize, checked: &mut Checked) -> Result<Verdict, String> {
        for t in self.first_frame..self.first_frame + depth {
            if let Some(tr) = self.base(t, checked)? {
                return Ok(Verdict::Falsified(tr));
            }
        }
        Ok(Verdict::Bounded { n: depth, step_trace: None })
    }

    /// k-induction, trying depths 0 to `max_k`.
    pub fn prove(&self, max_k: usize, checked: &mut Checked) -> Result<Verdict, String> {
        let mut step_trace = None;
        for k in 0..=max_k {
            // Base: the property holds at frames first..first+k-1 after reset.
            if k > 0 {
                if let Some(tr) = self.base(self.first_frame + k - 1, checked)? {
                    return Ok(Verdict::Falsified(tr));
                }
            }
            match self.step(k, checked)? {
                None => return Ok(Verdict::Proven { k }),
                Some(tr) => step_trace = Some(tr),
            }
        }
        // One more base frame, so that "bounded(n)" covers the deepest step tried.
        if let Some(tr) = self.base(self.first_frame + max_k, checked)? {
            return Ok(Verdict::Falsified(tr));
        }
        Ok(Verdict::Bounded { n: max_k + 1, step_trace })
    }
}
