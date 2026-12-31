//! A harness around the simulated SoC: clock it, drive its pins, and read
//! the retire port as one record per committed or trapped instruction.

use crate::Cfg;
use quarry::{Design, Sim};
use std::sync::Arc;

/// What the instruction in the commit stage did this cycle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rt {
    pub cycle: u64,
    pub pc: u32,
    pub insn: u32,
    pub priv_m: bool,
    pub trap: bool,
    pub irq: bool,
    pub cause: u32,
    pub tval: u32,
    /// Register written (never x0).
    pub rd: Option<(u8, u32)>,
    /// RAM write: (byte address of the word, new word, new tag).
    pub ram_write: Option<(u32, u32, u8)>,
    /// Device write: (address, data).
    pub mmio_write: Option<(u32, u32)>,
    /// Device read: (address, data).
    pub mmio_read: Option<(u32, u32)>,
    /// The value the instruction would write to its register.
    pub rd_data: u32,
    /// CSR number if this is a committed CSR instruction.
    pub csr: Option<u32>,
    pub mip: u32,
}

/// Positions in `Design::outputs`.
struct Ports {
    valid: usize,
    trap: usize,
    irq: usize,
    cause: usize,
    tval: usize,
    pc: usize,
    insn: usize,
    priv_m: usize,
    rd_we: usize,
    rd: usize,
    rd_data: usize,
    ram_we: usize,
    ram_addr: usize,
    ram_data: usize,
    mmio_we: usize,
    mmio_re: usize,
    addr: usize,
    wdata: usize,
    mip: usize,
    is_csr: usize,
    csr: usize,
    halted: usize,
    halt_code: usize,
}

impl Ports {
    /// The retire record in a set of output values, if an instruction is there.
    #[inline]
    fn record(&self, cycle: u64, g: impl Fn(usize) -> u64) -> Option<Rt> {
        if g(self.valid) == 0 {
            return None;
        }
        let trap = g(self.trap) != 0;
        let addr = g(self.addr) as u32;
        let rd_data = g(self.rd_data) as u32;
        let ram_word = g(self.ram_data);
        Some(Rt {
            cycle,
            pc: g(self.pc) as u32,
            insn: g(self.insn) as u32,
            priv_m: g(self.priv_m) != 0,
            trap,
            irq: g(self.irq) != 0,
            cause: g(self.cause) as u32,
            tval: g(self.tval) as u32,
            rd: (g(self.rd_we) != 0).then(|| (g(self.rd) as u8, rd_data)),
            ram_write: (g(self.ram_we) != 0).then(|| {
                (
                    0x8000_0000 + 4 * g(self.ram_addr) as u32,
                    ram_word as u32,
                    (ram_word >> 32) as u8 & 0xF,
                )
            }),
            mmio_write: (g(self.mmio_we) != 0).then(|| (addr, g(self.wdata) as u32)),
            mmio_read: (g(self.mmio_re) != 0).then_some((addr, rd_data)),
            rd_data,
            csr: (g(self.is_csr) != 0).then(|| g(self.csr) as u32),
            mip: g(self.mip) as u32,
        })
    }
}

pub struct Soc {
    pub cfg: Cfg,
    pub design: Arc<Design>,
    pub sim: Sim,
    p: Ports,
    pub ram: usize,
    pub rom: usize,
    pub regs: usize,
}

impl Soc {
    pub fn new(cfg: &Cfg, rom: &[u32]) -> Soc {
        Soc::from_design(cfg, Arc::new(crate::build(cfg, rom)))
    }

    pub fn from_design(cfg: &Cfg, design: Arc<Design>) -> Soc {
        let o = |name: &str| {
            design.outputs.iter().position(|p| p.name == name).unwrap_or_else(|| panic!("the SoC has no output '{name}'"))
        };
        let p = Ports {
            valid: o("rt_valid"),
            trap: o("rt_trap"),
            irq: o("rt_irq"),
            cause: o("rt_cause"),
            tval: o("rt_tval"),
            pc: o("rt_pc"),
            insn: o("rt_insn"),
            priv_m: o("rt_priv_m"),
            rd_we: o("rt_rd_we"),
            rd: o("rt_rd"),
            rd_data: o("rt_rd_data"),
            ram_we: o("rt_ram_we"),
            ram_addr: o("rt_ram_addr"),
            ram_data: o("rt_ram_data"),
            mmio_we: o("rt_mmio_we"),
            mmio_re: o("rt_mmio_re"),
            addr: o("rt_addr"),
            wdata: o("rt_wdata"),
            mip: o("rt_mip"),
            is_csr: o("rt_is_csr"),
            csr: o("rt_csr"),
            halted: o("halted"),
            halt_code: o("halt_code"),
        };
        let mut sim = Sim::new(design.clone());
        // Idle levels of the serial lines.
        sim.set("uart0_rx", 1);
        sim.set("rs485_rx", 1);
        Soc {
            cfg: *cfg,
            ram: design.mem("ram").expect("ram"),
            rom: design.mem("rom").expect("rom"),
            regs: design.mem("regs").expect("regs"),
            design,
            sim,
            p,
        }
    }

    /// The retire record of the current cycle, if the commit stage holds an
    /// instruction. Does not advance the clock.
    pub fn retire(&mut self) -> Option<Rt> {
        let cycle = self.sim.cycle();
        let outputs = &self.design.outputs;
        let v = self.sim.values();
        self.p.record(cycle, |i| v[outputs[i].node as usize])
    }

    /// Sample the retire port, then take one clock edge. Uses the compiled
    /// code when it is attached.
    pub fn step(&mut self) -> Option<Rt> {
        if self.sim.has_native() {
            let cycle = self.sim.cycle();
            let v = self.sim.fast_tick();
            return self.p.record(cycle, |i| v[i]);
        }
        let r = self.retire();
        self.sim.tick();
        r
    }

    /// Value an output had during the last cycle run by `step` on compiled
    /// code. `port` is its position in `Design::outputs`.
    pub fn last_out(&self, port: usize) -> u64 {
        self.sim.last_outputs()[port]
    }

    /// The halt code, once the program has written the HALT register.
    pub fn halted(&mut self) -> Option<u32> {
        let node = |p: usize| self.design.outputs[p].node;
        let (halted, code) = (node(self.p.halted), node(self.p.halt_code));
        (self.sim.peek(halted) != 0).then(|| self.sim.peek(code) as u32)
    }

    /// Run until HALT is written or `max_cycles` pass. Returns the code.
    pub fn run(&mut self, max_cycles: u64) -> Option<u32> {
        for _ in 0..max_cycles {
            if let Some(c) = self.halted() {
                return Some(c);
            }
            self.sim.tick();
        }
        self.halted()
    }

    /// Register `x<n>` as stored in the register file.
    pub fn x(&self, n: usize) -> u32 {
        self.sim.mem_peek(self.regs, n) as u32
    }

    /// RAM word at a byte address, without its tag.
    pub fn ram_word(&self, addr: u32) -> u32 {
        self.sim.mem_peek(self.ram, ((addr - 0x8000_0000) / 4) as usize) as u32
    }

    /// Tag of the RAM word at a byte address.
    pub fn ram_tag(&self, addr: u32) -> u8 {
        (self.sim.mem_peek(self.ram, ((addr - 0x8000_0000) / 4) as usize) >> 32) as u8
    }

    /// Value of an output pin group by name.
    pub fn pin(&mut self, name: &str) -> u64 {
        self.sim.out(name)
    }
}
