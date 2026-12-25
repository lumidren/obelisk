//! Random programs for lockstep runs.
//!
//! A random program lives in RAM, almost all of it tagged shared so that
//! both machine and user mode can execute it. A fixed stub in ROM sets up the trap handler, one
//! catch-all PMP entry and the timer, then jumps to it. The generator mixes:
//!
//! * every RV32IM instruction on corner-biased operands,
//! * loads and stores into a data window whose words carry assorted tags,
//!   aligned and misaligned,
//! * device reads and writes, unmapped addresses, stores to ROM,
//! * forward branches, jumps (some to misaligned targets) and counted loops,
//! * CSR traffic: `mstatus` (MIE, MPRV, MPP), `mtag`, three PMP entries,
//! * drops to user mode and `ecall`s back, illegal instructions, `ebreak`,
//! * a timer interrupt that fires every couple of hundred cycles.
//!
//! Registers x29 to x31 are reserved: x29 points at the data window, x30 and
//! x31 belong to the trap handler and to address-forming sequences. x28 is
//! the loop counter. Random instructions only write x1 to x27.
//!
//! The handler skips the trapping instruction. An `ecall` from user mode
//! returns to machine mode. A program need not terminate: a lockstep run
//! compares whatever executes within its cycle budget.

use kit::Rng;
use rvasm::enc::*;

pub const CODE_BASE: u32 = 0x8000_0000;
pub const DATA_BASE: u32 = 0x8000_4000;
pub const DATA_WORDS: usize = 64;
pub const TAG_SHARED: u8 = 15;
const HALT: u32 = 0x1000_0010;

/// The fixed ROM for random runs.
pub fn stub_rom() -> rvasm::Program {
    let src = "
    la   x30, handler
    csrw mtvec, x30
    li   x30, 0x1FFFFFFF        # PMP entry 3: everything, RWX, lowest priority
    csrw pmpaddr3, x30
    li   x30, 0x1F000000
    csrw pmpcfg0, x30
    li   x30, 0x10000200        # first timer interrupt at cycle 400
    li   x31, 400
    sw   x31, 8(x30)
    sw   x0, 12(x30)
    li   x30, 0x80
    csrw mie, x30
    li   x30, 0x80000000
    jr   x30
handler:
    csrr x31, mcause
    blt  x31, zero, h_irq
    addi x30, x31, -8
    bnez x30, h_skip
    li   x30, 0x1800            # ecall from user mode: return to machine mode
    csrs mstatus, x30
h_skip:
    csrr x30, mepc
    addi x30, x30, 4
    csrw mepc, x30
    mret
h_irq:
    li   x30, 0x10000200        # next timer interrupt 173 cycles from now
    lw   x31, 0(x30)
    addi x31, x31, 173
    sw   x31, 8(x30)
    mret
";
    // Without tags or PMP the CSR writes above trap before mtvec is useful
    // only if mtvec is set first, which it is.
    rvasm::assemble(src, 0).expect("stub assembles")
}

pub struct RandProg {
    pub seed: u64,
    pub code: Vec<u32>,
    /// Tag of every code word. Mostly shared; a few words belong to some
    /// task, so user mode running as another task takes a fetch tag fault.
    pub code_tags: Vec<u8>,
    /// Initial contents and tags of the data window.
    pub data: Vec<(u32, u8)>,
}

struct Gen {
    r: Rng,
    code: Vec<u32>,
}

const TAGS: [u32; 5] = [0, 1, 2, 3, 15];

impl Gen {
    fn rd(&mut self) -> u32 {
        // x0 as a destination now and then: the write must vanish.
        if self.r.chance(1, 16) {
            0
        } else {
            self.r.range(1, 27) as u32
        }
    }
    fn rs(&mut self) -> u32 {
        self.r.below(32) as u32
    }
    fn imm12(&mut self) -> i32 {
        match self.r.below(6) {
            0 => 0,
            1 => -1,
            2 => 2047,
            3 => -2048,
            4 => self.r.below(32) as i32,
            _ => self.r.range(0, 4095) as i32 - 2048,
        }
    }
    fn push(&mut self, w: u32) {
        self.code.push(w);
    }
    fn li(&mut self, rd: u32, v: u32) {
        let [a, b] = li32(rd, v);
        self.push(a);
        self.push(b);
    }

