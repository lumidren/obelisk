//! A harness around the simulated SoC: clock it, drive its pins, and read
//! the retire port as one record per committed or trapped instruction.

use crate::Cfg;
use quarry::{Design, NodeId, Sim};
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

struct Ports {
    valid: NodeId,
    trap: NodeId,
    irq: NodeId,
    cause: NodeId,
    tval: NodeId,
    pc: NodeId,
    insn: NodeId,
    priv_m: NodeId,
    rd_we: NodeId,
    rd: NodeId,
    rd_data: NodeId,
    ram_we: NodeId,
    ram_addr: NodeId,
    ram_data: NodeId,
    mmio_we: NodeId,
    mmio_re: NodeId,
    addr: NodeId,
    wdata: NodeId,
    mip: NodeId,
    is_csr: NodeId,
    csr: NodeId,
    halted: NodeId,
    halt_code: NodeId,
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
            design.output(name).unwrap_or_else(|| panic!("the SoC has no output '{name}'")).id()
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
        let v = self.sim.values();
        let g = |id: NodeId| v[id as usize];
        if g(self.p.valid) == 0 {
            return None;
        }
        let trap = g(self.p.trap) != 0;
        let addr = g(self.p.addr) as u32;
        let rd_data = g(self.p.rd_data) as u32;
        let ram_word = g(self.p.ram_data);
        Some(Rt {
            cycle,
            pc: g(self.p.pc) as u32,
            insn: g(self.p.insn) as u32,
            priv_m: g(self.p.priv_m) != 0,
            trap,
            irq: g(self.p.irq) != 0,
            cause: g(self.p.cause) as u32,
            tval: g(self.p.tval) as u32,
            rd: (g(self.p.rd_we) != 0).then(|| (g(self.p.rd) as u8, rd_data)),
            ram_write: (g(self.p.ram_we) != 0).then(|| {
                (
                    0x8000_0000 + 4 * g(self.p.ram_addr) as u32,
                    ram_word as u32,
                    (ram_word >> 32) as u8 & 0xF,
                )
            }),
            mmio_write: (g(self.p.mmio_we) != 0).then(|| (addr, g(self.p.wdata) as u32)),
            mmio_read: (g(self.p.mmio_re) != 0).then_some((addr, rd_data)),
            rd_data,
            csr: (g(self.p.is_csr) != 0).then(|| g(self.p.csr) as u32),
            mip: g(self.p.mip) as u32,
        })
    }

    /// Sample the retire port, then take one clock edge.
    pub fn step(&mut self) -> Option<Rt> {
        let r = self.retire();
        self.sim.tick();
        r
    }

    /// The halt code, once the program has written the HALT register.
    pub fn halted(&mut self) -> Option<u32> {
        (self.sim.peek(self.p.halted) != 0).then(|| self.sim.peek(self.p.halt_code) as u32)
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
