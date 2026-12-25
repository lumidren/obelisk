//! Do the proofs and the lockstep comparison have teeth?
//!
//! Deliberate bugs are injected into the design, one at a time, by changing
//! one node of the hardware description: an AND becomes an OR, a multiplexer
//! swaps its arms, a constant loses a bit, a comparison changes kind. Each
//! mutant is then put through both nets:
//!
//! * the proofs: is every security property still proven?
//! * lockstep: do the directed programs and a few random programs still
//!   match the reference model?
//!
//! The score is published as it comes out, escapes included. An escaped
//! mutant is either a bug neither net looks at, or not a bug at all (the
//! changed logic may be unreachable or redundant). They are listed, not
//! explained away.

#[path = "../../menhir/tests/common/mod.rs"]
mod common;

use common::Lockstep;
use kit::{Json, Rng};
use menhir::Cfg;
use plumb::Checked;
use quarry::{Design, Netlist, NodeId, Op};
use std::collections::HashSet;
use std::sync::Arc;
use testprogs::random::{self, RandProg, CODE_BASE, DATA_BASE};

/// Change one node into a different, still well-formed node.
fn mutate(d: &Design, i: usize, r: &mut Rng) -> Option<(Design, String)> {
    use Op::*;
    let n = &d.nodes[i];
    let w = n.w as u32;
    let wd = |x: NodeId| d.nodes[x as usize].w as u32;
    let new = match n.op {
        And(a, b) => *r.pick(&[Or(a, b), Xor(a, b)]),
        Or(a, b) => *r.pick(&[And(a, b), Xor(a, b)]),
        Xor(a, b) => *r.pick(&[Or(a, b), And(a, b)]),
        Add(a, b) => Sub(a, b),
        Sub(a, b) => Add(a, b),
        Eq(a, b) => Ltu(a, b),
        Ltu(a, b) => *r.pick(&[Lts(a, b), Eq(a, b), Ltu(b, a)]),
        Lts(a, b) => *r.pick(&[Ltu(a, b), Lts(b, a)]),
        Shl(a, b) => Shr(a, b),
        Shr(a, b) => *r.pick(&[Shl(a, b), Sra(a, b)]),
        Sra(a, b) => Shr(a, b),
        Mux(s, a, b) => Mux(s, b, a),
        Not(a) => Buf(a),
        Const(v) => Const(v ^ (1 << r.below(w as u64))),
        Slice(a, lo) => {
            if lo > 0 {
                Slice(a, lo - 1)
            } else if lo + w < wd(a) {
                Slice(a, lo + 1)
            } else {
                return None;
            }
        }
        RedOr(a) => RedAnd(a),
        RedAnd(a) => RedOr(a),
        RedXor(a) => RedOr(a),
        Zext(a) => Sext(a),
        Sext(a) => Zext(a),
        Cat(a, b) if wd(a) == wd(b) => Cat(b, a),
        _ => return None,
    };
    let mut m = d.clone();
    let what = format!("{} at {}: {} -> {}", d.name_of(i as NodeId), d.loc_of(i as NodeId), n.op.mnemonic(), new.mnemonic());
    m.nodes[i].op = new;
    Some((m, what))
}

/// The combinational fan-in of the named signals, stopping at state.
fn cone(d: &Design, roots: &[&str]) -> Vec<usize> {
    let mut seen = HashSet::new();
    let mut stack: Vec<NodeId> =
        roots.iter().map(|n| d.find(n).unwrap_or_else(|| panic!("no signal '{n}'")).id()).collect();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        let (ops, n) = d.nodes[id as usize].op.operands();
        stack.extend(&ops[..n]);
    }
    let mut v: Vec<usize> = seen.into_iter().map(|x| x as usize).collect();
    v.sort();
    v
}

/// Nodes of the processor core and the safety devices.
fn core_nodes(d: &Design) -> Vec<usize> {
    (0..d.nodes.len())
        .filter(|&i| {
            let scope = &d.scopes[d.nodes[i].scope as usize];
            let top = scope.split('.').next().unwrap_or("");
            matches!(top, "" | "fetch" | "decode" | "ex" | "mem" | "wdt" | "out" | "sysctl" | "timer")
        })
        .collect()
}

