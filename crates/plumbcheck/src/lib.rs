//! `plumbcheck`: a checker for LRAT proofs of unsatisfiability.
//!
//! The solver (`plumb`) is large and clever. This is small and plain. When
//! the solver says a formula has no solution it must hand over a proof: a
//! list of derived clauses, each with the IDs of the earlier clauses that
//! justify it. The checker replays each justification by unit propagation
//! over exactly those clauses. If the proof ends in the empty clause, the
//! formula is unsatisfiable, and the only code that has to be right for that
//! conclusion is in this file.
//!
//! Formats are the standard ones, so any other LRAT checker can re-check the
//! same files: the formula in DIMACS CNF, the proof in LRAT text
//! (`id literals 0 hints 0` to add a clause, `id d ids 0` to delete).
//! RAT steps (negative hints) are not used by the solver and are rejected.
//!
//! What a pass does **not** show: that the formula says what was meant. The
//! translation from a hardware netlist and a property into CNF lives in
//! `plumb` and is trusted, not checked.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cnf {
    pub num_vars: u32,
    pub clauses: Vec<Vec<i32>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Stats {
    /// Clauses derived by the proof.
    pub lemmas: u64,
    /// Justifying clause references followed.
    pub hints: u64,
    pub deletions: u64,
}

/// Parse DIMACS CNF.
pub fn parse_dimacs(text: &str) -> Result<Cnf, String> {
    let mut num_vars = None;
    let mut declared = 0usize;
    let mut clauses = Vec::new();
    let mut cur: Vec<i32> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('c') {
            continue;
        }
        if line.starts_with('p') {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() != 4 || parts[1] != "cnf" {
                return Err(format!("line {}: bad problem line", n + 1));
            }
            num_vars = Some(parts[2].parse::<u32>().map_err(|_| format!("line {}: bad variable count", n + 1))?);
            declared = parts[3].parse::<usize>().map_err(|_| format!("line {}: bad clause count", n + 1))?;
            continue;
        }
        let nv = num_vars.ok_or_else(|| format!("line {}: clause before the problem line", n + 1))?;
        for tok in line.split_whitespace() {
            let lit: i32 = tok.parse().map_err(|_| format!("line {}: bad literal '{tok}'", n + 1))?;
            if lit == 0 {
                clauses.push(std::mem::take(&mut cur));
            } else {
                if lit.unsigned_abs() > nv {
                    return Err(format!("line {}: literal {lit} exceeds {nv} variables", n + 1));
                }
                cur.push(lit);
            }
        }
    }
    if !cur.is_empty() {
        return Err("last clause is not terminated by 0".into());
    }
    let num_vars = num_vars.ok_or("no problem line")?;
    if clauses.len() != declared {
        return Err(format!("{} clauses declared, {} found", declared, clauses.len()));
    }
    Ok(Cnf { num_vars, clauses })
}

