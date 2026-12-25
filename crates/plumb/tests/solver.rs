//! The solver against brute force, and its proofs against the checker.

use kit::Rng;
use plumb::{solve_checked, Checked, Lit, Outcome, Solver};

fn brute_force(n: u32, clauses: &[Vec<Lit>]) -> bool {
    (0..1u64 << n).any(|m| {
        clauses.iter().all(|c| c.iter().any(|l| ((m >> l.var()) & 1 == 1) != l.is_neg()))
    })
}

fn random_cnf(r: &mut Rng, n: u32, m: usize, k: usize, short: bool) -> Vec<Vec<Lit>> {
    (0..m)
        .map(|_| {
            let len = if short && r.chance(1, 8) { r.range(1, 2) as usize } else { k };
            (0..len).map(|_| Lit::new(r.below(n as u64) as u32, r.chance(1, 2))).collect()
        })
        .collect()
}

#[test]
fn agrees_with_brute_force_and_every_answer_checks() {
    let mut r = Rng::new(0x5A7);
    let mut checked = Checked::default();
    let rounds = kit::sized(4000, 600);
    for round in 0..rounds {
        let n = r.range(1, 14) as u32;
        // Around the satisfiability threshold, so both answers are common.
        let m = (n as f64 * (3.0 + r.below(30) as f64 / 10.0)) as usize;
        let cnf = random_cnf(&mut r, n, m, 3, true);
        let mut s = Solver::new(n);
        for c in &cnf {
            s.add_clause(c);
        }
        let expect = brute_force(n, &cnf);
        let got = solve_checked(&mut s, &mut checked).unwrap_or_else(|e| panic!("round {round}: {e}"));
        assert_eq!(got.is_some(), expect, "round {round}: n={n} m={m}");
    }
    println!("{rounds} formulas: {} satisfiable (models checked), {} unsatisfiable (proofs checked)", checked.sat, checked.unsat);
    assert!(checked.sat > rounds / 10 && checked.unsat > rounds / 10);
}

/// Pigeonhole: n+1 pigeons do not fit in n holes. Small to state, hard to
/// refute; the proofs are long and every step is checked.
fn pigeonhole(holes: u32) -> Solver {
    let pigeons = holes + 1;
    let var = |p: u32, h: u32| p * holes + h;
    let mut s = Solver::new(pigeons * holes);
    for p in 0..pigeons {
        let c: Vec<Lit> = (0..holes).map(|h| Lit::pos(var(p, h))).collect();
        s.add_clause(&c);
    }
    for h in 0..holes {
        for a in 0..pigeons {
            for b in a + 1..pigeons {
                s.add_clause(&[Lit::new(var(a, h), true), Lit::new(var(b, h), true)]);
            }
        }
    }
    s
}

#[test]
fn pigeonhole_is_refuted_with_a_checked_proof() {
    let mut checked = Checked::default();
    for holes in 2..=kit::sized(7, 5) as u32 {
        let mut s = pigeonhole(holes);
        let r = solve_checked(&mut s, &mut checked).unwrap();
        assert!(r.is_none(), "{} pigeons in {holes} holes", holes + 1);
        println!(
            "{} pigeons, {holes} holes: {} conflicts, proof {} bytes",
            holes + 1,
            s.stats.conflicts,
            s.proof().len()
        );
    }
    assert!(checked.lemmas > 100);
}

#[test]
fn larger_random_formulas() {
    // Too big for brute force: the answer is trusted only through the
    // model check or the proof check inside `solve_checked`.
    let mut r = Rng::new(77);
    let mut checked = Checked::default();
    for _ in 0..kit::sized(40, 8) {
        let n = r.range(60, 140) as u32;
        // Pure 3-SAT around the threshold ratio of about 4.26.
        let m = (n as f64 * (3.9 + r.below(8) as f64 / 10.0)) as usize;
        let cnf = random_cnf(&mut r, n, m, 3, false);
        let mut s = Solver::new(n);
        for c in &cnf {
            s.add_clause(c);
        }
        solve_checked(&mut s, &mut checked).unwrap();
    }
    println!("{checked:?}");
    assert!(checked.sat > 0 && checked.unsat > 0);
}