/// First property that is no longer proven, if any.
fn proofs_catch(m: &Design) -> Option<String> {
    let nl = Netlist::lower(m);
    for spec in proofs::all() {
        let problem = (spec.build)(m, &nl).with_budget(60_000);
        let mut c = Checked::default();
        match problem.prove(spec.max_k, &mut c) {
            Ok(v) if v.is_proven() => {}
            Ok(v) => return Some(format!("{} {}", spec.id, v.label())),
            Err(e) => return Some(format!("{} ({e})", spec.id)),
        }
    }
    None
}

struct Programs {
    directed: Vec<(String, Vec<u32>, u32)>,
    stub: Vec<u32>,
    random: Vec<RandProg>,
}

fn programs() -> Programs {
    Programs {
        directed: testprogs::all()
            .iter()
            .enumerate()
            .map(|(i, t)| (t.name.to_string(), t.assemble().words, i as u32 + 1))
            .collect(),
        stub: random::stub_rom().words,
        random: (0..kit::sized(6, 3)).map(|s| random::generate(9000 + s, 260)).collect(),
    }
}

/// What lockstep reports for this design, if anything.
fn lockstep_catches(cfg: &Cfg, m: &Arc<Design>, p: &Programs) -> Option<String> {
    let mut ls = Lockstep::from_design(cfg, m.clone());
    for (name, rom, code) in &p.directed {
        ls.set_rom(rom);
        match ls.run_to_halt(20_000) {
            Ok(c) if c == *code => {}
            Ok(c) => return Some(format!("{name}: halt code {c}")),
            Err(e) => return Some(format!("{name}: {}", e.lines().next().unwrap_or(""))),
        }
        for _ in 0..4 {
            if let Err(e) = ls.cycle() {
                return Some(format!("{name}: {}", e.lines().next().unwrap_or("")));
            }
        }
        if let Err(e) = ls.compare_state() {
            return Some(format!("{name}: final state: {e}"));
        }
    }
    ls.set_rom(&p.stub);
    for rp in &p.random {
        ls.reset();
        for (i, (&word, &tag)) in rp.code.iter().zip(&rp.code_tags).enumerate() {
            ls.load_ram(CODE_BASE + 4 * i as u32, &[word], tag);
        }
        for (i, &(word, tag)) in rp.data.iter().enumerate() {
            ls.load_ram(DATA_BASE + 4 * i as u32, &[word], tag);
        }
        for _ in 0..9000 {
            if ls.soc.halted().is_some() {
                break;
            }
            if let Err(e) = ls.cycle() {
                return Some(format!("random {}: {}", rp.seed, e.lines().next().unwrap_or("")));
            }
        }
        if let Err(e) = ls.compare_state() {
            return Some(format!("random {}: final state: {e}", rp.seed));
        }
    }
    None
}

#[derive(Default)]
struct Score {
    total: u64,
    by_proofs: u64,
    by_lockstep: u64,
    by_either: u64,
    escaped: Vec<String>,
}

fn campaign(cfg: &Cfg, d: &Design, pool: &[usize], count: u64, seed: u64, p: &Programs) -> Score {
    let mut r = Rng::new(seed);
    let mut s = Score::default();
    let mut tried = HashSet::new();
    while s.total < count {
        let i = *r.pick(pool);
        let Some((m, what)) = mutate(d, i, &mut r) else { continue };
        if !tried.insert(what.clone()) {
            continue;
        }
        let proof = proofs_catch(&m);
        let lock = lockstep_catches(cfg, &Arc::new(m), p);
        s.total += 1;
        s.by_proofs += proof.is_some() as u64;
        s.by_lockstep += lock.is_some() as u64;
        if proof.is_some() || lock.is_some() {
            s.by_either += 1;
        } else {
            s.escaped.push(what);
        }
    }
    s
}

#[test]
fn the_unmutated_design_passes_both_nets() {
    let cfg = Cfg::default();
    let d = menhir::build(&cfg, &[]);
    assert_eq!(proofs_catch(&d), None);
    assert_eq!(lockstep_catches(&cfg, &Arc::new(d), &programs()), None);
}

