//! Claim C7: the fast simulation, the gate netlist and the re-parsed Verilog
//! are the same design.
//!
//! Strength: tested. Each check drives two forms of a design with the same
//! random and corner stimulus and compares every comparable signal in every
//! cycle. The last tests inject deliberate bugs to show the checks can fail.

use kit::{Json, Rng};
use quarry::equiv::{check_designs, check_gates, structure_diff, verilog_pairs};
use quarry::gate::{Gate, TRUE};
use quarry::{examples, fuzz, verilog, vparse, Design, Netlist};
use std::sync::Arc;

/// Emit Verilog, read it back, and return the parsed design.
fn round_trip(d: &Design) -> (verilog::VerilogOut, Design) {
    let v = verilog::emit(d);
    let files = v.files.clone();
    let lookup = move |name: &str| files.iter().find(|(n, _)| n == name).map(|(_, t)| t.clone());
    let parsed = vparse::parse(&v.text, "emitted.v", &lookup)
        .unwrap_or_else(|e| panic!("design {}: emitted Verilog does not parse: {e}\n{}", d.name, v.text));
    (v, parsed)
}

/// Run all three comparisons on one design. Returns the comparison count.
fn check_all(d: Design, cycles: u64, lanes: usize, seed: u64) -> u64 {
    let d = Arc::new(d);
    let mut n = 0;

    // 1. Word-level simulation against its gate netlist.
    let nl = Arc::new(Netlist::lower(&d));
    n += check_gates(&d, &nl, cycles, lanes, seed).unwrap_or_else(|m| panic!("{}: gates: {m}", d.name));

    // 2. The design against its Verilog, read back.
    let (v, parsed) = round_trip(&d);
    let diff = structure_diff(&d, &parsed);
    assert!(diff.is_empty(), "{}: structure differs after round trip: {diff:?}", d.name);
    let parsed = Arc::new(parsed);
    let pairs = verilog_pairs(&d, &v, &parsed);
    assert!(pairs.len() >= d.regs.len(), "{}: registers lost their names", d.name);
    n += check_designs(&d, &parsed, &pairs, cycles, seed ^ 1)
        .unwrap_or_else(|m| panic!("{}: verilog: {m}\n{}", d.name, v.text));

    // 3. The gate netlist of the parsed Verilog against the original design's
    //    word-level behaviour, closing the triangle.
    let nl2 = Arc::new(Netlist::lower(&parsed));
    n += check_gates(&parsed, &nl2, cycles / 2 + 1, 1, seed ^ 2)
        .unwrap_or_else(|m| panic!("{}: gates of parsed verilog: {m}", d.name));
    n
}

#[test]
fn examples_agree_across_back_ends() {
    for d in examples::all() {
        let name = d.name.clone();
        let n = check_all(d, kit::sized(2000, 300), 8, 0xC7);
        assert!(n > 1000, "{name}: only {n} comparisons");
    }
}

#[test]
fn random_designs_agree_across_back_ends() {
    let designs = kit::sized(3000, 200);
    let cycles = 48;
    let mut comparisons = 0u64;
    let mut nodes = 0u64;
    let mut gates = 0u64;
    let mut r = Rng::new(0x0C7);
    for seed in 0..designs {
        let size = r.range(10, 140) as usize;
        let d = fuzz::random_design(seed, size);
        nodes += d.nodes.len() as u64;
        gates += Netlist::lower(&d).stats().logic as u64;
        comparisons += check_all(d, cycles, 4, seed.wrapping_mul(0x9E37_79B9));
    }
    println!("{designs} random designs, {nodes} nodes, {gates} gates, {comparisons} comparisons");
    if !kit::fast_mode() {
        kit::write_results(
            "quarry",
            &[
                ("fuzz_designs", Json::from(designs)),
                ("fuzz_cycles_per_design", Json::from(cycles)),
                ("fuzz_nodes", Json::from(nodes)),
                ("fuzz_gates", Json::from(gates)),
                ("fuzz_comparisons", Json::from(comparisons)),
                ("fuzz_mismatches", Json::from(0u64)),
            ],
        );
    }
}

#[test]
fn emitted_verilog_is_deterministic_and_carries_source_lines() {
    for d in examples::all() {
        let a = verilog::emit(&d);
        let b = verilog::emit(&d);
        assert_eq!(a.text, b.text);
        assert!(a.text.contains("src/examples.rs:"), "{}: no source locations", d.name);
        assert!(a.text.contains("input wire clk"));
        assert!(a.text.trim_end().ends_with("endmodule"));
    }
    let v = verilog::emit(&examples::rom_lookup());
    assert_eq!(v.files.len(), 1, "one $readmemh file for the table");
    assert_eq!(v.files[0].1.lines().count(), 32);
    assert!(v.text.contains("$readmemh"));
}

