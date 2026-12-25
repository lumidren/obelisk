//! The real design through all three back ends, and what the protections cost.

use kit::Json;
use menhir::tb::Soc;
use menhir::Cfg;
use quarry::equiv::{structure_diff, verilog_pairs};
use quarry::{verilog, vparse, GateSim, Netlist, Sim};
use std::sync::Arc;

fn program(name: &str) -> Vec<u32> {
    let all = testprogs::all();
    all.iter().find(|t| t.name == name).unwrap().assemble().words
}

/// A configuration small enough to simulate at gate level, big enough for
/// the user-mode test programs.
fn small() -> Cfg {
    Cfg { rom_words: 1024, ram_words: 4096, uart0_fifo: 4, rs485_fifo: 8, ..Cfg::default() }
}

/// Gate cost of each protection: the same source built with and without it.
/// "Gates" are gates of the quarry netlist, not FPGA LUTs.
#[test]
fn gate_cost_of_the_protections() {
    let full = Cfg::default();
    let build = |cfg: Cfg| Netlist::lower(&menhir::build(&cfg, &[])).stats();
    let s_full = build(full);
    let s_no_tags = build(Cfg { tags: false, ..full });
    let s_no_pmp = build(Cfg { pmp: false, ..full });
    let s_base = build(full.baseline());
    println!("full      {s_full:?}");
    println!("no tags   {s_no_tags:?}");
    println!("no pmp    {s_no_pmp:?}");
    println!("baseline  {s_base:?}");
    assert!(s_full.logic > s_no_tags.logic, "tags cost gates");
    assert!(s_full.logic > s_no_pmp.logic, "PMP costs gates");
    assert!(s_full.dff > s_no_tags.dff, "tags cost flip-flops");
    assert!(s_base.logic < s_no_tags.logic && s_base.logic < s_no_pmp.logic);
    // Tags widen the RAM by four bits per word and add nothing else to memory.
    assert_eq!(s_full.mem_bits - s_no_tags.mem_bits, 4 * full.ram_words as usize);
    if !kit::fast_mode() {
        let pct = |part: usize, whole: usize| Json::Num((part as f64 * 1000.0 / whole as f64).round() / 10.0);
        kit::write_results(
            "menhir",
            &[
                ("soc_gates", Json::from(s_full.logic)),
                ("soc_flip_flops", Json::from(s_full.dff)),
                ("soc_logic_depth", Json::from(s_full.depth)),
                ("soc_memory_bits", Json::from(s_full.mem_bits)),
                ("baseline_gates", Json::from(s_base.logic)),
                ("baseline_flip_flops", Json::from(s_base.dff)),
                ("tags_gates", Json::from(s_full.logic - s_no_tags.logic)),
                ("tags_flip_flops", Json::from(s_full.dff - s_no_tags.dff)),
                ("tags_gates_percent", pct(s_full.logic - s_no_tags.logic, s_no_tags.logic)),
                ("tags_memory_bits", Json::from(s_full.mem_bits - s_no_tags.mem_bits)),
                ("pmp_gates", Json::from(s_full.logic - s_no_pmp.logic)),
                ("pmp_flip_flops", Json::from(s_full.dff - s_no_pmp.dff)),
            ],
        );
    }
}

/// Cycle cost of tags: programs that never touch a tag CSR take exactly the
/// same number of cycles with tags built in as without. The check shares the
/// memory stage with the access, so it adds no stage and no stall.
#[test]
fn tags_cost_no_cycles() {
    let with = Cfg::default();
    let without = Cfg { tags: false, ..with };
    let mut total = 0u64;
    let mut instructions = 0u64;
    for name in ["loads_stores", "branches", "jumps", "data_faults", "illegal", "x0_and_forwarding"] {
        let rom = program(name);
        let mut a = Soc::new(&with, &rom);
        let mut b = Soc::new(&without, &rom);
        let ca = a.run(100_000).unwrap_or_else(|| panic!("{name} did not halt with tags"));
        let cb = b.run(100_000).unwrap_or_else(|| panic!("{name} did not halt without tags"));
        assert_eq!(ca, cb);
        assert_eq!(a.sim.cycle(), b.sim.cycle(), "{name}: cycle counts differ");
        assert_eq!(a.sim.peek_name("minstret"), b.sim.peek_name("minstret"));
        total += a.sim.cycle();
        instructions += a.sim.peek_name("minstret");
    }
    println!("{instructions} instructions in {total} cycles, identical with and without tags");
    if !kit::fast_mode() {
        kit::write_results(
            "menhir",
            &[("tags_extra_cycles", Json::from(0u64)), ("tags_cycle_check_instructions", Json::from(instructions))],
        );
    }
}

