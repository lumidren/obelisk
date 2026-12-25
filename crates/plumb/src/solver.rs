//! A CDCL SAT solver that writes an LRAT proof.
//!
//! Conflict-driven clause learning with two watched literals, first-UIP
//! learning, clause minimisation, activity-ordered decisions, phase saving,
//! Luby restarts and learned-clause deletion.
//!
//! Every clause the solver derives is written to the proof with the IDs of
//! the clauses it was derived from (decision D-011), in the order in which
//! unit propagation uses them. `plumbcheck` replays exactly that and nothing
//! else. The solver is not trusted: an UNSAT answer counts only once the
//! checker has accepted the proof, and a SAT answer only once the model has
//! been evaluated against the clauses.

use std::fmt::Write;

/// A literal: `2 * variable + 1` if negated, variables counted from 0.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Lit(pub u32);

impl Lit {
    pub fn new(var: u32, negated: bool) -> Lit {
        Lit(var << 1 | negated as u32)
    }
    pub fn pos(var: u32) -> Lit {
        Lit(var << 1)
    }
    pub fn var(self) -> u32 {
        self.0 >> 1
    }
    pub fn is_neg(self) -> bool {
        self.0 & 1 == 1
    }
    /// The DIMACS form: variable + 1, negative if negated.
    pub fn dimacs(self) -> i32 {
        let v = self.var() as i32 + 1;
        if self.is_neg() {
            -v
        } else {
            v
        }
    }
}

impl std::ops::Not for Lit {
    type Output = Lit;
    fn not(self) -> Lit {
        Lit(self.0 ^ 1)
    }
}

const UNDEF: u8 = 0;
const TRUE: u8 = 1;
const FALSE: u8 = 2;
const NO_REASON: u32 = u32::MAX;

struct Clause {
    start: u32,
    len: u32,
    /// Proof ID.
    id: u64,
    learnt: bool,
    lbd: u32,
    deleted: bool,
}

#[derive(Clone, Copy)]
struct Watch {
    clause: u32,
    blocker: Lit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A satisfying assignment, one value per variable.
    Sat(Vec<bool>),
    Unsat,
    /// The conflict budget ran out before an answer was found.
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SolveStats {
    pub decisions: u64,
    pub propagations: u64,
    pub conflicts: u64,
    pub restarts: u64,
    pub learnt: u64,
    pub deleted: u64,
}

pub struct Solver {
    num_vars: u32,
    /// The formula as given, for the certificate.
    original: Vec<Vec<Lit>>,
    arena: Vec<Lit>,
    clauses: Vec<Clause>,
    watches: Vec<Vec<Watch>>,
    value: Vec<u8>,
    level: Vec<u32>,
    reason: Vec<u32>,
    trail_pos: Vec<u32>,
    trail: Vec<Lit>,
    trail_lim: Vec<usize>,
    qhead: usize,
    // Decision heuristic.
    activity: Vec<f64>,
    var_inc: f64,
    heap: Vec<u32>,
    heap_pos: Vec<i32>,
    phase: Vec<bool>,
    // Proof.
    proof: String,
    next_id: u64,
    /// For a variable fixed at level 0: the ID of the unit clause proving it.
    unit_id: Vec<u64>,
    /// Trail entries below this index already have their unit clause.
    units_done: usize,
    /// Set once the formula is known to be unsatisfiable.
    refuted: bool,
    /// Hints for the empty clause when two input units contradict. The step
    /// can only be written once every input clause has its ID.
    early: Option<Vec<u64>>,
    seen: Vec<bool>,
    /// Give up after this many conflicts. `None` means never.
    pub conflict_budget: Option<u64>,
    pub stats: SolveStats,
}

impl Solver {
    pub fn new(num_vars: u32) -> Solver {
        let n = num_vars as usize;
        Solver {
            num_vars,
            original: Vec::new(),
            arena: Vec::new(),
            clauses: Vec::new(),
            watches: vec![Vec::new(); 2 * n],
            value: vec![UNDEF; n],
            level: vec![0; n],
            reason: vec![NO_REASON; n],
            trail_pos: vec![0; n],
            trail: Vec::new(),
            trail_lim: Vec::new(),
            qhead: 0,
            activity: vec![0.0; n],
            var_inc: 1.0,
            heap: (0..num_vars).collect(),
            heap_pos: (0..num_vars as i32).collect(),
            phase: vec![false; n],
            proof: String::new(),
            next_id: 1,
            unit_id: vec![0; n],
            units_done: 0,
            refuted: false,
            early: None,
            seen: vec![false; n],
            conflict_budget: None,
            stats: SolveStats::default(),
        }
    }