#[test]
fn injected_bugs_are_caught() {
    let cfg = Cfg::default();
    let d = menhir::build(&cfg, &[]);
    let p = programs();

    // Campaign A: the logic that decides whether something may commit.
    let security = cone(
        &d,
        &[
            "mem.tag_ok", "mem.pmp_ok", "mem.eff_m", "mem.access_fault", "mem.mem_exc", "mem.commit",
            "mem.trap", "mem.ram_we", "mem.mmio_we", "mem.mmio_re", "mem.rd_we", "mem.csr_we",
            "mem.do_mret", "mem.new_tag", "decode.exc", "decode.cause", "wdt.timeout", "wdt.kick",
            "wdt.set_period", "out.pins", "sysctl.devtags", "safe_active",
        ],
    );
    // Campaign B: anywhere in the core.
    let core = core_nodes(&d);
    println!("{} nodes in the security cone, {} in the core", security.len(), core.len());

    let a = campaign(&cfg, &d, &security, kit::sized(80, 10), 0xA, &p);
    let b = campaign(&cfg, &d, &core, kit::sized(80, 10), 0xB, &p);
    for (name, s) in [("security logic", &a), ("whole core", &b)] {
        println!(
            "{name}: {} mutants, {} caught by proofs, {} by lockstep, {} by either, {} escaped",
            s.total,
            s.by_proofs,
            s.by_lockstep,
            s.by_either,
            s.escaped.len()
        );
        for e in &s.escaped {
            println!("  escaped: {e}");
        }
    }
    // The nets must catch the great majority; the exact score is published.
    assert!(a.by_either * 100 >= a.total * 80, "security logic: {} of {}", a.by_either, a.total);
    assert!(b.by_either * 100 >= b.total * 80, "whole core: {} of {}", b.by_either, b.total);
    assert!(a.by_proofs * 2 >= a.total, "the proofs alone should catch most security-logic bugs");

    if !kit::fast_mode() {
        kit::write_results(
            "mutation",
            &[
                ("security_mutants", Json::from(a.total)),
                ("security_caught_by_proofs", Json::from(a.by_proofs)),
                ("security_caught_by_lockstep", Json::from(a.by_lockstep)),
                ("security_caught", Json::from(a.by_either)),
                ("security_escaped", Json::from(a.escaped.len())),
                ("core_mutants", Json::from(b.total)),
                ("core_caught_by_proofs", Json::from(b.by_proofs)),
                ("core_caught_by_lockstep", Json::from(b.by_lockstep)),
                ("core_caught", Json::from(b.by_either)),
                ("core_escaped", Json::from(b.escaped.len())),
            ],
        );
        let mut text = String::from(
            "Mutants that neither the proofs nor lockstep caught. Written by crates/proofs/tests/mutation.rs.\n\
             Each line: signal, source location, the change.\n\n[security logic]\n",
        );
        for e in &a.escaped {
            text.push_str(e);
            text.push('\n');
        }
        text.push_str("\n[whole core]\n");
        for e in &b.escaped {
            text.push_str(e);
            text.push('\n');
        }
        std::fs::write(kit::repo_root().join("results/mutation_escaped.txt"), text).unwrap();
    }
}

/// Development aid: describe and test one node. Run with
/// `OBELISK_NODE=436 cargo test -p proofs --test mutation probe -- --nocapture --ignored`.
#[test]
#[ignore]
fn probe() {
    let cfg = Cfg::default();
    let d = menhir::build(&cfg, &[]);
    let i: usize = std::env::var("OBELISK_NODE").expect("OBELISK_NODE").parse().unwrap();
    let n = &d.nodes[i];
    println!("node {i}: {:?} width {} scope '{}' at {}", n.op, n.w, d.scopes[n.scope as usize], d.loc_of(i as u32));
    let p = programs();
    for seed in 0..6 {
        let mut r = Rng::new(seed);
        if let Some((m, what)) = mutate(&d, i, &mut r) {
            println!("{what}: now {:?}", m.nodes[i].op);
            println!("  proofs: {:?}", proofs_catch(&m));
            println!("  lockstep: {:?}", lockstep_catches(&cfg, &Arc::new(m), &p));
        }
    }
}
