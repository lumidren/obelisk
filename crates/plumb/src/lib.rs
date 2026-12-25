//! `plumb`: the OBELISK prover.
//!
//! * [`solver`]: a CDCL SAT solver that writes an LRAT proof of every
//!   "unsatisfiable" it reports.
//! * [`unroll`]: a gate netlist unrolled over clock cycles into a formula,
//!   with sound abstractions for memories.
//! * [`mc`]: bounded model checking and k-induction on top of the two.
//!
//! Nothing here is trusted on its own word. Every UNSAT result is passed to
//! the separate checker `plumbcheck` before it counts, and every satisfying
//! assignment is evaluated against the formula.
//!
//! What stays trusted is the translation: that the formula built in `unroll`
//! and the property handed to `mc` mean what they are meant to mean. The
//! mutation campaign in the tests is the evidence that they have teeth.

pub mod mc;
pub mod solver;
pub mod unroll;

pub use mc::{Problem, Verdict};
pub use solver::{Lit, Outcome, Solver};
pub use unroll::{Init, MemAbs, Unroll};

/// Solve, and refuse to return an answer that does not check.
///
/// `Ok(Some(model))` is a model that satisfies every clause. `Ok(None)` is
/// an UNSAT whose proof `plumbcheck` accepted; the statistics of the check
/// are returned through `checked`.
pub fn solve_checked(s: &mut Solver, checked: &mut Checked) -> Result<Option<Vec<bool>>, String> {
    match s.solve() {
        Outcome::Sat(model) => {
            if !s.model_satisfies(&model) {
                return Err("the solver returned a model that does not satisfy the formula".into());
            }
            checked.sat += 1;
            Ok(Some(model))
        }
        Outcome::Unknown => Err(format!("no answer within the budget of {} conflicts", s.stats.conflicts - 1)),
        Outcome::Unsat => {
            let cnf = s.dimacs();
            let stats = plumbcheck::check_files(&cnf, s.proof())
                .map_err(|e| format!("the solver's proof was rejected by the checker: {e}"))?;
            checked.unsat += 1;
            checked.lemmas += stats.lemmas;
            checked.hints += stats.hints;
            checked.proof_bytes += s.proof().len() as u64;
            checked.clauses += s.num_clauses() as u64;
            checked.vars = checked.vars.max(s.num_vars() as u64);
            Ok(None)
        }
    }
}

/// Totals over the solver calls behind one result.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Checked {
    /// UNSAT answers, each with a proof accepted by the checker.
    pub unsat: u64,
    /// SAT answers, each with a model evaluated against the formula.
    pub sat: u64,
    pub lemmas: u64,
    pub hints: u64,
    pub proof_bytes: u64,
    pub clauses: u64,
    pub vars: u64,
}

impl Checked {
    pub fn add(&mut self, o: &Checked) {
        self.unsat += o.unsat;
        self.sat += o.sat;
        self.lemmas += o.lemmas;
        self.hints += o.hints;
        self.proof_bytes += o.proof_bytes;
        self.clauses += o.clauses;
        self.vars = self.vars.max(o.vars);
    }
}