    pub fn num_vars(&self) -> u32 {
        self.num_vars
    }

    pub fn num_clauses(&self) -> usize {
        self.original.len()
    }

    fn val(&self, l: Lit) -> u8 {
        let v = self.value[l.var() as usize];
        if v == UNDEF {
            UNDEF
        } else if (v == TRUE) != l.is_neg() {
            TRUE
        } else {
            FALSE
        }
    }

    fn lits(&self, c: u32) -> &[Lit] {
        let cl = &self.clauses[c as usize];
        &self.arena[cl.start as usize..(cl.start + cl.len) as usize]
    }

    /// Add a clause of the formula. All clauses must be added before `solve`.
    pub fn add_clause(&mut self, lits: &[Lit]) {
        debug_assert!(lits.iter().all(|l| l.var() < self.num_vars));
        let id = self.next_id;
        self.next_id += 1;
        self.original.push(lits.to_vec());
        if self.refuted {
            return;
        }
        // Internally: no duplicate literals, and tautologies are dropped.
        let mut c: Vec<Lit> = lits.to_vec();
        c.sort();
        c.dedup();
        if c.windows(2).any(|w| w[0] == !w[1]) {
            return;
        }
        match c.len() {
            0 => self.refuted = true,
            1 => {
                let l = c[0];
                match self.val(l) {
                    TRUE => {}
                    FALSE => {
                        let other = self.unit_id[l.var() as usize];
                        self.early = Some(vec![other, id]);
                        self.refuted = true;
                    }
                    _ => {
                        self.unit_id[l.var() as usize] = id;
                        self.enqueue(l, NO_REASON);
                    }
                }
            }
            _ => {
                self.attach(&c, id, false, 0);
            }
        }
    }

    fn attach(&mut self, lits: &[Lit], id: u64, learnt: bool, lbd: u32) -> u32 {
        let idx = self.clauses.len() as u32;
        let start = self.arena.len() as u32;
        self.arena.extend_from_slice(lits);
        self.clauses.push(Clause { start, len: lits.len() as u32, id, learnt, lbd, deleted: false });
        self.watches[(!lits[0]).0 as usize].push(Watch { clause: idx, blocker: lits[1] });
        self.watches[(!lits[1]).0 as usize].push(Watch { clause: idx, blocker: lits[0] });
        idx
    }

    fn enqueue(&mut self, l: Lit, reason: u32) {
        let v = l.var() as usize;
        self.value[v] = if l.is_neg() { FALSE } else { TRUE };
        self.level[v] = self.trail_lim.len() as u32;
        self.reason[v] = reason;
        self.trail_pos[v] = self.trail.len() as u32;
        self.trail.push(l);
    }

    /// Write a derived clause to the proof and return its ID.
    fn emit(&mut self, lits: &[Lit], hints: &[u64]) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        write!(self.proof, "{id}").unwrap();
        for l in lits {
            write!(self.proof, " {}", l.dimacs()).unwrap();
        }
        self.proof.push_str(" 0");
        for h in hints {
            write!(self.proof, " {h}").unwrap();
        }
        self.proof.push_str(" 0\n");
        id
    }

    /// Unit propagation. Returns the conflicting clause, if any.
    fn propagate(&mut self) -> Option<u32> {
        while self.qhead < self.trail.len() {
            let p = self.trail[self.qhead];
            self.qhead += 1;
            self.stats.propagations += 1;
            let mut ws = std::mem::take(&mut self.watches[p.0 as usize]);
            let mut i = 0;
            let mut j = 0;
            let mut conflict = None;
            while i < ws.len() {
                let w = ws[i];
                i += 1;
                if self.val(w.blocker) == TRUE {
                    ws[j] = w;
                    j += 1;
                    continue;
                }
                let c = w.clause;
                if self.clauses[c as usize].deleted {
                    continue;
                }
                let start = self.clauses[c as usize].start as usize;
                let len = self.clauses[c as usize].len as usize;
                // Make sure the false literal is in position 1.
                let false_lit = !p;
                if self.arena[start] == false_lit {
                    self.arena.swap(start, start + 1);
                }
                let first = self.arena[start];
                if self.val(first) == TRUE {
                    ws[j] = Watch { clause: c, blocker: first };
                    j += 1;
                    continue;
                }
                // Look for a new literal to watch.
                let mut moved = false;
                for k in 2..len {
                    let l = self.arena[start + k];
                    if self.val(l) != FALSE {
                        self.arena.swap(start + 1, start + k);
                        self.watches[(!l).0 as usize].push(Watch { clause: c, blocker: first });
                        moved = true;
                        break;
                    }
                }
                if moved {
                    continue;
                }
                // The clause is unit or conflicting.
                ws[j] = Watch { clause: c, blocker: first };
                j += 1;
                if self.val(first) == FALSE {
                    conflict = Some(c);
                    // Keep the remaining watches.
                    while i < ws.len() {
                        ws[j] = ws[i];
                        j += 1;
                        i += 1;
                    }
                    self.qhead = self.trail.len();
                } else {
                    self.enqueue(first, c);
                }
            }
            ws.truncate(j);
            self.watches[p.0 as usize] = ws;
            if conflict.is_some() {
                return conflict;
            }
        }
        None
    }

