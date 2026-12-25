//! Lockstep: run the pipeline and the reference model side by side and
//! compare every retired instruction.
//!
//! The pipeline is the device under test. For each record on its retire port
//! the reference model executes one instruction (or takes the same
//! interrupt), and the two must agree on the program counter, the
//! instruction, the privilege, whether and why it trapped, the register
//! written and every memory or device write.
//!
//! Three things the model cannot know are handed to it from the pipeline:
//! values read from devices, the cycle counter, and the moment an interrupt
//! arrives. For interrupts the model still checks that taking one at that
//! point is legal in its own state.

#![allow(dead_code)]

use iss::{Config, Io, Machine};
use menhir::tb::{Rt, Soc};
use menhir::Cfg;

/// Feeds the model the values the pipeline observed.
#[derive(Default)]
pub struct Oracle {
    pub read_value: u32,
    pub mcycle: u64,
    pub mip: u32,
}

impl Io for Oracle {
    fn mmio_read(&mut self, _addr: u32) -> u32 {
        self.read_value
    }
    fn mmio_write(&mut self, _addr: u32, _data: u32) {}
    fn mcycle(&mut self) -> u64 {
        self.mcycle
    }
    fn mip(&mut self) -> u32 {
        self.mip
    }
}

pub struct Lockstep {
    pub soc: Soc,
    pub model: Machine,
    pub retired: u64,
    pub traps: u64,
    pub interrupts: u64,
    /// Coverage: exceptions by cause, and instructions retired in user mode.
    pub cause_hist: [u64; 32],
    pub user_instructions: u64,
    /// The last few records, for the failure report.
    history: Vec<String>,
}

pub fn model_config(cfg: &Cfg) -> Config {
    Config {
        rom_words: cfg.rom_words as usize,
        ram_words: cfg.ram_words as usize,
        tags: cfg.tags,
        pmp: cfg.pmp,
    }
}

impl Lockstep {
    pub fn new(cfg: &Cfg, rom: &[u32]) -> Lockstep {
        let soc = Soc::new(cfg, rom);
        let mut model = Machine::new(model_config(cfg));
        model.load_rom(rom);
        Lockstep {
            soc,
            model,
            retired: 0,
            traps: 0,
            interrupts: 0,
            cause_hist: [0; 32],
            user_instructions: 0,
            history: Vec::new(),
        }
    }

    /// A harness around an already built (possibly altered) design.
    pub fn from_design(cfg: &Cfg, design: std::sync::Arc<quarry::Design>) -> Lockstep {
        let soc = Soc::from_design(cfg, design);
        let model = Machine::new(model_config(cfg));
        Lockstep {
            soc,
            model,
            retired: 0,
            traps: 0,
            interrupts: 0,
            cause_hist: [0; 32],
            user_instructions: 0,
            history: Vec::new(),
        }
    }

    /// Replace the ROM contents of both machines and return to power-on.
    pub fn set_rom(&mut self, words: &[u32]) {
        let mut rom = vec![0u32; self.model.cfg.rom_words];
        rom[..words.len()].copy_from_slice(words);
        self.model.rom = rom;
        self.reset();
    }

    /// A harness whose model is configured differently from the pipeline.
    /// Used only to show that a disagreement is detected.
    pub fn with_model(cfg: &Cfg, model_cfg: Config, rom: &[u32]) -> Lockstep {
        let mut ls = Lockstep::new(cfg, rom);
        ls.model = Machine::new(model_cfg);
        ls.model.load_rom(rom);
        ls
    }

    /// Return both machines to power-on with the same ROM, for the next program.
    pub fn reset(&mut self) {
        self.soc.sim.reset();
        self.soc.sim.set("uart0_rx", 1);
        self.soc.sim.set("rs485_rx", 1);
        let rom = self.model.rom.clone();
        // The simulated ROM follows the model's, so one built design can run many programs.
        let image: Vec<u64> = rom.iter().map(|&w| w as u64).collect();
        self.soc.sim.mem_load(self.soc.rom, 0, &image);
        self.model = Machine::new(self.model.cfg);
        self.model.rom = rom;
        self.retired = 0;
        self.traps = 0;
        self.interrupts = 0;
        self.history.clear();
    }

    /// Preload RAM in both machines.
    pub fn load_ram(&mut self, addr: u32, words: &[u32], tag: u8) {
        self.model.load_ram(addr, words, tag);
        let base = ((addr - 0x8000_0000) / 4) as usize;
        let tag = if self.soc.cfg.tags { tag } else { 0 };
        let data: Vec<u64> = words.iter().map(|&w| w as u64 | (tag as u64) << 32).collect();
        self.soc.sim.mem_load(self.soc.ram, base, &data);
    }

    fn fail(&self, rt: &Rt, what: String) -> String {
        format!(
            "lockstep mismatch at cycle {} after {} instructions: {}\n  pipeline: {:x?}\n  recent:\n    {}",
            rt.cycle,
            self.retired,
            what,
            rt,
            self.history.join("\n    ")
        )
    }

