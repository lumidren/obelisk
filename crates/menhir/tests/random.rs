//! Claim C6: the pipeline executes exactly what the reference model does.
//!
//! Strength: tested. Random programs run on both, compared instruction by
//! instruction. A seed that ever exposes a difference is appended to
//! `tests/regress/seeds.txt` and replayed by every later run.

mod common;
use common::Lockstep;
use kit::Json;
use menhir::Cfg;
use std::io::Write;
use testprogs::random::{self, RandProg, CODE_BASE, DATA_BASE};

const CYCLE_BUDGET: u64 = 9000;

fn seeds_file() -> std::path::PathBuf {
    kit::repo_root().join("crates/menhir/tests/regress/seeds.txt")
}

/// Run one random program in lockstep. Returns (instructions, traps,
/// interrupts, cycles), or the mismatch report.
fn run_one(ls: &mut Lockstep, p: &RandProg) -> Result<(u64, u64, u64, u64), String> {
    ls.reset();
    for (i, (&word, &tag)) in p.code.iter().zip(&p.code_tags).enumerate() {
        ls.load_ram(CODE_BASE + 4 * i as u32, &[word], tag);
    }
    for (i, &(word, tag)) in p.data.iter().enumerate() {
        ls.load_ram(DATA_BASE + 4 * i as u32, &[word], tag);
    }
    for _ in 0..CYCLE_BUDGET {
        if ls.soc.halted().is_some() {
            break;
        }
        ls.cycle()?;
    }
    for _ in 0..4 {
        ls.cycle()?;
    }
    ls.compare_state()?;
    Ok((ls.retired, ls.traps, ls.interrupts, ls.soc.sim.cycle()))
}

fn record_failure(seed: u64, len: usize, report: &str) -> ! {
    let path = seeds_file();
    let line = format!("{seed} {len}\n");
    let known = std::fs::read_to_string(&path).unwrap_or_default();
    if !known.lines().any(|l| l.trim() == line.trim()) {
        let mut f = std::fs::OpenOptions::new().append(true).open(&path).expect("open seeds file");
        f.write_all(line.as_bytes()).expect("write seed");
    }
    panic!("seed {seed} length {len} (saved to tests/regress/seeds.txt)\n{report}");
}

struct Totals {
    programs: u64,
    instructions: u64,
    user_instructions: u64,
    traps: u64,
    interrupts: u64,
    cycles: u64,
    cause_hist: [u64; 32],
}

fn campaign(cfg: &Cfg, first_seed: u64, target_instructions: u64) -> Totals {
    let rom = random::stub_rom();
    let mut ls = Lockstep::new(cfg, &rom.words);
    let mut t = Totals {
        programs: 0,
        instructions: 0,
        user_instructions: 0,
        traps: 0,
        interrupts: 0,
        cycles: 0,
        cause_hist: [0; 32],
    };
    let mut seed = first_seed;
    while t.instructions < target_instructions {
        let len = 150 + (seed % 7) as usize * 60;
        let p = random::generate(seed, len);
        ls.cause_hist = [0; 32];
        ls.user_instructions = 0;
        match run_one(&mut ls, &p) {
            Ok((i, tr, irq, cyc)) => {
                t.programs += 1;
                t.instructions += i;
                t.traps += tr;
                t.interrupts += irq;
                t.cycles += cyc;
                t.user_instructions += ls.user_instructions;
                for c in 0..32 {
                    t.cause_hist[c] += ls.cause_hist[c];
                }
            }
            Err(e) => record_failure(seed, len, &e),
        }
        seed += 1;
    }
    t
}

#[test]
fn saved_seeds_still_pass() {
    let text = std::fs::read_to_string(seeds_file()).expect("seeds file");
    let rom = random::stub_rom();
    let mut ls = Lockstep::new(&Cfg::default(), &rom.words);
    let mut n = 0;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut it = line.split_whitespace();
        let seed: u64 = it.next().unwrap().parse().expect("seed");
        let len: usize = it.next().unwrap().parse().expect("length");
        let p = random::generate(seed, len);
        run_one(&mut ls, &p).unwrap_or_else(|e| panic!("regression seed {seed} length {len}:\n{e}"));
        n += 1;
    }
    println!("{n} saved seeds replayed");
}

