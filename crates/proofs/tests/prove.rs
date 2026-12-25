//! Prove the security properties on the gate netlist of the real SoC.
//!
//! The design is built at its full size. Every UNSAT result behind a verdict
//! has had its proof accepted by `plumbcheck`.

use kit::Json;
use menhir::Cfg;
use plumb::mc::Verdict;
use plumb::Checked;
use quarry::Netlist;

#[test]
fn security_properties_of_the_soc() {
    let d = menhir::build(&Cfg::default(), &[]);
    let nl = Netlist::lower(&d);
    let st = nl.stats();
    println!("netlist: {} gates, {} flip-flops", st.logic, st.dff);
    let mut total = Checked::default();
    let mut results: Vec<(String, Json)> = Vec::new();
    let mut failed = Vec::new();
    let mut proven = 0u64;
    println!("{:<14} {:<28} {:>6} {:>9} {:>10} {:>8}", "property", "verdict", "UNSAT", "clauses", "proof kB", "seconds");
    // OBELISK_ONLY=C2 restricts a run to properties whose ID starts with C2.
    let only = std::env::var("OBELISK_ONLY").ok();
    let skip = std::env::var("OBELISK_SKIP").ok();
    for spec in proofs::all() {
        if only.as_ref().is_some_and(|o| !spec.id.starts_with(o.as_str())) {
            continue;
        }
        if skip.as_ref().is_some_and(|o| spec.id.starts_with(o.as_str())) {
            continue;
        }
        let problem = (spec.build)(&d, &nl);
        let mut c = Checked::default();
        let start = std::time::Instant::now();
        let verdict = problem.prove(spec.max_k, &mut c).unwrap_or_else(|e| panic!("{}: {e}", spec.id));
        let secs = start.elapsed().as_secs_f64();
        println!(
            "{:<14} {:<28} {:>6} {:>9} {:>10} {:>8.1}",
            spec.id,
            verdict.label(),
            c.unsat,
            c.clauses,
            c.proof_bytes / 1024,
            secs
        );
        match &verdict {
            Verdict::Proven { k } => {
                proven += 1;
                results.push((format!("{}_depth", spec.id.replace('-', "_")), Json::from(*k)));
            }
            Verdict::Bounded { step_trace, .. } => {
                if let Some(t) = step_trace {
                    println!("induction step fails from this state:\n{t}");
                }
                failed.push(format!("{}: {}", spec.id, verdict.label()));
            }
            Verdict::Falsified(t) => {
                println!("{t}");
                failed.push(format!("{}: {}", spec.id, verdict.label()));
            }
        }
        results.push((format!("{}_verdict", spec.id.replace('-', "_")), Json::from(verdict.label())));
        total.add(&c);
    }
    println!(
        "{proven} properties proven; {} UNSAT results, each with a checked proof ({} lemmas, {} hints, {} kB)",
        total.unsat,
        total.lemmas,
        total.hints,
        total.proof_bytes / 1024
    );
    assert!(failed.is_empty(), "not proven: {failed:?}");
    if !kit::fast_mode() && only.is_none() && skip.is_none() {
        results.push(("properties".into(), Json::from(proofs::all().len())));
        results.push(("properties_proven".into(), Json::from(proven)));
        results.push(("unsat_results_checked".into(), Json::from(total.unsat)));
        results.push(("proof_lemmas".into(), Json::from(total.lemmas)));
        results.push(("proof_hints".into(), Json::from(total.hints)));
        results.push(("proof_bytes".into(), Json::from(total.proof_bytes)));
        results.push(("formula_clauses".into(), Json::from(total.clauses)));
        let refs: Vec<(&str, Json)> = results.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
        kit::write_results("proofs", &refs);
    }
}