#[test]
fn round_trip_keeps_original_source_locations() {
    let d = examples::alu();
    let (_, parsed) = round_trip(&d);
    let orig = d.find("alu.sum").unwrap();
    let back = parsed.find("alu__sum").expect("alu.sum survives as alu__sum");
    assert_eq!(d.loc_of(orig.id()), parsed.loc_of(back.id()));
    assert!(parsed.loc_of(back.id()).contains("examples.rs"));
}

#[test]
fn gate_netlist_links_back_to_source() {
    let d = examples::alu();
    let nl = Netlist::lower(&d);
    let stats = nl.stats();
    assert!(stats.logic > 500, "a 32-bit ALU is more than {} gates", stats.logic);
    assert_eq!(stats.dff, 0);
    // Every logic gate names the design node it was built for.
    for (i, g) in nl.gates.iter().enumerate() {
        if g.fanin().1 > 0 {
            let origin = nl.origin[i];
            assert!((origin as usize) < d.nodes.len(), "gate {i} has no origin");
            assert!(d.loc_of(origin).contains(".rs:"));
        }
    }
    // The cone of the adder's top bit is a ripple chain: it reaches both operands.
    let sum = d.find("alu.sum").unwrap();
    let top = nl.node_bits[sum.id() as usize][31];
    let cone = nl.cone(top);
    let inputs = cone.iter().filter(|&&g| matches!(nl.gates[g as usize], Gate::Input { .. })).count();
    assert_eq!(inputs, 64, "bit 31 of a + b depends on all 64 operand bits");
}

/// Sizes of the example designs, for the README. Deterministic.
#[test]
fn example_sizes_are_recorded() {
    let mut pairs: Vec<(String, Json)> = Vec::new();
    for d in examples::all() {
        let g = Netlist::lower(&d).stats();
        assert!(g.logic + g.dff + g.mem_bits > 0, "{} is empty", d.name);
        pairs.push((format!("{}_gates", d.name), Json::from(g.logic)));
        pairs.push((format!("{}_depth", d.name), Json::from(g.depth)));
        pairs.push((format!("{}_flip_flops", d.name), Json::from(g.dff)));
    }
    if !kit::fast_mode() {
        let refs: Vec<(&str, Json)> = pairs.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
        kit::write_results("quarry", &refs);
    }
}

#[test]
fn counter_netlist_is_small_and_exact() {
    let d = examples::counter();
    let s = Netlist::lower(&d).stats();
    assert_eq!(s.dff, 8);
    assert_eq!(s.mem_bits, 0);
    assert!(s.logic < 80, "an 8-bit counter in {} gates", s.logic);
    assert!(s.depth >= 8, "a ripple increment is at least 8 levels deep, got {}", s.depth);
}

/// A gate-level run can start from any snapshot of the fast simulator.
#[test]
fn gate_simulation_resumes_from_a_fast_simulation_snapshot() {
    let d = Arc::new(examples::fifo());
    let nl = Arc::new(Netlist::lower(&d));
    let mut fast = quarry::Sim::new(d.clone());
    let mut r = Rng::new(11);
    for _ in 0..500 {
        fast.set("push", r.below(2));
        fast.set("pop", r.below(3) / 2);
        fast.set("din", r.bits(12));
        fast.tick();
    }
    let snap = fast.snapshot();
    let mut gates = quarry::GateSim::new(nl, 1);
    gates.load(&d, &snap);
    assert_eq!(gates.cycle(), 500);
    for _ in 0..300 {
        let (push, pop, din) = (r.below(2), r.below(2), r.bits(12));
        for (name, v) in [("push", push), ("pop", pop), ("din", din)] {
            fast.set(name, v);
            gates.set_input_all(d.input(name).unwrap(), v);
        }
        for (i, p) in d.outputs.iter().enumerate() {
            assert_eq!(gates.out(i, 0), fast.peek(p.node), "output {} at cycle {}", p.name, fast.cycle());
        }
        fast.tick();
        gates.tick();
    }
}

// ---- The checks have teeth -------------------------------------------------

