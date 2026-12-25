//! The directed programs, run on the pipeline in lockstep with the model.

mod common;
use common::Lockstep;
use menhir::Cfg;

#[test]
fn directed_programs_match_the_model() {
    let cfg = Cfg::default();
    for (i, t) in testprogs::all().iter().enumerate() {
        let p = t.assemble();
        let mut ls = Lockstep::new(&cfg, &p.words);
        let code = ls.run_to_halt(400_000).unwrap_or_else(|e| panic!("{}: {e}", t.name));
        assert_eq!(code, i as u32 + 1, "{}", t.name);
        // Drain the pipeline, then compare everything.
        for _ in 0..4 {
            ls.cycle().unwrap_or_else(|e| panic!("{}: {e}", t.name));
        }
        ls.compare_state().unwrap_or_else(|e| panic!("{}: final state: {e}", t.name));
        println!(
            "{:<20} {:>6} instructions {:>3} traps {:>2} interrupts {:>7} cycles",
            t.name,
            ls.retired,
            ls.traps,
            ls.interrupts,
            ls.soc.sim.cycle()
        );
    }
}