    fn alu_rr(&mut self) {
        let (f3, f7) = *self.r.pick(&[
            (0, 0x00),
            (0, 0x20),
            (1, 0x00),
            (2, 0x00),
            (3, 0x00),
            (4, 0x00),
            (5, 0x00),
            (5, 0x20),
            (6, 0x00),
            (7, 0x00),
        ]);
        let (rd, a, b) = (self.rd(), self.rs(), self.rs());
        self.push(r_type(0x33, f3, f7, rd, a, b));
    }

    fn alu_imm(&mut self) {
        let (rd, a) = (self.rd(), self.rs());
        if self.r.chance(1, 4) {
            let (f3, f7) = *self.r.pick(&[(1, 0x00), (5, 0x00), (5, 0x20)]);
            let sh = self.r.below(32) as u32;
            self.push(r_type(0x13, f3, f7, rd, a, sh));
        } else {
            let f3 = *self.r.pick(&[0, 0, 2, 3, 4, 6, 7]);
            let imm = self.imm12();
            self.push(i_type(0x13, f3, rd, a, imm));
        }
    }

    fn muldiv(&mut self) {
        let f3 = self.r.below(8) as u32;
        let (rd, a, b) = (self.rd(), self.rs(), self.rs());
        self.push(r_type(0x33, f3, 0x01, rd, a, b));
    }

    fn data_offset(&mut self, size: u32) -> i32 {
        let off = self.r.below((DATA_WORDS * 4) as u64) as i32;
        if self.r.chance(1, 6) {
            off // any alignment
        } else {
            off & !(size as i32 - 1)
        }
    }

    fn load(&mut self) {
        let f3 = *self.r.pick(&[0, 1, 2, 2, 4, 5]);
        let size = [1, 2, 4, 0, 1, 2][f3 as usize];
        let off = self.data_offset(size);
        let rd = self.rd();
        self.push(i_type(0x03, f3, rd, 29, off));
    }

    fn store(&mut self) {
        let f3 = *self.r.pick(&[0, 1, 2, 2]);
        let off = self.data_offset(1 << f3);
        let rs2 = self.rs();
        self.push(s_type(0x23, f3, 29, rs2, off));
    }

    /// Accesses outside the data window: devices, ROM, nothing at all.
    fn far_access(&mut self) {
        const DEVICE: [u32; 12] = [
            0x1000_0000, // SYSCTL id
            0x1000_0004, // SYSCTL status
            0x1000_0008, // DEVTAG
            0x1000_0200, // mtime
            0x1000_0208, // mtimecmp low
            0x1000_0304, // WDT period (the watchdog stays disabled)
            0x1000_0404, // LEDs
            0x1000_0700, // OUT data
            0x1000_0704, // OUT safe word
            0x1000_070C, // OUT pins
            0x1000_0104, // UART0 status
            0x1000_0504, // SPI status
        ];
        let addr = match self.r.below(8) {
            0 => 0x4000_0000,                        // unmapped
            1 => (self.r.below(64) * 4) as u32,      // ROM
            2 => 0x1000_0701,                        // misaligned device address
            _ => *self.r.pick(&DEVICE),
        };
        self.li(31, addr);
        if self.r.chance(1, 2) {
            let f3 = *self.r.pick(&[2, 2, 2, 0, 5]);
            let rd = self.rd();
            self.push(i_type(0x03, f3, rd, 31, 0));
        } else {
            let f3 = *self.r.pick(&[2, 2, 2, 0, 1]);
            // Device writes use small values: a huge timer compare value
            // would switch the interrupt off for the rest of the run.
            let rs2 = if addr == 0x1000_0208 { 0 } else { self.rs() };
            self.push(s_type(0x23, f3, 31, rs2, 0));
        }
    }

