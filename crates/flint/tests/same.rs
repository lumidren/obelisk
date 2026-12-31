//! The compiled SoC and the interpreted one are the same machine.
//!
//! Both run the same random programs with the same random activity on every
//! pin. Every output is compared in every cycle and the complete state
//! (registers, latched reads, memories) at regular points. Strength: tested.

use kit::{Json, Rng};
use menhir::tb::Soc;
use menhir::Cfg;
use quarry::Sim;
use testprogs::random::{self, CODE_BASE, DATA_BASE};

fn load(sim: &mut Sim, ram: usize, p: &random::RandProg) {
    let tagged = sim.design().mems[ram].w == 36;
    let mut put = |addr: u32, word: u32, tag: u8| {
        let tag = if tagged { (tag as u64) << 32 } else { 0 };
        sim.mem_poke(ram, ((addr - 0x8000_0000) / 4) as usize, word as u64 | tag);
    };
    for (i, (&word, &tag)) in p.code.iter().zip(&p.code_tags).enumerate() {
        put(CODE_BASE + 4 * i as u32, word, tag);
    }
    for (i, &(word, tag)) in p.data.iter().enumerate() {
        put(DATA_BASE + 4 * i as u32, word, tag);
    }
}

fn compare(cfg: &Cfg, seed: u64, cycles: u64) -> u64 {
    let rom = random::stub_rom();
    let p = random::generate(seed, 600);
    let mut slow = Soc::new(cfg, &rom.words);
    let mut fast = flint::soc(cfg, &rom.words);
    load(&mut slow.sim, slow.ram, &p);
    load(&mut fast.sim, fast.ram, &p);
    let inputs = slow.design.inputs.clone();
    let mut r = Rng::new(seed ^ 0x5EED);
    let mut compared = 0;
    for c in 0..cycles {
        for (i, port) in inputs.iter().enumerate() {
            if r.below(20) == 0 {
                let v = r.next_u64() & quarry::mask(port.w as u32);
                slow.sim.set_input(i, v);
                fast.sim.set_input(i, v);
            }
        }
        let want: Vec<u64> = {
            let v = slow.sim.values();
            slow.design.outputs.iter().map(|p| v[p.node as usize]).collect()
        };
        slow.sim.tick();
        let got = fast.sim.fast_tick();
        if got != want {
            let i = (0..want.len()).find(|&i| got[i] != want[i]).unwrap();
            panic!("seed {seed}, cycle {c}: output {} is {:#x}, expected {:#x}", slow.design.outputs[i].name, got[i], want[i]);
        }
        compared += want.len() as u64;
        if c % 1000 == 999 || c + 1 == cycles {
            assert!(slow.sim.snapshot() == fast.sim.snapshot(), "seed {seed}: state differs after cycle {c}");
        }
    }
    compared
}

#[test]
fn compiled_and_interpreted_soc_agree() {
    let programs = kit::sized(120, 8);
    let cycles = 9_000;
    let mut compared = 0;
    for seed in 0..programs {
        compared += compare(&Cfg::default(), 40_000 + seed, cycles);
        if seed % 4 == 0 {
            compared += compare(&Cfg::default().baseline(), 50_000 + seed, cycles);
        }
    }
    println!("{programs} programs, {compared} output values compared");
    if !kit::fast_mode() {
        kit::write_results(
            "flint",
            &[
                ("programs", Json::from(programs + programs.div_ceil(4))),
                ("outputs_compared", Json::from(compared)),
                ("mismatches", Json::from(0u64)),
            ],
        );
    }
}

/// Code generated from one design refuses to run another.
#[test]
#[should_panic(expected = "belongs to another design")]
fn compiled_code_refuses_another_design() {
    let mut s = Soc::new(&Cfg::small(), &[]);
    s.sim.attach(flint::native(&Cfg::default()).unwrap());
}

/// How fast it is, next to the interpreter. Wall-clock numbers depend on the
/// machine, so they are rounded and kept in a file of their own (D-030).
#[test]
fn speed() {
    let rom = random::stub_rom();
    let p = random::generate(7, 600);
    let mut rate = |mut s: Soc, n: u64| {
        load(&mut s.sim, s.ram, &p);
        let t = std::time::Instant::now();
        for _ in 0..n {
            s.step();
        }
        n as f64 / t.elapsed().as_secs_f64()
    };
    let fast = rate(flint::soc(&Cfg::default(), &rom.words), kit::sized(10_000_000, 300_000));
    let slow = rate(Soc::new(&Cfg::default(), &rom.words), kit::sized(300_000, 20_000));
    println!("compiled: {fast:.0} cycles per second, interpreted: {slow:.0}");
    if !kit::fast_mode() {
        let round = |v: f64, to: f64| Json::from(((v / to).round() * to) as u64);
        kit::write_results("speed", &[("compiled_cycles_per_second", round(fast, 1e5)), ("interpreted_cycles_per_second", round(slow, 1e4))]);
    }
}
