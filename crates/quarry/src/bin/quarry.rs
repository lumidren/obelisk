//! Command-line access to the example designs.
//!
//! ```text
//! quarry list                  the example designs with their sizes
//! quarry emit <name> <dir>     write Verilog, memory files, a VCD and stats
//! ```

use quarry::equiv::Stim;
use quarry::{examples, verilog, Netlist, Sim, Wave};
use std::path::Path;
use std::sync::Arc;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("list") => list(),
        Some("emit") if args.len() == 3 => emit(&args[1], Path::new(&args[2])),
        _ => {
            eprintln!("usage: quarry list | quarry emit <name> <dir>");
            2
        }
    };
    std::process::exit(code);
}

fn list() -> i32 {
    println!("{:<12} {:>6} {:>5} {:>9} {:>7} {:>6} {:>6}", "design", "nodes", "regs", "mem bits", "gates", "dffs", "depth");
    for d in examples::all() {
        let s = d.stats();
        let g = Netlist::lower(&d).stats();
        println!(
            "{:<12} {:>6} {:>5} {:>9} {:>7} {:>6} {:>6}",
            d.name, s.nodes, s.regs, s.mem_bits, g.logic, g.dff, g.depth
        );
    }
    0
}

fn emit(name: &str, dir: &Path) -> i32 {
    let Some(d) = examples::all().into_iter().find(|d| d.name == name) else {
        eprintln!("no example named '{name}' (try: quarry list)");
        return 1;
    };
    if let Err(e) = std::fs::create_dir_all(dir) {
        eprintln!("cannot create {}: {e}", dir.display());
        return 1;
    }
    let v = verilog::emit(&d);
    let write = |file: &str, text: &str| {
        let p = dir.join(file);
        std::fs::write(&p, text).unwrap_or_else(|e| panic!("cannot write {}: {e}", p.display()));
        println!("wrote {}", p.display());
    };
    write(&format!("{name}.v"), &v.text);
    for (file, text) in &v.files {
        write(file, text);
    }

    // A short recorded run with reproducible stimulus.
    let d = Arc::new(d);
    let mut sim = Sim::new(d.clone());
    let widths: Vec<u32> = d.inputs.iter().map(|p| p.w as u32).collect();
    let mut stim = Stim::new(&widths, 1);
    let mut wave = Wave::all_named(&d);
    for _ in 0..200 {
        for i in 0..widths.len() {
            sim.set_input(i, stim.next(i));
        }
        wave.sample(&mut sim);
        sim.tick();
    }
    write(&format!("{name}.vcd"), &wave.to_vcd());
    write(&format!("{name}.wave.json"), &wave.to_json().compact());

    let s = d.stats();
    let g = Netlist::lower(&d).stats();
    let stats = kit::Json::obj(vec![
        ("design", name.into()),
        ("nodes", s.nodes.into()),
        ("registers", s.regs.into()),
        ("register_bits", s.reg_bits.into()),
        ("memory_bits", s.mem_bits.into()),
        ("gates", g.logic.into()),
        ("gates_and", g.and.into()),
        ("gates_or", g.or.into()),
        ("gates_xor", g.xor.into()),
        ("gates_not", g.not.into()),
        ("gates_mux", g.mux.into()),
        ("flip_flops", g.dff.into()),
        ("logic_depth", g.depth.into()),
    ]);
    write(&format!("{name}.stats.json"), &stats.pretty());
    0
}