/// Check that `proof` (LRAT text) derives the empty clause from `cnf`.
///
/// The original clauses have IDs 1, 2, ... in file order. `Ok` means the
/// formula is unsatisfiable.
pub fn check(cnf: &Cnf, proof: &str) -> Result<Stats, String> {
    // Clause store, indexed by ID. `None` is an ID never defined or deleted.
    let mut store: Vec<Option<Vec<i32>>> = Vec::with_capacity(cnf.clauses.len() + 1);
    store.push(None);
    for c in &cnf.clauses {
        if c.is_empty() {
            return Ok(Stats::default()); // an empty clause in the input needs no proof
        }
        store.push(Some(c.clone()));
    }
    // Truth value per variable: 0 unassigned, 1 true, -1 false.
    let mut value: Vec<i8> = vec![0; cnf.num_vars as usize + 1];
    let mut touched: Vec<usize> = Vec::new();
    let mut stats = Stats::default();
    let mut last_id = cnf.clauses.len() as u64;

    for (n, line) in proof.lines().enumerate() {
        let at = |msg: String| format!("proof line {}: {msg}", n + 1);
        let mut toks = line.split_whitespace();
        let Some(first) = toks.next() else { continue };
        if first == "c" {
            continue;
        }
        let id: u64 = first.parse().map_err(|_| at(format!("bad clause ID '{first}'")))?;
        let rest: Vec<&str> = toks.collect();

        if rest.first() == Some(&"d") {
            for tok in &rest[1..] {
                let d: usize = tok.parse().map_err(|_| at(format!("bad ID '{tok}'")))?;
                if d == 0 {
                    break;
                }
                match store.get_mut(d) {
                    Some(slot @ Some(_)) => *slot = None,
                    _ => return Err(at(format!("deletes clause {d}, which does not exist"))),
                }
                stats.deletions += 1;
            }
            continue;
        }

        if id <= last_id {
            return Err(at(format!("clause ID {id} is not larger than {last_id}")));
        }
        let mut nums = Vec::with_capacity(rest.len());
        for tok in &rest {
            nums.push(tok.parse::<i64>().map_err(|_| at(format!("bad number '{tok}'")))?);
        }
        let split = nums.iter().position(|&x| x == 0).ok_or_else(|| at("missing 0 after the literals".into()))?;
        let lits: Vec<i32> = nums[..split].iter().map(|&x| x as i32).collect();
        let hints = &nums[split + 1..];
        if hints.last() != Some(&0) {
            return Err(at("missing 0 after the hints".into()));
        }
        let hints = &hints[..hints.len() - 1];

        // Assume every literal of the new clause is false.
        let mut tautology = false;
        for &l in &lits {
            let v = l.unsigned_abs() as usize;
            if l == 0 || v > cnf.num_vars as usize {
                return Err(at(format!("literal {l} is out of range")));
            }
            let want: i8 = if l > 0 { -1 } else { 1 };
            if value[v] == -want {
                tautology = true; // the clause holds both l and its negation
            } else if value[v] == 0 {
                value[v] = want;
                touched.push(v);
            }
        }

        // Follow the hints: each must be unit under the assignment so far,
        // and the last one used must be falsified.
        let mut conflict = tautology;
        if !conflict {
            for &h in hints {
                if h <= 0 {
                    return Err(at(format!("hint {h}: RAT steps are not supported")));
                }
                stats.hints += 1;
                let clause = store
                    .get(h as usize)
                    .and_then(|c| c.as_ref())
                    .ok_or_else(|| at(format!("hint {h} names a clause that does not exist")))?;
                let mut unit: i32 = 0;
                let mut open = 0;
                for &l in clause {
                    let v = l.unsigned_abs() as usize;
                    let val = if l > 0 { value[v] } else { -value[v] };
                    if val > 0 {
                        return Err(at(format!("hint {h} is already satisfied, so it justifies nothing")));
                    }
                    if val == 0 && l != unit {
                        open += 1;
                        unit = l;
                    }
                }
                match open {
                    0 => {
                        conflict = true;
                        break;
                    }
                    1 => {
                        let v = unit.unsigned_abs() as usize;
                        value[v] = if unit > 0 { 1 } else { -1 };
                        touched.push(v);
                    }
                    _ => return Err(at(format!("hint {h} is not unit: {open} literals are undecided"))),
                }
            }
        }
        for v in touched.drain(..) {
            value[v] = 0;
        }
        if !conflict {
            return Err(at(format!("clause {id} does not follow from its hints")));
        }

        stats.lemmas += 1;
        last_id = id;
        if lits.is_empty() {
            return Ok(stats);
        }
        let idx = id as usize;
        if store.len() <= idx {
            store.resize(idx + 1, None);
        }
        store[idx] = Some(lits);
    }
    Err("the proof ends without deriving the empty clause".into())
}

/// Parse and check in one call.
pub fn check_files(cnf_text: &str, proof_text: &str) -> Result<Stats, String> {
    let cnf = parse_dimacs(cnf_text)?;
    check(&cnf, proof_text)
}