#[test]
fn random_programs_match_the_model() {
    let target = kit::sized(10_000_000, 150_000);
    let start = std::time::Instant::now();
    let t = campaign(&Cfg::default(), 1, target);
    let secs = start.elapsed().as_secs_f64();
    println!(
        "{} programs, {} instructions, {} traps, {} interrupts, {} cycles, {:.0} cycles/s",
        t.programs,
        t.instructions,
        t.traps,
        t.interrupts,
        t.cycles,
        t.cycles as f64 / secs
    );
    assert!(t.instructions >= target);
    assert!(t.interrupts > t.programs, "the programs must take interrupts");
    // Every exception the processor can raise must have been compared.
    let causes = [0usize, 1, 2, 3, 4, 5, 6, 7, 8, 11, 24, 25, 26];
    let hist: Vec<String> = causes.iter().map(|&c| format!("{c}:{}", t.cause_hist[c])).collect();
    println!("exceptions by cause: {}", hist.join(" "));
    println!("user-mode instructions: {}", t.user_instructions);
    for c in causes {
        assert!(t.cause_hist[c] > 0, "no exception with cause {c} was exercised");
    }
    assert!(t.user_instructions * 20 > t.instructions, "too little time in user mode");
    if !kit::fast_mode() {
        kit::write_results(
            "menhir",
            &[
                ("lockstep_programs", Json::from(t.programs)),
                ("lockstep_instructions", Json::from(t.instructions)),
                ("lockstep_traps", Json::from(t.traps)),
                ("lockstep_user_instructions", Json::from(t.user_instructions)),
                ("lockstep_tag_faults", Json::from(t.cause_hist[24] + t.cause_hist[25] + t.cause_hist[26])),
                ("lockstep_access_faults", Json::from(t.cause_hist[1] + t.cause_hist[5] + t.cause_hist[7])),
                ("lockstep_interrupts", Json::from(t.interrupts)),
                ("lockstep_cycles", Json::from(t.cycles)),
                ("lockstep_mismatches", Json::from(0u64)),
            ],
        );
    }
}

/// The baseline build (protections compiled out) must match the model built
/// the same way: the comparison is only fair if the baseline is also correct.
#[test]
fn baseline_build_matches_the_model_too() {
    let cfg = Cfg::default().baseline();
    let target = kit::sized(400_000, 30_000);
    let t = campaign(&cfg, 500_000, target);
    println!("baseline: {} programs, {} instructions", t.programs, t.instructions);
    if !kit::fast_mode() {
        kit::write_results("menhir", &[("lockstep_baseline_instructions", Json::from(t.instructions))]);
    }
}

/// The comparison has teeth: a model that disagrees with the pipeline about
/// one rule is caught. Here the model is built without tags, or without PMP,
/// while the pipeline has both.
#[test]
fn a_disagreeing_model_is_caught() {
    let cfg = Cfg::default();
    let rom = random::stub_rom();
    for (what, model_cfg) in [
        ("tags", iss::Config { tags: false, ..common::model_config(&cfg) }),
        ("pmp", iss::Config { pmp: false, ..common::model_config(&cfg) }),
    ] {
        let mut ls = Lockstep::with_model(&cfg, model_cfg, &rom.words);
        let mut caught = None;
        for seed in 1..40 {
            let p = random::generate(seed, 300);
            // `reset` rebuilds the model from its own configuration.
            if let Err(e) = run_one(&mut ls, &p) {
                caught = Some((seed, e));
                break;
            }
        }
        let (seed, e) = caught.unwrap_or_else(|| panic!("a model without {what} went unnoticed"));
        println!("model without {what}: caught at seed {seed}: {}", e.lines().next().unwrap());
    }
}