    /// Compare one retire record against the model.
    pub fn check(&mut self, rt: &Rt) -> Result<(), String> {
        if self.history.len() >= 12 {
            self.history.remove(0);
        }
        self.history.push(format!(
            "c{} pc={:08x} insn={:08x} {}{}",
            rt.cycle,
            rt.pc,
            rt.insn,
            if rt.priv_m { "M" } else { "U" },
            if rt.irq {
                format!(" IRQ {}", rt.cause)
            } else if rt.trap {
                format!(" TRAP {} tval={:08x}", rt.cause, rt.tval)
            } else {
                String::new()
            }
        ));
        if self.model.pc != rt.pc {
            return Err(self.fail(rt, format!("pc: model {:#x}", self.model.pc)));
        }
        let model_m = self.model.privilege == iss::PRIV_M;
        if model_m != rt.priv_m {
            return Err(self.fail(rt, format!("privilege: model {}", self.model.privilege)));
        }
        if rt.irq {
            match self.model.pending_interrupt(rt.mip) {
                Some(irq) if irq == rt.cause => {}
                other => {
                    return Err(self.fail(rt, format!("interrupt {} is not what the model would take ({other:?})", rt.cause)))
                }
            }
            self.model.take_interrupt(rt.cause);
            self.interrupts += 1;
            return Ok(());
        }
        // The pipeline did not take an interrupt here, so none may be due.
        if let Some(irq) = self.model.pending_interrupt(rt.mip) {
            return Err(self.fail(rt, format!("the model would take interrupt {irq} here")));
        }
        let mut oracle = Oracle { read_value: rt.rd_data, mip: rt.mip, mcycle: 0 };
        match rt.csr {
            Some(0xB00) => oracle.mcycle = rt.rd_data as u64,
            Some(0xB80) => oracle.mcycle = (rt.rd_data as u64) << 32,
            _ => {}
        }
        let r = self.model.exec(&mut oracle);
        let fetch_fault = matches!(r.trap, Some(t) if t.cause == iss::CAUSE_FETCH_ACCESS || t.cause == iss::CAUSE_TAG_FETCH);
        if !fetch_fault && r.insn != rt.insn {
            return Err(self.fail(rt, format!("instruction: model {:#010x}", r.insn)));
        }
        match (r.trap, rt.trap) {
            (None, false) => {}
            (Some(t), true) => {
                if t.cause != rt.cause || t.tval != rt.tval {
                    return Err(self.fail(rt, format!("trap: model cause {} tval {:#x}", t.cause, t.tval)));
                }
                self.traps += 1;
                self.cause_hist[(t.cause & 31) as usize] += 1;
            }
            (m, _) => return Err(self.fail(rt, format!("trap: model {m:?}"))),
        }
        if r.rd != rt.rd {
            return Err(self.fail(rt, format!("register write: model {:x?}", r.rd)));
        }
        let ram = r.ram_write.map(|(a, w, t)| (a, w, if self.soc.cfg.tags { t } else { 0 }));
        if ram != rt.ram_write {
            return Err(self.fail(rt, format!("RAM write: model {ram:x?}")));
        }
        if r.mmio_write != rt.mmio_write {
            return Err(self.fail(rt, format!("device write: model {:x?}", r.mmio_write)));
        }
        if r.trap.is_none() {
            self.retired += 1;
            if !rt.priv_m {
                self.user_instructions += 1;
            }
        }
        Ok(())
    }

    /// Advance one clock cycle, checking whatever retires.
    pub fn cycle(&mut self) -> Result<Option<Rt>, String> {
        let rt = self.soc.step();
        if let Some(rt) = &rt {
            self.check(rt)?;
        }
        Ok(rt)
    }

    /// Run until the program halts. Returns the halt code.
    pub fn run_to_halt(&mut self, max_cycles: u64) -> Result<u32, String> {
        for _ in 0..max_cycles {
            if let Some(code) = self.soc.halted() {
                return Ok(code);
            }
            self.cycle()?;
        }
        Err(format!("no halt after {max_cycles} cycles (pc {:#x})", self.model.pc))
    }

    /// Compare the full architectural state: registers, CSRs through the
    /// model's view, RAM contents and tags.
    pub fn compare_state(&mut self) -> Result<(), String> {
        // Let the last register write reach the register file.
        self.soc.sim.eval();
        for i in 0..32 {
            let dut = self.soc.x(i);
            // The write-back register may still hold the newest value.
            let pending = self.soc.sim.peek_name("w_we") != 0 && self.soc.sim.peek_name("w_rd") == i as u64;
            let dut = if pending { self.soc.sim.peek_name("w_data") as u32 } else { dut };
            if dut != self.model.x[i] {
                return Err(format!("x{i}: pipeline {dut:#x}, model {:#x}", self.model.x[i]));
            }
        }
        let ram = self.soc.sim.mem_slice(self.soc.ram);
        for (i, &w) in ram.iter().enumerate() {
            let (word, tag) = (w as u32, (w >> 32) as u8);
            if word != self.model.ram[i] {
                return Err(format!("RAM word {i}: pipeline {word:#x}, model {:#x}", self.model.ram[i]));
            }
            if self.soc.cfg.tags && tag != self.model.tags[i] {
                return Err(format!("tag of RAM word {i}: pipeline {tag}, model {}", self.model.tags[i]));
            }
        }
        let csr = |s: &mut Soc, name: &str| s.sim.peek_name(name);
        let checks: Vec<(&str, u64, u64)> = vec![
            ("mscratch", csr(&mut self.soc, "mscratch"), self.model.mscratch as u64),
            ("mepc", csr(&mut self.soc, "mepc") << 2, self.model.mepc as u64),
            ("mtvec", csr(&mut self.soc, "mtvec") << 2, self.model.mtvec as u64),
            ("mtval", csr(&mut self.soc, "mtval"), self.model.mtval as u64),
            ("mstatus", csr(&mut self.soc, "mem.mstatus"), (self.model.mstatus | 1 << 21) as u64),
            ("minstret", csr(&mut self.soc, "minstret"), self.model.minstret),
        ];
        for (name, dut, model) in checks {
            if dut != model {
                return Err(format!("{name}: pipeline {dut:#x}, model {model:#x}"));
            }
        }
        Ok(())
    }
}