    /// At level 0: give every newly fixed variable a unit clause in the proof,
    /// so that later derivations can cite it.
    fn prove_units(&mut self) {
        debug_assert!(self.trail_lim.is_empty());
        while self.units_done < self.trail.len() {
            let l = self.trail[self.units_done];
            self.units_done += 1;
            let v = l.var() as usize;
            let r = self.reason[v];
            if r == NO_REASON {
                continue; // an input or learned unit: it already has an ID
            }
            let mut hints: Vec<u64> =
                self.lits(r).iter().filter(|&&q| q != l).map(|q| self.unit_id[q.var() as usize]).collect();
            hints.push(self.clauses[r as usize].id);
            self.unit_id[v] = self.emit(&[l], &hints);
        }
    }

    /// The empty clause from a conflict at level 0.
    fn refute(&mut self, conflict: u32) {
        self.prove_units();
        let mut hints: Vec<u64> = self.lits(conflict).iter().map(|q| self.unit_id[q.var() as usize]).collect();
        hints.sort();
        hints.dedup();
        hints.push(self.clauses[conflict as usize].id);
        self.emit(&[], &hints);
        self.refuted = true;
    }

    // ---- decision heap, ordered by activity ----

    fn heap_less(&self, a: u32, b: u32) -> bool {
        self.activity[a as usize] > self.activity[b as usize]
    }

    fn heap_up(&mut self, mut i: usize) {
        let x = self.heap[i];
        while i > 0 {
            let p = (i - 1) / 2;
            if !self.heap_less(x, self.heap[p]) {
                break;
            }
            self.heap[i] = self.heap[p];
            self.heap_pos[self.heap[i] as usize] = i as i32;
            i = p;
        }
        self.heap[i] = x;
        self.heap_pos[x as usize] = i as i32;
    }

    fn heap_down(&mut self, mut i: usize) {
        let x = self.heap[i];
        loop {
            let l = 2 * i + 1;
            if l >= self.heap.len() {
                break;
            }
            let r = l + 1;
            let c = if r < self.heap.len() && self.heap_less(self.heap[r], self.heap[l]) { r } else { l };
            if !self.heap_less(self.heap[c], x) {
                break;
            }
            self.heap[i] = self.heap[c];
            self.heap_pos[self.heap[i] as usize] = i as i32;
            i = c;
        }
        self.heap[i] = x;
        self.heap_pos[x as usize] = i as i32;
    }

    fn heap_insert(&mut self, v: u32) {
        if self.heap_pos[v as usize] >= 0 {
            return;
        }
        self.heap.push(v);
        self.heap_pos[v as usize] = (self.heap.len() - 1) as i32;
        self.heap_up(self.heap.len() - 1);
    }

    fn heap_pop(&mut self) -> Option<u32> {
        let top = *self.heap.first()?;
        let last = self.heap.pop().unwrap();
        self.heap_pos[top as usize] = -1;
        if !self.heap.is_empty() {
            self.heap[0] = last;
            self.heap_pos[last as usize] = 0;
            self.heap_down(0);
        }
        Some(top)
    }

    fn bump(&mut self, v: u32) {
        self.activity[v as usize] += self.var_inc;
        if self.activity[v as usize] > 1e100 {
            for a in self.activity.iter_mut() {
                *a *= 1e-100;
            }
            self.var_inc *= 1e-100;
        }
        let pos = self.heap_pos[v as usize];
        if pos >= 0 {
            self.heap_up(pos as usize);
        }
    }

