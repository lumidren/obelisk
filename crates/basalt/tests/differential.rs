//! Claim C9: compiled programs behave as the independent interpreter says.
//!
//! `ref/basalt_ref.py` generates random well-typed programs and records what
//! its own interpreter says each one does: the values traced and the halt
//! code, which for a trap encodes the kind and the source line. Every
//! program is then compiled, run on the reference model of the processor, and
//! compared. Strength: tested.

use basalt::{compile, Options};
use iss::{Config, Io, Machine};
use kit::Json;
use std::process::Command;

#[derive(Default)]
struct Console {
    trace: Vec<u32>,
    halted: Option<u32>,
}

impl Io for Console {
    fn mmio_read(&mut self, _addr: u32) -> u32 {
        0
    }
    fn mmio_write(&mut self, addr: u32, data: u32) {
        match addr {
            0x1000_0014 => self.trace.push(data),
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

fn python() -> Command {
    // `py -3.12` on Windows, `python3` elsewhere.
    if Command::new("py").arg("-3.12").arg("--version").output().is_ok() {
        let mut c = Command::new("py");
        c.arg("-3.12");
        c
    } else {
        Command::new("python3")
    }
}

#[test]
fn generated_programs_match_the_reference_interpreter() {
    let root = kit::repo_root();
    let count = kit::sized(4000, 300);
    let dir = root.join("target").join("basalt_diff");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("programs.jsonl");
    let out = python()
        .arg(root.join("ref").join("basalt_ref.py"))
        .args(["gen", "1", &count.to_string()])
        .arg(&file)
        .output()
        .expect("run the reference interpreter");
    assert!(out.status.success(), "generator failed: {}", String::from_utf8_lossy(&out.stderr));
    println!("{}", String::from_utf8_lossy(&out.stdout).trim());

    let text = std::fs::read_to_string(&file).unwrap();
    let (mut programs, mut traps, mut traced, mut instructions) = (0u64, 0u64, 0u64, 0u64);
    for line in text.lines() {
        let j = Json::parse(line).unwrap();
        let seed = j.get("seed").unwrap().as_i64().unwrap();
        let src = j.get("src").unwrap().as_str().unwrap();
        let want_trace: Vec<u32> = j.get("trace").unwrap().as_arr().unwrap().iter().map(|v| v.as_i64().unwrap() as u32).collect();
        let want_halt = j.get("halt").unwrap().as_i64().unwrap() as u32;

        let c = compile(src, &Options::default()).unwrap_or_else(|e| panic!("seed {seed}: the compiler rejects a generated program: {e}\n{src}"));
        let mut m = Machine::new(Config::default());
        m.load_rom(&c.program.words);
        let mut io = Console::default();
        let mut n = 0u64;
        while io.halted.is_none() {
            n += 1;
            assert!(n < 20_000_000, "seed {seed}: compiled program did not halt\n{src}");
            let r = m.step(&mut io);
            assert!(r.trap.is_none(), "seed {seed}: processor trap {:?} at {:#x}\n{src}", r.trap, r.pc);
        }
        assert_eq!(io.trace, want_trace, "seed {seed}: traced values differ\n{src}");
        assert_eq!(io.halted, Some(want_halt), "seed {seed}: halt code differs (compiled {:#x?}, interpreter {want_halt:#x})\n{src}", io.halted);
        programs += 1;
        traps += (want_halt >= 0x1000 && want_halt < 0x3000) as u64;
        traced += want_trace.len() as u64;
        instructions += n;
    }
    assert_eq!(programs, count);
    println!("{programs} programs, {traced} traced values, {traps} ended in a bounds or division trap, {instructions} instructions executed");
    assert!(traps * 50 > programs, "too few programs exercise the run-time checks");
    if !kit::fast_mode() {
        kit::write_results(
            "basalt",
            &[
                ("diff_programs", Json::from(programs)),
                ("diff_traced_values", Json::from(traced)),
                ("diff_trapping_programs", Json::from(traps)),
                ("diff_instructions", Json::from(instructions)),
                ("diff_mismatches", Json::from(0u64)),
            ],
        );
    }
}

/// The comparison has teeth: compile the same programs with the bounds
/// checks left out and the outcomes stop matching the interpreter.
#[test]
fn a_compiler_without_bounds_checks_is_caught() {
    let root = kit::repo_root();
    let dir = root.join("target").join("basalt_diff");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("teeth.jsonl");
    let out = python()
        .arg(root.join("ref").join("basalt_ref.py"))
        .args(["gen", "900000", "150"])
        .arg(&file)
        .output()
        .expect("run the reference interpreter");
    assert!(out.status.success());
    let text = std::fs::read_to_string(&file).unwrap();
    let mut differing = 0;
    for line in text.lines() {
        let j = Json::parse(line).unwrap();
        let src = j.get("src").unwrap().as_str().unwrap();
        let want_halt = j.get("halt").unwrap().as_i64().unwrap() as u32;
        let want_trace: Vec<u32> = j.get("trace").unwrap().as_arr().unwrap().iter().map(|v| v.as_i64().unwrap() as u32).collect();
        let c = compile(src, &Options { bounds_checks: false, ..Options::default() }).unwrap();
        let mut m = Machine::new(Config::default());
        m.load_rom(&c.program.words);
        let mut io = Console::default();
        let mut n = 0;
        while io.halted.is_none() && n < 2_000_000 {
            n += 1;
            m.step(&mut io);
        }
        if io.halted != Some(want_halt) || io.trace != want_trace {
            differing += 1;
        }
    }
    println!("{differing} of 150 programs behave differently without bounds checks");
    assert!(differing >= 5, "only {differing} programs noticed the missing checks");
}