/// Flip one live logic gate to a different function.
fn mutate_gate(nl: &Netlist, r: &mut Rng) -> Option<Netlist> {
    let live = nl.live();
    let candidates: Vec<usize> =
        (0..nl.gates.len()).filter(|&i| live[i] && nl.gates[i].fanin().1 > 0).collect();
    if candidates.is_empty() {
        return None;
    }
    let i = *r.pick(&candidates);
    let mut m = nl.clone();
    m.gates[i] = match nl.gates[i] {
        Gate::And(a, b) => {
            if r.chance(1, 2) {
                Gate::Or(a, b)
            } else {
                Gate::Xor(a, b)
            }
        }
        Gate::Or(a, b) => {
            if r.chance(1, 2) {
                Gate::And(a, b)
            } else {
                Gate::Xor(a, b)
            }
        }
        Gate::Xor(a, b) => {
            if r.chance(1, 2) {
                Gate::Or(a, b)
            } else {
                Gate::And(a, b)
            }
        }
        Gate::Not(a) => Gate::And(a, TRUE), // inverter becomes a buffer
        Gate::Mux(s, a, b) => Gate::Mux(s, b, a),
        other => other,
    };
    Some(m)
}

#[test]
fn gate_check_catches_injected_gate_bugs() {
    let mut r = Rng::new(0x7EE7);
    let per_design = kit::sized(60, 12);
    let mut total = 0u64;
    let mut caught = 0u64;
    let mut escaped = Vec::new();
    for d in examples::all() {
        let d = Arc::new(d);
        let nl = Netlist::lower(&d);
        for k in 0..per_design {
            let Some(bad) = mutate_gate(&nl, &mut r) else { continue };
            total += 1;
            match check_gates(&d, &Arc::new(bad), 600, 8, k) {
                Err(_) => caught += 1,
                Ok(_) => escaped.push(format!("{} mutant {k}", d.name)),
            }
        }
    }
    println!("gate mutants: {caught} of {total} caught; escaped: {escaped:?}");
    // A mutant can be functionally identical (for example in logic that only
    // matters for input values the design never produces), so 100% is not
    // required. The score is published as measured.
    assert!(caught * 100 >= total * 90, "only {caught} of {total} gate mutants caught");
    if !kit::fast_mode() {
        kit::write_results(
            "quarry",
            &[
                ("gate_mutants", Json::from(total)),
                ("gate_mutants_caught", Json::from(caught)),
                ("gate_mutants_escaped", Json::from(total - caught)),
            ],
        );
    }
}

/// Change one operator in the emitted Verilog text.
fn mutate_verilog(text: &str, r: &mut Rng) -> Option<String> {
    const SWAPS: &[(&str, &str)] = &[
        (" + ", " - "),
        (" - ", " + "),
        (" & ", " | "),
        (" | ", " & "),
        (" ^ ", " & "),
        (" << ", " >> "),
        (" >> ", " << "),
        (" == ", " < "),
        (" < ", " == "),
        ("= ~", "= "),
    ];
    let lines: Vec<&str> = text.lines().collect();
    let mut sites = Vec::new();
    for (li, line) in lines.iter().enumerate() {
        if !line.trim_start().starts_with("assign ") {
            continue;
        }
        for (si, (from, _)) in SWAPS.iter().enumerate() {
            if line.contains(from) {
                sites.push((li, si));
            }
        }
    }
    if sites.is_empty() {
        return None;
    }
    let (li, si) = *r.pick(&sites);
    let mut out: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
    out[li] = lines[li].replacen(SWAPS[si].0, SWAPS[si].1, 1);
    Some(out.join("\n"))
}

#[test]
fn verilog_check_catches_injected_text_bugs() {
    let mut r = Rng::new(0x7E57);
    let per_design = kit::sized(60, 12);
    let mut total = 0u64;
    let mut caught = 0u64;
    let mut escaped = Vec::new();
    for d in examples::all() {
        let d = Arc::new(d);
        let v = verilog::emit(&d);
        let files = v.files.clone();
        let lookup = move |name: &str| files.iter().find(|(n, _)| n == name).map(|(_, t)| t.clone());
        for k in 0..per_design {
            let Some(bad) = mutate_verilog(&v.text, &mut r) else { continue };
            total += 1;
            let hit = match vparse::parse(&bad, "mutant.v", &lookup) {
                Err(_) => true, // the strict subset rejected it outright
                Ok(parsed) => {
                    let parsed = Arc::new(parsed);
                    let pairs = verilog_pairs(&d, &v, &parsed);
                    check_designs(&d, &parsed, &pairs, 800, k).is_err()
                }
            };
            if hit {
                caught += 1;
            } else {
                escaped.push(format!("{} mutant {k}", d.name));
            }
        }
    }
    println!("verilog mutants: {caught} of {total} caught; escaped: {escaped:?}");
    assert!(caught * 100 >= total * 90, "only {caught} of {total} Verilog mutants caught");
    if !kit::fast_mode() {
        kit::write_results(
            "quarry",
            &[
                ("verilog_mutants", Json::from(total)),
                ("verilog_mutants_caught", Json::from(caught)),
                ("verilog_mutants_escaped", Json::from(total - caught)),
            ],
        );
    }
}