#[test]
fn trivial_cases() {
    // No clauses: satisfiable.
    assert!(matches!(Solver::new(3).solve(), Outcome::Sat(_)));
    // A budget of zero conflicts gives up on anything that needs a conflict.
    let mut s = pigeonhole(5);
    s.conflict_budget = Some(0);
    assert_eq!(s.solve(), Outcome::Unknown);
    // The empty clause.
    let mut s = Solver::new(1);
    s.add_clause(&[]);
    assert_eq!(s.solve(), Outcome::Unsat);
    // Two contradicting units: refuted while adding, with a proof.
    let mut s = Solver::new(2);
    s.add_clause(&[Lit::pos(0)]);
    s.add_clause(&[Lit::new(0, true)]);
    let mut c = Checked::default();
    assert!(solve_checked(&mut s, &mut c).unwrap().is_none());
    // Tautologies and duplicate literals are harmless.
    let mut s = Solver::new(2);
    s.add_clause(&[Lit::pos(0), Lit::new(0, true)]);
    s.add_clause(&[Lit::pos(1), Lit::pos(1)]);
    let m = solve_checked(&mut s, &mut c).unwrap().unwrap();
    assert!(m[1]);
    // A chain of implications ending in a contradiction, all at level 0.
    let mut s = Solver::new(5);
    s.add_clause(&[Lit::pos(0)]);
    for i in 0..4 {
        s.add_clause(&[Lit::new(i, true), Lit::pos(i + 1)]);
    }
    s.add_clause(&[Lit::new(4, true)]);
    assert!(solve_checked(&mut s, &mut c).unwrap().is_none());
}

/// The checker is what is trusted, so show it rejects a tampered proof.
#[test]
fn a_tampered_proof_is_rejected() {
    let mut s = pigeonhole(4);
    assert_eq!(s.solve(), Outcome::Unsat);
    let cnf = s.dimacs();
    let proof = s.proof().to_string();
    plumbcheck::check_files(&cnf, &proof).expect("the genuine proof checks");
    let lines: Vec<&str> = proof.lines().collect();
    let mut r = Rng::new(9);
    let mut rejected = 0;
    let trials = 200;
    for _ in 0..trials {
        let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        let i = r.below(out.len() as u64) as usize;
        let mut toks: Vec<String> = out[i].split_whitespace().map(String::from).collect();
        if toks.get(1).map(String::as_str) == Some("d") {
            continue;
        }
        match r.below(3) {
            // Drop one hint.
            0 => {
                let zero = toks.iter().position(|t| t == "0").unwrap();
                if toks.len() - zero > 3 {
                    let k = zero + 1 + r.below((toks.len() - zero - 2) as u64) as usize;
                    toks.remove(k);
                } else {
                    continue;
                }
            }
            // Flip the sign of one literal of the lemma.
            1 => {
                let zero = toks.iter().position(|t| t == "0").unwrap();
                if zero > 1 {
                    let k = 1 + r.below((zero - 1) as u64) as usize;
                    let v: i32 = toks[k].parse().unwrap();
                    toks[k] = (-v).to_string();
                } else {
                    continue;
                }
            }
            // Remove one literal of the lemma (a stronger, unjustified claim).
            _ => {
                let zero = toks.iter().position(|t| t == "0").unwrap();
                if zero > 2 {
                    toks.remove(1 + r.below((zero - 1) as u64) as usize);
                } else {
                    continue;
                }
            }
        }
        out[i] = toks.join(" ");
        if plumbcheck::check_files(&cnf, &(out.join("\n") + "\n")).is_err() {
            rejected += 1;
        }
    }
    println!("{rejected} of the tampered proofs rejected");
    // A dropped hint can leave a proof valid (propagation may not need it),
    // and a flipped or removed literal can produce another true lemma. Most
    // tampering must still be caught.
    assert!(rejected > trials / 3, "only {rejected} rejected");
}