    fn branch(&mut self) {
        let f3 = *self.r.pick(&[0, 1, 4, 5, 6, 7]);
        let a = self.rs();
        let b = if self.r.chance(1, 5) { a } else { self.rs() };
        let off = 4 * self.r.range(2, 10) as i32;
        self.push(b_type(f3, a, b, off));
    }

    fn jump(&mut self) {
        let rd = self.rd();
        let off = 4 * self.r.range(2, 10) as i32;
        if self.r.chance(1, 2) {
            self.push(jal(rd, off));
        } else {
            // auipc x31, 0 ; jalr rd, x31, off  (sometimes to a misaligned target)
            self.push(auipc(31, 0));
            let off = if self.r.chance(1, 8) { off | 2 } else { off | self.r.below(2) as i32 };
            self.push(jalr(rd, 31, off));
        }
    }

    fn csr_op(&mut self) {
        match self.r.below(12) {
            0 | 1 => {
                // mstatus: MIE, MPIE, MPP, MPRV in any combination.
                let v = self.r.next_u32() & 0x0002_1888;
                self.li(31, v);
                let f3 = *self.r.pick(&[1, 2, 3]);
                let rd = self.rd();
                self.push(csr(f3, rd, 0x300, 31));
            }
            2 => {
                let rd = self.rd();
                let f3 = *self.r.pick(&[6, 7]); // csrrsi / csrrci mstatus, MIE
                self.push(csr(f3, rd, 0x300, 8));
            }
            3 | 4 => {
                // mtag: owner, store tag, RETAG.
                let v = *self.r.pick(&TAGS) | *self.r.pick(&TAGS) << 4 | (self.r.below(2) as u32) << 8;
                self.li(31, v);
                let rd = self.rd();
                self.push(csr(1, rd, 0x7C0, 31));
            }
            5 | 6 => {
                // A PMP address near the data window or the code.
                let n = self.r.below(3) as u32;
                let base = if self.r.chance(1, 2) { DATA_BASE } else { CODE_BASE };
                let mut v = (base >> 2) + self.r.below(96) as u32;
                if self.r.chance(1, 3) {
                    v |= (1 << self.r.below(6)) - 1; // a NAPOT-shaped value
                }
                self.li(31, v);
                self.push(csr(1, 0, 0x3B0 + n, 31));
            }
            7 => {
                // PMP configuration for entries 0 to 2, never locked; entry 3 stays.
                let v = 0x1F00_0000 | (self.r.next_u32() & 0x001F_1F1F);
                self.li(31, v);
                self.push(csr(1, 0, 0x3A0, 31));
            }
            8 => {
                let c = *self.r.pick(&[0x340, 0x341, 0x342, 0x343]);
                let f3 = *self.r.pick(&[1, 2, 3]);
                let (rd, rs1) = (self.rd(), self.rs());
                self.push(csr(f3, rd, c, rs1));
            }
            9 => {
                // Read-only views.
                let c = *self.r.pick(&[0x301, 0x344, 0xB00, 0xB80, 0xB02, 0xB82, 0xF11, 0x304, 0x305]);
                let rd = self.rd();
                self.push(csr(2, rd, c, 0));
            }
            10 => {
                let v = *self.r.pick(&[0x80u32, 0x80, 0x880, 0]);
                self.li(31, v);
                self.push(csr(1, 0, 0x304, 31));
            }
            _ => {
                let c = *self.r.pick(&[0x340, 0x300, 0x7C0]);
                let f3 = *self.r.pick(&[5, 6, 7]);
                let rd = self.rd();
                let imm = self.r.below(32) as u32;
                self.push(csr(f3, rd, c, imm));
            }
        }
    }