/// Claim C7 on the real design: the gate netlist of the SoC behaves as the
/// fast simulation does, on every node, while running a real program.
#[test]
fn soc_gate_netlist_matches_the_fast_simulation() {
    let cfg = small();
    let d = Arc::new(menhir::build(&cfg, &program("tags_user")));
    let nl = Arc::new(Netlist::lower(&d));
    let mut fast = Sim::new(d.clone());
    let mut gates = GateSim::new(nl.clone(), 1);
    for name in ["uart0_rx", "rs485_rx"] {
        fast.set(name, 1);
        gates.set_input_all(d.input(name).unwrap(), 1);
    }
    let halted = d.output("halted").unwrap().id();
    let cycles = kit::sized(2500, 700);
    let mut compared = 0u64;
    let mut saw_halt = false;
    for cycle in 0..cycles {
        let vals = fast.values();
        for id in 0..d.nodes.len() as u32 {
            let got = gates.node(id, 0);
            assert_eq!(got, vals[id as usize], "cycle {cycle}: {} ({})", d.name_of(id), d.loc_of(id));
            compared += 1;
        }
        saw_halt |= vals[halted as usize] == 1;
        fast.tick();
        gates.tick();
    }
    assert!(saw_halt || kit::fast_mode(), "the program should finish inside the window");
    let st = nl.stats();
    println!("{} nodes as {} gates and {} flip-flops; {compared} comparisons over {cycles} cycles", d.nodes.len(), st.logic, st.dff);
    if !kit::fast_mode() {
        kit::write_results("menhir", &[("soc_gate_sim_comparisons", Json::from(compared))]);
    }
}

/// Claim C7 on the real design: the SoC's Verilog, read back, is the same design.
#[test]
fn soc_verilog_round_trip() {
    let cfg = small();
    let d = Arc::new(menhir::build(&cfg, &program("pmp_user")));
    let v = verilog::emit(&d);
    let files = v.files.clone();
    let lookup = move |name: &str| files.iter().find(|(n, _)| n == name).map(|(_, t)| t.clone());
    let parsed = Arc::new(vparse::parse(&v.text, "obelisk.v", &lookup).unwrap_or_else(|e| panic!("{e}")));
    let diff = structure_diff(&d, &parsed);
    assert!(diff.is_empty(), "{diff:?}");
    let pairs = verilog_pairs(&d, &v, &parsed);
    assert!(pairs.len() > 1000, "only {} signals paired", pairs.len());
    let mut a = Sim::new(d.clone());
    let mut b = Sim::new(parsed.clone());
    for s in [&mut a, &mut b] {
        s.set("uart0_rx", 1);
        s.set("rs485_rx", 1);
    }
    let cycles = kit::sized(2500, 700);
    let mut compared = 0u64;
    for cycle in 0..cycles {
        for &(x, y) in &pairs {
            assert_eq!(a.peek(x), b.peek(y), "cycle {cycle}: {} ({})", d.name_of(x), d.loc_of(x));
            compared += 1;
        }
        a.tick();
        b.tick();
    }
    assert_eq!(a.out("halted"), b.out("halted"));
    let lines = v.text.lines().count();
    println!("{lines} lines of Verilog, {} signals compared for {cycles} cycles", pairs.len());
    if !kit::fast_mode() {
        kit::write_results(
            "menhir",
            &[
                ("soc_verilog_lines", Json::from(lines)),
                ("soc_verilog_signals_compared", Json::from(pairs.len())),
                ("soc_verilog_comparisons", Json::from(compared)),
            ],
        );
    }
}
