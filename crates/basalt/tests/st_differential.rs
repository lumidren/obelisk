//! Claim C9 for Structured Text: compiled control programs behave as the
//! independent interpreter says, scan by scan.
//!
//! `ref/st_ref.py` generates random programs, random inputs for every scan,
//! and what its own interpreter says the state is afterwards: all eight
//! output words, every variable and every field of every function block. The
//! program is compiled, run on the reference model of the processor with the
//! same inputs, and the whole state is compared after every scan. A division
//! by zero must stop both at the same scan, at the same source line, with the
//! same state. Strength: tested.

use basalt::{compile_st, Options};
use iss::{Config, Io, Machine};
use kit::Json;
use std::process::Command;

#[derive(Default)]
struct Console {
    traced: u32,
    halted: Option<u32>,
}

impl Io for Console {
    fn mmio_read(&mut self, _addr: u32) -> u32 {
        0
    }
    fn mmio_write(&mut self, addr: u32, data: u32) {
        match addr {
            0x1000_0014 => self.traced += 1,
            0x1000_0010 => self.halted = Some(data & 0xFFFF),
            _ => {}
        }
    }
    fn mcycle(&mut self) -> u64 {
        0
    }
    fn mip(&mut self) -> u32 {
        0
    }
}

struct Case {
    seed: i64,
    src: String,
    dt: u32,
    /// Names of the compared globals, after the eight output words.
    names: Vec<String>,
    inputs: Vec<Vec<u32>>,
    states: Vec<Vec<u32>>,
    halt: u32,
}

fn words(j: &Json) -> Vec<u32> {
    j.as_arr().unwrap().iter().map(|v| v.as_i64().unwrap() as u32).collect()
}

fn generate(seed: u64, count: u64, file: &str) -> Vec<Case> {
    let root = kit::repo_root();
    let dir = root.join("target").join("st_diff");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(file);
    // `py -3.12` on Windows, `python3` elsewhere.
    let mut cmd = if Command::new("py").arg("-3.12").arg("--version").output().is_ok() {
        let mut c = Command::new("py");
        c.arg("-3.12");
        c
    } else {
        Command::new("python3")
    };
    let out = cmd
        .arg(root.join("ref").join("st_ref.py"))
        .args(["gen", &seed.to_string(), &count.to_string()])
        .arg(&path)
        .output()
        .expect("run the reference interpreter");
    let said = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert!(out.status.success(), "generator failed: {said} {}", String::from_utf8_lossy(&out.stderr));
    println!("{said}");
    let text = std::fs::read_to_string(&path).unwrap();
    text.lines()
        .map(|line| {
            let j = Json::parse(line).unwrap();
            let get = |k: &str| j.get(k).unwrap();
            Case {
                seed: get("seed").as_i64().unwrap(),
                src: get("src").as_str().unwrap().to_string(),
                dt: get("dt").as_i64().unwrap() as u32,
                names: get("names").as_arr().unwrap().iter().map(|n| n.as_str().unwrap().to_string()).collect(),
                inputs: get("in").as_arr().unwrap().iter().map(words).collect(),
                states: get("state").as_arr().unwrap().iter().map(words).collect(),
                halt: get("halt").as_i64().unwrap() as u32,
            }
        })
        .collect()
}

/// Words in each process image.
const WORDS: usize = basalt::st::IMAGE_WORDS as usize;