    fn backtrack(&mut self, level: usize) {
        if self.trail_lim.len() <= level {
            return;
        }
        let keep = self.trail_lim[level];
        for i in (keep..self.trail.len()).rev() {
            let l = self.trail[i];
            let v = l.var();
            self.phase[v as usize] = !l.is_neg();
            self.value[v as usize] = UNDEF;
            self.reason[v as usize] = NO_REASON;
            self.heap_insert(v);
        }
        self.trail.truncate(keep);
        self.trail_lim.truncate(level);
        self.qhead = keep;
    }

    /// First-UIP conflict analysis. Returns the learned clause (asserting
    /// literal first), the level to return to, and the proof hints.
    fn analyze(&mut self, conflict: u32) -> (Vec<Lit>, usize, Vec<u64>) {
        let cur = self.trail_lim.len() as u32;
        let mut learnt: Vec<Lit> = vec![Lit(0)];
        let mut units: Vec<u64> = Vec::new();
        // (position on the trail of the implied literal, clause ID)
        let mut steps: Vec<(u32, u64)> = Vec::new();
        let mut marked: Vec<u32> = Vec::new();
        let mut open = 0;
        let mut p: Option<Lit> = None;
        let mut index = self.trail.len();
        let mut c = conflict;
        loop {
            let (start, len) = (self.clauses[c as usize].start as usize, self.clauses[c as usize].len as usize);
            for k in 0..len {
                let q = self.arena[start + k];
                if Some(q) == p {
                    continue;
                }
                let v = q.var();
                if self.seen[v as usize] {
                    continue;
                }
                self.seen[v as usize] = true;
                marked.push(v);
                if self.level[v as usize] == 0 {
                    units.push(self.unit_id[v as usize]);
                } else {
                    self.bump(v);
                    if self.level[v as usize] >= cur {
                        open += 1;
                    } else {
                        learnt.push(q);
                    }
                }
            }
            // The next seen literal of the current level, going back along the trail.
            loop {
                index -= 1;
                let v = self.trail[index].var() as usize;
                if self.seen[v] && self.level[v] >= cur {
                    break;
                }
            }
            let pl = self.trail[index];
            p = Some(pl);
            open -= 1;
            if open == 0 {
                break;
            }
            c = self.reason[pl.var() as usize];
            steps.push((self.trail_pos[pl.var() as usize], self.clauses[c as usize].id));
        }
        learnt[0] = !p.unwrap();

        // Minimisation: drop a literal whose reason is covered by the rest.
        let mut kept = vec![learnt[0]];
        for &q in &learnt[1..] {
            let v = q.var() as usize;
            let r = self.reason[v];
            let mut redundant = r != NO_REASON;
            if redundant {
                for &x in self.lits(r) {
                    let xv = x.var() as usize;
                    // Covered: already in the clause, or fixed at level 0.
                    if xv != v && !self.seen[xv] && self.level[xv] != 0 {
                        redundant = false;
                        break;
                    }
                }
            }
            if redundant {
                for &x in self.lits(r) {
                    let xv = x.var() as usize;
                    if xv != v && self.level[xv] == 0 {
                        units.push(self.unit_id[xv]);
                    }
                }
                steps.push((self.trail_pos[v], self.clauses[r as usize].id));
            } else {
                kept.push(q);
            }
        }
        for v in marked {
            self.seen[v as usize] = false;
        }

        // Backjump level: the highest level among the other literals.
        let mut back = 0usize;
        if kept.len() > 1 {
            let mut best = 1;
            for i in 2..kept.len() {
                if self.level[kept[i].var() as usize] > self.level[kept[best].var() as usize] {
                    best = i;
                }
            }
            kept.swap(1, best);
            back = self.level[kept[1].var() as usize] as usize;
        }

        // Hints in the order propagation uses them: level-0 units, then the
        // reasons by trail position, then the conflicting clause.
        units.sort();
        units.dedup();
        steps.sort();
        steps.dedup();
        let mut hints = units;
        hints.extend(steps.iter().map(|s| s.1));
        hints.push(self.clauses[conflict as usize].id);
        (kept, back, hints)
    }

    fn lbd(&self, lits: &[Lit]) -> u32 {
        let mut levels: Vec<u32> = lits.iter().map(|l| self.level[l.var() as usize]).collect();
        levels.sort();
        levels.dedup();
        levels.len() as u32
    }