    fn odd(&mut self) {
        let w = *self.r.pick(&[
            0xFFFF_FFFF,
            0x0000_0000,
            0x0000_400B,
            0x4000_1033,          // SLL with funct7 = 0x20
            0x0200_2063,          // BRANCH with funct3 = 2
            0x0000_3003,          // LOAD with funct3 = 3
            0x0000_3023,          // STORE with funct3 = 3
            0x0000_1067,          // JALR with funct3 = 1
            csr(1, 0, 0xF11, 1),  // write a read-only CSR
            csr(2, 1, 0x7FF, 0),  // a CSR that does not exist
            csr(2, 1, 0xC00, 0),  // the user-level cycle counter is not implemented
            WFI,
            FENCE,
            FENCE_I,
            ECALL,
            EBREAK,
        ]);
        self.push(w);
    }

    /// Continue at the next instruction in user mode.
    fn enter_user(&mut self) {
        self.push(auipc(31, 0));
        self.push(addi(31, 31, 28));
        self.push(csr(1, 0, 0x341, 31)); // mepc = the instruction after mret
        self.li(31, 0x1800);
        self.push(csr(3, 0, 0x300, 31)); // MPP = user
        self.push(MRET);
    }

    fn counted_loop(&mut self) {
        let n = self.r.range(2, 5) as i32;
        self.push(addi(28, 0, n));
        let start = self.code.len();
        for _ in 0..self.r.range(2, 6) {
            match self.r.below(5) {
                0 => self.load(),
                1 => self.store(),
                2 => self.alu_imm(),
                _ => self.alu_rr(),
            }
        }
        self.push(addi(28, 28, -1));
        let back = 4 * (start as i32 - self.code.len() as i32);
        self.push(b_type(1, 28, 0, back));
    }
}

/// Generate the random program for `seed` with about `len` body instructions.
pub fn generate(seed: u64, len: usize) -> RandProg {
    let mut g = Gen { r: Rng::new(seed ^ 0x7072_6F67), code: Vec::new() };
    for x in 1..=28 {
        let v = g.r.corner_bits(32) as u32;
        g.li(x, v);
    }
    g.li(29, DATA_BASE);
    let body_start = g.code.len();
    // Each program leans towards one kind of behaviour, so that some runs
    // spend long stretches in user mode and others hammer memory.
    let user_bias = g.r.below(4);
    while g.code.len() - body_start < len {
        match g.r.below(100) {
            0..=21 => g.alu_rr(),
            22..=36 => g.alu_imm(),
            37..=41 => g.muldiv(),
            42..=44 => {
                let (rd, v) = (g.rd(), g.r.below(1 << 20) as u32);
                let w = if g.r.chance(1, 2) { lui(rd, v) } else { auipc(rd, v) };
                g.push(w);
            }
            45..=56 => g.load(),
            57..=68 => g.store(),
            69..=72 => g.far_access(),
            73..=80 => g.branch(),
            81..=83 => g.jump(),
            84..=90 => g.csr_op(),
            91..=93 => g.odd(),
            94..=95 => g.counted_loop(),
            _ => {
                if g.r.below(4) <= user_bias {
                    g.enter_user();
                } else {
                    g.push(ECALL);
                }
            }
        }
    }
    // Landing strip for the last forward branches, then try to halt:
    // get back to machine mode, drop MPRV, write HALT.
    for _ in 0..12 {
        g.push(NOP);
    }
    g.push(ECALL);
    g.li(30, 0x0002_0000);
    g.push(csr(3, 0, 0x300, 30));
    g.li(30, HALT);
    g.push(s_type(0x23, 2, 30, 0, 0));
    g.push(jal(0, 0));

    let data = (0..DATA_WORDS).map(|_| (g.r.corner_bits(32) as u32, *g.r.pick(&TAGS) as u8)).collect();
    let code_tags = (0..g.code.len())
        .map(|i| if i >= body_start && g.r.chance(1, 40) { *g.r.pick(&TAGS) as u8 } else { TAG_SHARED })
        .collect();
    RandProg { seed, code: g.code, code_tags, data }
}