/// Compile and run `src` with the inputs of `case`. Returns the number of
/// instructions, or the first difference from the interpreter.
fn compare(case: &Case, src: &str) -> Result<u64, String> {
    let scans = case.inputs.len();
    let c = compile_st(src, case.dt, scans as u32, &Options::default()).map_err(|e| format!("rejected: {e}"))?;
    let at = |name: &str| ((c.global(name).unwrap_or_else(|| panic!("no global {name}")).addr - 0x8000_0000) / 4) as usize;
    let (input, output) = (at("__in"), at("__out"));
    let places: Vec<usize> = (0..WORDS).map(|w| output + w).chain(case.names.iter().map(|n| at(n))).collect();

    let mut m = Machine::new(Config::default());
    m.load_rom(&c.program.words);
    let mut io = Console::default();
    // The entry stub initialises the globals; inputs go in after it.
    let main = c.program.addr("f_main");
    while m.pc != main {
        m.step(&mut io);
    }
    let mut n = 0u64;
    for (k, (inputs, want)) in case.inputs.iter().zip(&case.states).enumerate() {
        m.ram[input..input + WORDS].copy_from_slice(inputs);
        let done = io.traced + 2;
        while io.traced < done && io.halted.is_none() {
            n += 1;
            if n > 20_000_000 {
                return Err(format!("scan {k} does not end"));
            }
            let r = m.step(&mut io);
            if let Some(t) = r.trap {
                return Err(format!("processor trap {t:?} at {:#x}", r.pc));
            }
        }
        let last = k + 1 == scans;
        let want_halt = if last && case.halt != 0 { Some(case.halt) } else { None };
        if io.halted != want_halt {
            return Err(format!("scan {k}: halt {:x?}, interpreter {:x?}", io.halted, want_halt));
        }
        for (i, (&place, &w)) in places.iter().zip(want).enumerate() {
            if m.ram[place] != w {
                let name = if i < WORDS { format!("output word {i}") } else { case.names[i - WORDS].clone() };
                return Err(format!("scan {k}: {name} is {:#x}, interpreter {w:#x}", m.ram[place]));
            }
        }
    }
    Ok(n)
}

#[test]
fn generated_control_programs_match_the_reference_interpreter() {
    let count = kit::sized(4000, 300);
    let cases = generate(1, count, "programs.jsonl");
    let (mut scans, mut values, mut traps, mut instructions) = (0u64, 0u64, 0u64, 0u64);
    for case in &cases {
        match compare(case, &case.src) {
            Ok(n) => instructions += n,
            Err(e) => panic!("seed {}: {e}\n{}", case.seed, case.src),
        }
        scans += case.inputs.len() as u64;
        values += case.states.iter().map(|s| s.len() as u64).sum::<u64>();
        traps += (case.halt != 0) as u64;
    }
    assert_eq!(cases.len() as u64, count);
    println!("{count} programs, {scans} scans, {values} values, {traps} stopped by a division by zero, {instructions} instructions");
    if !kit::fast_mode() {
        kit::write_results(
            "st",
            &[
                ("diff_programs", Json::from(count)),
                ("diff_scans", Json::from(scans)),
                ("diff_values", Json::from(values)),
                ("diff_trapping_programs", Json::from(traps)),
                ("diff_instructions", Json::from(instructions)),
                ("diff_mismatches", Json::from(0u64)),
            ],
        );
    }
}

/// The comparison has teeth: change one thing in the program that is compiled
/// and the state stops matching what the interpreter said about the original.
/// Each kind of change stands for a compiler that gets that thing wrong.
#[test]
fn a_wrong_translation_is_noticed() {
    let cases = generate(900_000, 400, "teeth.jsonl");
    let swaps = [
        (" : TON;", " : TOF;"),
        (" : R_TRIG;", " : F_TRIG;"),
        (" : SR;", " : RS;"),
        (" <= ", " < "),
        (" XOR ", " OR "),
        (" MOD ", " / "),
        (" DO\n", " + 1 DO\n"),
        ("ELSE\n", "\n"),
        ("REAL_TO_INT(", "1 + REAL_TO_INT("),
    ];
    for (from, to) in swaps {
        let (mut tried, mut noticed) = (0, 0);
        for case in cases.iter().filter(|c| c.src.contains(from)) {
            // SR and RS name their inputs differently.
            let mut src = case.src.replace(from, to);
            if from == " : SR;" {
                src = src.replace("S1 :=", "S :=").replace("R :=", "R1 :=");
            }
            tried += 1;
            noticed += compare(case, &src).is_err_and(|e| !e.starts_with("rejected")) as u32;
        }
        println!("{:<14} -> {:<18} {noticed} of {tried} programs notice", from.trim(), to.trim());
        assert!(noticed > 0, "no program notices {from:?} -> {to:?}");
    }
}