    /// Delete the less useful half of the learned clauses.
    fn reduce(&mut self) {
        let mut cand: Vec<u32> = (0..self.clauses.len() as u32)
            .filter(|&i| {
                let c = &self.clauses[i as usize];
                if !c.learnt || c.deleted || c.lbd <= 2 {
                    return false;
                }
                // A clause that is the reason for an assignment must stay.
                let first = self.arena[c.start as usize];
                !(self.val(first) == TRUE && self.reason[first.var() as usize] == i)
            })
            .collect();
        cand.sort_by_key(|&i| std::cmp::Reverse(self.clauses[i as usize].lbd));
        let n = cand.len() / 2;
        if n == 0 {
            return;
        }
        write!(self.proof, "{} d", self.next_id - 1).unwrap();
        for &i in &cand[..n] {
            self.clauses[i as usize].deleted = true;
            write!(self.proof, " {}", self.clauses[i as usize].id).unwrap();
            self.stats.deleted += 1;
        }
        self.proof.push_str(" 0\n");
        // Watches of deleted clauses are dropped lazily during propagation.
    }

    fn luby(mut i: u64) -> u64 {
        // 1, 1, 2, 1, 1, 2, 4, ...
        let mut size = 1u64;
        let mut seq = 0u32;
        while size < i + 1 {
            seq += 1;
            size = 2 * size + 1;
        }
        while size - 1 != i {
            size = (size - 1) >> 1;
            seq -= 1;
            i %= size;
        }
        1u64 << seq
    }

    /// Decide the formula.
    pub fn solve(&mut self) -> Outcome {
        if self.refuted {
            if let Some(hints) = self.early.take() {
                self.emit(&[], &hints);
            }
            return Outcome::Unsat;
        }
        if let Some(c) = self.propagate() {
            self.refute(c);
            return Outcome::Unsat;
        }
        self.prove_units();
        let mut conflicts_until_restart = 100 * Self::luby(self.stats.restarts);
        let mut next_reduce = 4000u64;
        loop {
            if let Some(conflict) = self.propagate() {
                self.stats.conflicts += 1;
                if self.conflict_budget.is_some_and(|b| self.stats.conflicts > b) {
                    return Outcome::Unknown;
                }
                if self.trail_lim.is_empty() {
                    self.refute(conflict);
                    return Outcome::Unsat;
                }
                let (learnt, back, hints) = self.analyze(conflict);
                let id = self.emit(&learnt, &hints);
                self.stats.learnt += 1;
                self.backtrack(back);
                if learnt.len() == 1 {
                    self.unit_id[learnt[0].var() as usize] = id;
                    self.enqueue(learnt[0], NO_REASON);
                } else {
                    let lbd = self.lbd(&learnt);
                    let c = self.attach(&learnt, id, true, lbd);
                    self.enqueue(learnt[0], c);
                }
                self.var_inc /= 0.95;
                if self.trail_lim.is_empty() {
                    if let Some(c) = self.propagate() {
                        self.refute(c);
                        return Outcome::Unsat;
                    }
                    self.prove_units();
                }
                conflicts_until_restart = conflicts_until_restart.saturating_sub(1);
                continue;
            }
            if self.trail_lim.is_empty() {
                self.prove_units();
            }
            if conflicts_until_restart == 0 {
                self.stats.restarts += 1;
                conflicts_until_restart = 100 * Self::luby(self.stats.restarts);
                self.backtrack(0);
                if self.stats.conflicts >= next_reduce {
                    next_reduce = self.stats.conflicts + 4000 + 300 * self.stats.restarts;
                    self.reduce();
                }
                continue;
            }
            // Decide.
            let mut next = None;
            while let Some(v) = self.heap_pop() {
                if self.value[v as usize] == UNDEF {
                    next = Some(v);
                    break;
                }
            }
            let Some(v) = next else {
                let model = self.value.iter().map(|&x| x == TRUE).collect();
                return Outcome::Sat(model);
            };
            self.stats.decisions += 1;
            self.trail_lim.push(self.trail.len());
            self.enqueue(Lit::new(v, !self.phase[v as usize]), NO_REASON);
        }
    }

    /// The formula in DIMACS CNF, clause IDs 1.. in the order they were added.
    pub fn dimacs(&self) -> String {
        let mut s = String::with_capacity(self.original.len() * 12);
        writeln!(s, "p cnf {} {}", self.num_vars, self.original.len()).unwrap();
        for c in &self.original {
            for l in c {
                write!(s, "{} ", l.dimacs()).unwrap();
            }
            s.push_str("0\n");
        }
        s
    }

    /// The LRAT proof written so far. Complete once `solve` returned `Unsat`.
    pub fn proof(&self) -> &str {
        &self.proof
    }

    /// Does `model` satisfy every clause of the formula?
    pub fn model_satisfies(&self, model: &[bool]) -> bool {
        self.original.iter().all(|c| c.iter().any(|l| model[l.var() as usize] != l.is_neg()))
    }
}