#[cfg(test)]
mod tests {
    use super::*;

    // (a or b)(not a or b)(a or not b)(not a or not b): unsatisfiable.
    const CNF: &str = "p cnf 2 4\n1 2 0\n-1 2 0\n1 -2 0\n-1 -2 0\n";

    #[test]
    fn accepts_a_correct_proof() {
        // 5: b, from clauses 1 and 2.  6: empty, from 5, 3, 4.
        let s = check_files(CNF, "5 2 0 1 2 0\n6 0 5 3 4 0\n").unwrap();
        assert_eq!(s.lemmas, 2);
        assert_eq!(s.hints, 5);
    }

    #[test]
    fn rejects_wrong_proofs() {
        let cases: &[(&str, &str)] = &[
            ("5 2 0 1 0\n6 0 5 3 4 0\n", "does not follow"),      // b needs both clauses
            ("5 2 0 2 1 0\n6 0 5 3 0\n", "does not follow"),      // empty clause one hint short
            ("5 0 1 0\n", "not unit"),                            // the hint does not propagate
            ("5 2 0 1 2 0\n", "without deriving the empty clause"),
            ("5 2 0 1 9 0\n", "does not exist"),
            ("5 2 0 1 -2 0\n", "RAT"),
            ("3 2 0 1 2 0\n", "not larger"),
            ("5 3 0 1 2 0\n", "out of range"),
            ("5 2 0 1 2\n", "missing 0 after the hints"),
            ("5 2 1 2 0\n", "missing 0 after the hints"),
            ("5 d 1 0\n6 2 0 1 2 0\n", "does not exist"),         // uses a deleted clause
            ("5 d 7 0\n", "does not exist"),
            ("", "without deriving"),
        ];
        for (proof, want) in cases {
            let e = check_files(CNF, proof).unwrap_err();
            assert!(e.contains(want), "proof {proof:?}: wanted '{want}' in '{e}'");
        }
    }

    #[test]
    fn a_satisfied_hint_is_rejected() {
        // Clause 5 is (b). Deriving (b or a) with hint 1 = (a or b): under
        // not-b, not-a, clause 1 is falsified: fine. But listing 5 after an
        // assignment that makes it true is an error.
        let e = check_files(CNF, "5 2 0 1 2 0\n6 1 0 5 5 0\n").unwrap_err();
        assert!(e.contains("already satisfied"), "{e}");
    }

    #[test]
    fn a_satisfiable_formula_cannot_be_refuted() {
        let cnf = "p cnf 2 3\n1 2 0\n-1 2 0\n1 -2 0\n"; // a = b = true
        for proof in ["4 0 1 2 3 0\n", "4 -2 0 1 0\n5 0 4 3 2 0\n", "4 2 0 1 2 0\n5 0 4 3 0\n"] {
            assert!(check_files(cnf, proof).is_err(), "accepted {proof:?}");
        }
    }

    #[test]
    fn deletion_and_tautologies() {
        let s = check_files(CNF, "5 2 0 1 2 0\n5 d 1 2 0\n6 1 -1 0 0\n7 0 5 3 4 0\n").unwrap();
        assert_eq!(s.deletions, 2);
        assert_eq!(s.lemmas, 3);
    }

    #[test]
    fn dimacs_errors() {
        assert!(parse_dimacs("1 2 0\n").is_err());
        assert!(parse_dimacs("p cnf 2 2\n1 2 0\n").is_err());
        assert!(parse_dimacs("p cnf 2 1\n1 3 0\n").is_err());
        assert!(parse_dimacs("p cnf 2 1\n1 2\n").is_err());
        let c = parse_dimacs("c hello\np cnf 3 2\n1 -2\n 3 0 2 0\n").unwrap();
        assert_eq!(c.clauses, vec![vec![1, -2, 3], vec![2]]);
    }

    #[test]
    fn an_empty_input_clause_is_already_a_refutation() {
        assert!(check_files("p cnf 1 1\n0\n", "").is_ok());
    }
}
