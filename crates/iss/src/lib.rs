//! Instruction-level reference model of the OBELISK processor.
//!
//! This is the independent side of the lockstep comparison (claim C6). It is
//! written straight from the RISC-V unprivileged and privileged
//! specifications plus sections 4 to 9 of `docs/architecture.md`, as plainly
//! as possible: one instruction per call, no pipeline, no timing. It shares
//! no code with the pipelined implementation and depends on no other crate.
//!
//! What is modelled: RV32IM, Zicsr, machine and user modes, traps and
//! interrupts, four PMP entries, `mstatus.MPRV`, memory tags, device owner
//! tags. Devices other than the tag registers of SYSCTL are outside the model
//! and reached through the [`Io`] trait.

pub const ROM_BASE: u32 = 0x0000_0000;
pub const MMIO_BASE: u32 = 0x1000_0000;
pub const MMIO_SIZE: u32 = 0x800;
pub const RAM_BASE: u32 = 0x8000_0000;

pub const SYSCTL_DEVTAG: u32 = MMIO_BASE + 0x08;
pub const SYSCTL_DEVLOCK: u32 = MMIO_BASE + 0x0C;

pub const PRIV_U: u8 = 0;
pub const PRIV_M: u8 = 3;

// Exception causes.
pub const CAUSE_FETCH_MISALIGNED: u32 = 0;
pub const CAUSE_FETCH_ACCESS: u32 = 1;
pub const CAUSE_ILLEGAL: u32 = 2;
pub const CAUSE_BREAKPOINT: u32 = 3;
pub const CAUSE_LOAD_MISALIGNED: u32 = 4;
pub const CAUSE_LOAD_ACCESS: u32 = 5;
pub const CAUSE_STORE_MISALIGNED: u32 = 6;
pub const CAUSE_STORE_ACCESS: u32 = 7;
pub const CAUSE_ECALL_U: u32 = 8;
pub const CAUSE_ECALL_M: u32 = 11;
pub const CAUSE_TAG_FETCH: u32 = 24;
pub const CAUSE_TAG_LOAD: u32 = 25;
pub const CAUSE_TAG_STORE: u32 = 26;
pub const IRQ_TIMER: u32 = 7;
pub const IRQ_EXTERNAL: u32 = 11;
pub const INTERRUPT: u32 = 0x8000_0000;

// mstatus bits.
const MIE: u32 = 1 << 3;
const MPIE: u32 = 1 << 7;
const MPP: u32 = 3 << 11;
const MPRV: u32 = 1 << 17;
const TW: u32 = 1 << 21;

pub const TAG_KERNEL: u8 = 0;
pub const TAG_SHARED: u8 = 15;

/// Build-time protection switches. Turning one off gives the baseline build
/// used for comparison; nothing can change them at run time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub rom_words: usize,
    pub ram_words: usize,
    pub tags: bool,
    pub pmp: bool,
}

impl Default for Config {
    fn default() -> Config {
        Config { rom_words: 16 * 1024, ram_words: 32 * 1024, tags: true, pmp: true }
    }
}

/// Everything outside the hart and its memory.
pub trait Io {
    /// Read a device register (word aligned, inside the MMIO window).
    fn mmio_read(&mut self, addr: u32) -> u32;
    fn mmio_write(&mut self, addr: u32, data: u32);
    /// The cycle counter, which the model cannot know.
    fn mcycle(&mut self) -> u64;
    /// Interrupt lines as `mip` bits (bit 7 timer, bit 11 external).
    fn mip(&mut self) -> u32;
}

/// An `Io` with no devices: reads give zero, writes vanish.
pub struct NoIo;
impl Io for NoIo {
    fn mmio_read(&mut self, _addr: u32) -> u32 {
        0
    }
    fn mmio_write(&mut self, _addr: u32, _data: u32) {}
    fn mcycle(&mut self) -> u64 {
        0
    }
    fn mip(&mut self) -> u32 {
        0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trap {
    pub cause: u32,
    pub tval: u32,
}

/// What one step did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Retire {
    pub pc: u32,
    pub insn: u32,
    /// Privilege the instruction ran in.
    pub privilege: u8,
    /// `Some` if the step ended in a trap (exception or interrupt).
    pub trap: Option<Trap>,
    /// Register written, if any (never x0).
    pub rd: Option<(u8, u32)>,
    /// RAM word written: (byte address of the word, new word, new tag).
    pub ram_write: Option<(u32, u32, u8)>,
    /// Device register written: (address, data).
    pub mmio_write: Option<(u32, u32)>,
    pub next_pc: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    Fetch,
    Load,
    Store,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Region {
    Rom,
    Mmio,
    Ram,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Machine {
    pub cfg: Config,
    pub pc: u32,
    pub x: [u32; 32],
    pub privilege: u8,
    pub mstatus: u32,
    pub mie: u32,
    pub mtvec: u32,
    pub mscratch: u32,
    pub mepc: u32,
    pub mcause: u32,
    pub mtval: u32,
    pub pmpcfg: [u8; 4],
    pub pmpaddr: [u32; 4],
    pub mtag: u32,
    pub minstret: u64,
    pub devtag: [u8; 8],
    pub devlock: bool,
    pub rom: Vec<u32>,
    pub ram: Vec<u32>,
    pub tags: Vec<u8>,
}

impl Machine {
    pub fn new(cfg: Config) -> Machine {
        Machine {
            cfg,
            pc: ROM_BASE,
            x: [0; 32],
            privilege: PRIV_M,
            mstatus: 0,
            mie: 0,
            mtvec: 0,
            mscratch: 0,
            mepc: 0,
            mcause: 0,
            mtval: 0,
            pmpcfg: [0; 4],
            pmpaddr: [0; 4],
            mtag: 0,
            minstret: 0,
            devtag: [0; 8],
            devlock: false,
            rom: vec![0; cfg.rom_words],
            ram: vec![0; cfg.ram_words],
            tags: vec![0; cfg.ram_words],
        }
    }

    pub fn load_rom(&mut self, words: &[u32]) {
        self.rom[..words.len()].copy_from_slice(words);
    }

    /// Copy words into RAM at a byte address, giving them `tag`.
    pub fn load_ram(&mut self, addr: u32, words: &[u32], tag: u8) {
        let base = ((addr - RAM_BASE) / 4) as usize;
        for (i, w) in words.iter().enumerate() {
            self.ram[base + i] = *w;
            self.tags[base + i] = tag;
        }
    }

    fn mstatus_read(&self) -> u32 {
        self.mstatus | TW
    }

    /// The owner tag of the running task.
    fn owner(&self) -> u8 {
        (self.mtag & 0xF) as u8
    }

    fn region(&self, addr: u32) -> Option<Region> {
        if (addr as usize) < self.cfg.rom_words * 4 {
            Some(Region::Rom)
        } else if (MMIO_BASE..MMIO_BASE + MMIO_SIZE).contains(&addr) {
            Some(Region::Mmio)
        } else if addr >= RAM_BASE && ((addr - RAM_BASE) as usize) < self.cfg.ram_words * 4 {
            Some(Region::Ram)
        } else {
            None
        }
    }

    /// PMP check for one 4-byte granule. Privileged specification 3.7.
    fn pmp_allows(&self, addr: u32, acc: Access, privilege: u8) -> bool {
        if !self.cfg.pmp {
            return true;
        }
        let a = addr >> 2; // 30-bit word address
        for i in 0..4 {
            let cfg = self.pmpcfg[i];
            let mode = (cfg >> 3) & 3;
            let pa = self.pmpaddr[i];
            let hit = match mode {
                0 => false,
                1 => {
                    let lo = if i == 0 { 0 } else { self.pmpaddr[i - 1] };
                    lo <= a && a < pa
                }
                2 => a == pa,
                _ => {
                    // NAPOT: the trailing ones of pmpaddr, plus one more bit, are don't-care.
                    let dontcare = (pa ^ pa.wrapping_add(1)) & 0x3FFF_FFFF;
                    (a ^ pa) & !dontcare & 0x3FFF_FFFF == 0
                }
            };
            if hit {
                let locked = cfg & 0x80 != 0;
                if privilege == PRIV_M && !locked {
                    return true;
                }
                return match acc {
                    Access::Load => cfg & 1 != 0,
                    Access::Store => cfg & 2 != 0,
                    Access::Fetch => cfg & 4 != 0,
                };
            }
        }
        // No entry matched.
        privilege == PRIV_M
    }

    /// Tag rules T3 to T6. `tag` is the tag of the word or device slot.
    fn tag_allows(&self, tag: u8, acc: Access, privilege: u8) -> bool {
        if !self.cfg.tags || privilege == PRIV_M {
            return true;
        }
        // Tags 0 (kernel) and 15 (shared) are never owned by a task, whatever
        // the owner register holds.
        let own = tag == self.owner() && tag != TAG_KERNEL && tag != TAG_SHARED;
        match acc {
            Access::Store => own,
            Access::Load | Access::Fetch => own || tag == TAG_SHARED,
        }
    }

    /// All checks for one access, in the order the architecture fixes:
    /// misaligned, then access fault, then tag fault.
    fn check(&self, addr: u32, size: u32, acc: Access, privilege: u8) -> Result<Region, Trap> {
        let (mis, fault, tagf) = match acc {
            Access::Fetch => (CAUSE_FETCH_MISALIGNED, CAUSE_FETCH_ACCESS, CAUSE_TAG_FETCH),
            Access::Load => (CAUSE_LOAD_MISALIGNED, CAUSE_LOAD_ACCESS, CAUSE_TAG_LOAD),
            Access::Store => (CAUSE_STORE_MISALIGNED, CAUSE_STORE_ACCESS, CAUSE_TAG_STORE),
        };
        let trap = |cause| Trap { cause, tval: addr };
        if addr & (size - 1) != 0 {
            return Err(trap(mis));
        }
        let region = self.region(addr).ok_or(trap(fault))?;
        let legal = match (region, acc) {
            (Region::Rom, Access::Store) => false,
            (Region::Mmio, Access::Fetch) => false,
            (Region::Mmio, _) => size == 4,
            _ => true,
        };
        if !legal || !self.pmp_allows(addr, acc, privilege) {
            return Err(trap(fault));
        }
        let tag = match region {
            Region::Rom => TAG_KERNEL,
            Region::Mmio => self.devtag[((addr >> 8) & 7) as usize],
            Region::Ram => self.tags[((addr - RAM_BASE) / 4) as usize],
        };
        if !self.tag_allows(tag, acc, privilege) {
            return Err(trap(tagf));
        }
        Ok(region)
    }

    /// Privilege that data accesses are checked against (mstatus.MPRV).
    fn data_privilege(&self) -> u8 {
        if self.privilege == PRIV_M && self.mstatus & MPRV != 0 {
            ((self.mstatus & MPP) >> 11) as u8
        } else {
            self.privilege
        }
    }

    fn load(&mut self, io: &mut dyn Io, addr: u32, size: u32) -> Result<u32, Trap> {
        let region = self.check(addr, size, Access::Load, self.data_privilege())?;
        let word = match region {
            Region::Rom => self.rom[(addr / 4) as usize],
            Region::Ram => self.ram[((addr - RAM_BASE) / 4) as usize],
            Region::Mmio => match addr {
                SYSCTL_DEVTAG => self.devtag_word(),
                SYSCTL_DEVLOCK => self.devlock as u32,
                _ => io.mmio_read(addr),
            },
        };
        let shifted = word >> ((addr & 3) * 8);
        Ok(match size {
            1 => shifted & 0xFF,
            2 => shifted & 0xFFFF,
            _ => shifted,
        })
    }

    fn devtag_word(&self) -> u32 {
        (0..8).fold(0, |w, s| w | (self.devtag[s] as u32) << (4 * s))
    }

    fn store(&mut self, io: &mut dyn Io, addr: u32, size: u32, value: u32, r: &mut Retire) -> Result<(), Trap> {
        let privilege = self.data_privilege();
        let region = self.check(addr, size, Access::Store, privilege)?;
        match region {
            Region::Rom => unreachable!("check rejects stores to ROM"),
            Region::Ram => {
                let i = ((addr - RAM_BASE) / 4) as usize;
                let sh = (addr & 3) * 8;
                let mask = match size {
                    1 => 0xFFu32 << sh,
                    2 => 0xFFFFu32 << sh,
                    _ => 0xFFFF_FFFF,
                };
                self.ram[i] = (self.ram[i] & !mask) | ((value << sh) & mask);
                // Rule T8: only a machine-mode store with RETAG set changes a tag.
                if self.cfg.tags && privilege == PRIV_M && self.mtag & 0x100 != 0 {
                    self.tags[i] = ((self.mtag >> 4) & 0xF) as u8;
                }
                r.ram_write = Some((addr & !3, self.ram[i], self.tags[i]));
            }
            Region::Mmio => {
                match addr {
                    SYSCTL_DEVTAG => {
                        if !self.devlock {
                            // Slot 0 (SYSCTL itself) always belongs to the kernel.
                            for s in 1..8 {
                                self.devtag[s] = ((value >> (4 * s)) & 0xF) as u8;
                            }
                        }
                    }
                    SYSCTL_DEVLOCK => self.devlock |= value & 1 != 0,
                    _ => io.mmio_write(addr, value),
                }
                r.mmio_write = Some((addr, value));
            }
        }
        Ok(())
    }

    fn csr_read(&mut self, io: &mut dyn Io, csr: u32) -> Option<u32> {
        Some(match csr {
            0x300 => self.mstatus_read(),
            0x301 => 0x4010_1100, // RV32, I, M, U
            0x304 => self.mie,
            0x305 => self.mtvec,
            0x310 => 0, // mstatush
            0x340 => self.mscratch,
            0x341 => self.mepc,
            0x342 => self.mcause,
            0x343 => self.mtval,
            0x344 => io.mip() & 0x880,
            0x3A0 if self.cfg.pmp => u32::from_le_bytes(self.pmpcfg),
            0x3B0..=0x3B3 if self.cfg.pmp => self.pmpaddr[(csr - 0x3B0) as usize],
            0x7C0 if self.cfg.tags => self.mtag,
            0xB00 => io.mcycle() as u32,
            0xB80 => (io.mcycle() >> 32) as u32,
            0xB02 => self.minstret as u32,
            0xB82 => (self.minstret >> 32) as u32,
            0xF11..=0xF15 => 0,
            _ => return None,
        })
    }

    fn csr_write(&mut self, csr: u32, v: u32) {
        match csr {
            0x300 => {
                // MPP is WARL: only M (11) and U (00) are legal.
                let mpp = if v & MPP == MPP { MPP } else { 0 };
                self.mstatus = (v & (MIE | MPIE | MPRV)) | mpp;
            }
            0x304 => self.mie = v & 0x880,
            0x305 => self.mtvec = v & !3,
            0x340 => self.mscratch = v,
            0x341 => self.mepc = v & !3,
            0x342 => self.mcause = v & 0x8000_001F,
            0x343 => self.mtval = v,
            0x3A0 => {
                for i in 0..4 {
                    if self.pmpcfg[i] & 0x80 != 0 {
                        continue; // locked
                    }
                    let mut b = ((v >> (8 * i)) & 0x9F) as u8;
                    if b & 3 == 2 {
                        b &= !2; // W without R is reserved; legalise to no access
                    }
                    self.pmpcfg[i] = b;
                }
            }
            0x3B0..=0x3B3 => {
                let i = (csr - 0x3B0) as usize;
                let locked = self.pmpcfg[i] & 0x80 != 0;
                // A locked TOR entry also locks the address below it.
                let next_tor = i < 3 && self.pmpcfg[i + 1] & 0x80 != 0 && (self.pmpcfg[i + 1] >> 3) & 3 == 1;
                if !locked && !next_tor {
                    self.pmpaddr[i] = v & 0x3FFF_FFFF;
                }
            }
            0x7C0 => self.mtag = v & 0x1FF,
            // misa, mstatush, the counters and the ID registers ignore writes.
            _ => {}
        }
    }

    fn enter_trap(&mut self, cause: u32, tval: u32, epc: u32) {
        self.mepc = epc;
        self.mcause = cause;
        self.mtval = tval;
        let mie = self.mstatus & MIE;
        self.mstatus &= !(MIE | MPIE | MPP);
        if mie != 0 {
            self.mstatus |= MPIE;
        }
        self.mstatus |= (self.privilege as u32) << 11;
        self.privilege = PRIV_M;
        self.pc = self.mtvec;
    }

    /// The interrupt that would be taken now, if any.
    pub fn pending_interrupt(&self, mip: u32) -> Option<u32> {
        let enabled = self.privilege == PRIV_U || self.mstatus & MIE != 0;
        let pending = mip & self.mie;
        if !enabled || pending == 0 {
            None
        } else if pending & (1 << IRQ_EXTERNAL) != 0 {
            Some(IRQ_EXTERNAL)
        } else {
            Some(IRQ_TIMER)
        }
    }

    /// Take interrupt `irq` before the next instruction.
    pub fn take_interrupt(&mut self, irq: u32) -> Retire {
        let pc = self.pc;
        let privilege = self.privilege;
        self.enter_trap(INTERRUPT | irq, 0, pc);
        Retire {
            pc,
            insn: 0,
            privilege,
            trap: Some(Trap { cause: INTERRUPT | irq, tval: 0 }),
            rd: None,
            ram_write: None,
            mmio_write: None,
            next_pc: self.pc,
        }
    }

    /// One step: take a pending interrupt, or execute one instruction.
    pub fn step(&mut self, io: &mut dyn Io) -> Retire {
        let mip = io.mip();
        match self.pending_interrupt(mip) {
            Some(irq) => self.take_interrupt(irq),
            None => self.exec(io),
        }
    }

    /// Execute one instruction without looking at interrupts.
    pub fn exec(&mut self, io: &mut dyn Io) -> Retire {
        let pc = self.pc;
        let mut r = Retire {
            pc,
            insn: 0,
            privilege: self.privilege,
            trap: None,
            rd: None,
            ram_write: None,
            mmio_write: None,
            next_pc: pc.wrapping_add(4),
        };
        match self.exec_inner(io, &mut r) {
            Ok(()) => {
                if let Some((rd, v)) = r.rd {
                    self.x[rd as usize] = v;
                }
                self.pc = r.next_pc;
                self.minstret += 1;
            }
            Err(t) => {
                r.rd = None;
                r.trap = Some(t);
                self.enter_trap(t.cause, t.tval, pc);
                r.next_pc = self.pc;
            }
        }
        r
    }

    fn exec_inner(&mut self, io: &mut dyn Io, r: &mut Retire) -> Result<(), Trap> {
        let pc = r.pc;
        // Fetch.
        let region = self.check(pc, 4, Access::Fetch, self.privilege)?;
        let insn = match region {
            Region::Rom => self.rom[(pc / 4) as usize],
            Region::Ram => self.ram[((pc - RAM_BASE) / 4) as usize],
            Region::Mmio => unreachable!("check rejects fetches from devices"),
        };
        r.insn = insn;

        let illegal = Trap { cause: CAUSE_ILLEGAL, tval: insn };
        let opcode = insn & 0x7F;
        let rd = ((insn >> 7) & 31) as u8;
        let funct3 = (insn >> 12) & 7;
        let rs1 = ((insn >> 15) & 31) as usize;
        let rs2 = ((insn >> 20) & 31) as usize;
        let funct7 = insn >> 25;
        let a = self.x[rs1];
        let b = self.x[rs2];
        let imm_i = (insn as i32 >> 20) as u32;
        let imm_s = ((insn as i32 >> 25) << 5) as u32 | ((insn >> 7) & 31);
        let imm_b = ((insn as i32 >> 31) << 12) as u32
            | ((insn >> 7) & 1) << 11
            | ((insn >> 25) & 0x3F) << 5
            | ((insn >> 8) & 0xF) << 1;
        let imm_u = insn & 0xFFFF_F000;
        let imm_j = ((insn as i32 >> 31) << 20) as u32
            | ((insn >> 12) & 0xFF) << 12
            | ((insn >> 20) & 1) << 11
            | ((insn >> 21) & 0x3FF) << 1;
        let write = |r: &mut Retire, v: u32| {
            if rd != 0 {
                r.rd = Some((rd, v));
            }
        };
        let jump = |r: &mut Retire, target: u32| -> Result<(), Trap> {
            if target & 3 != 0 {
                return Err(Trap { cause: CAUSE_FETCH_MISALIGNED, tval: target });
            }
            r.next_pc = target;
            Ok(())
        };

        match opcode {
            0x37 => write(r, imm_u),
            0x17 => write(r, pc.wrapping_add(imm_u)),
            0x6F => {
                jump(r, pc.wrapping_add(imm_j))?;
                write(r, pc.wrapping_add(4));
            }
            0x67 => {
                if funct3 != 0 {
                    return Err(illegal);
                }
                jump(r, a.wrapping_add(imm_i) & !1)?;
                write(r, pc.wrapping_add(4));
            }
            0x63 => {
                let taken = match funct3 {
                    0 => a == b,
                    1 => a != b,
                    4 => (a as i32) < (b as i32),
                    5 => (a as i32) >= (b as i32),
                    6 => a < b,
                    7 => a >= b,
                    _ => return Err(illegal),
                };
                if taken {
                    jump(r, pc.wrapping_add(imm_b))?;
                }
            }
            0x03 => {
                let addr = a.wrapping_add(imm_i);
                let v = match funct3 {
                    0 => self.load(io, addr, 1)? as u8 as i8 as i32 as u32,
                    1 => self.load(io, addr, 2)? as u16 as i16 as i32 as u32,
                    2 => self.load(io, addr, 4)?,
                    4 => self.load(io, addr, 1)?,
                    5 => self.load(io, addr, 2)?,
                    _ => return Err(illegal),
                };
                write(r, v);
            }
            0x23 => {
                let addr = a.wrapping_add(imm_s);
                let size = match funct3 {
                    0 => 1,
                    1 => 2,
                    2 => 4,
                    _ => return Err(illegal),
                };
                self.store(io, addr, size, b, r)?;
            }
            0x13 => {
                let sh = imm_i & 31;
                let v = match funct3 {
                    0 => a.wrapping_add(imm_i),
                    1 if funct7 == 0 => a << sh,
                    2 => ((a as i32) < (imm_i as i32)) as u32,
                    3 => (a < imm_i) as u32,
                    4 => a ^ imm_i,
                    5 if funct7 == 0 => a >> sh,
                    5 if funct7 == 0x20 => ((a as i32) >> sh) as u32,
                    6 => a | imm_i,
                    7 => a & imm_i,
                    _ => return Err(illegal),
                };
                write(r, v);
            }
            0x33 => {
                let sh = b & 31;
                let v = match (funct7, funct3) {
                    (0x00, 0) => a.wrapping_add(b),
                    (0x20, 0) => a.wrapping_sub(b),
                    (0x00, 1) => a << sh,
                    (0x00, 2) => ((a as i32) < (b as i32)) as u32,
                    (0x00, 3) => (a < b) as u32,
                    (0x00, 4) => a ^ b,
                    (0x00, 5) => a >> sh,
                    (0x20, 5) => ((a as i32) >> sh) as u32,
                    (0x00, 6) => a | b,
                    (0x00, 7) => a & b,
                    // M extension, unprivileged specification chapter 7.
                    (0x01, 0) => a.wrapping_mul(b),
                    (0x01, 1) => ((a as i32 as i64 * b as i32 as i64) >> 32) as u32,
                    (0x01, 2) => ((a as i32 as i64 * b as u64 as i64) >> 32) as u32,
                    (0x01, 3) => ((a as u64 * b as u64) >> 32) as u32,
                    (0x01, 4) => {
                        if b == 0 {
                            u32::MAX
                        } else if a == 0x8000_0000 && b == u32::MAX {
                            a
                        } else {
                            ((a as i32) / (b as i32)) as u32
                        }
                    }
                    (0x01, 5) => {
                        if b == 0 {
                            u32::MAX
                        } else {
                            a / b
                        }
                    }
                    (0x01, 6) => {
                        if b == 0 {
                            a
                        } else if a == 0x8000_0000 && b == u32::MAX {
                            0
                        } else {
                            ((a as i32) % (b as i32)) as u32
                        }
                    }
                    (0x01, 7) => {
                        if b == 0 {
                            a
                        } else {
                            a % b
                        }
                    }
                    _ => return Err(illegal),
                };
                write(r, v);
            }
            0x0F => {
                // FENCE and FENCE.I: nothing to do in a model without a pipeline.
                if funct3 > 1 {
                    return Err(illegal);
                }
            }
            0x73 => match funct3 {
                0 => match insn {
                    0x0000_0073 => {
                        let cause = if self.privilege == PRIV_M { CAUSE_ECALL_M } else { CAUSE_ECALL_U };
                        return Err(Trap { cause, tval: 0 });
                    }
                    0x0010_0073 => return Err(Trap { cause: CAUSE_BREAKPOINT, tval: 0 }),
                    0x3020_0073 => {
                        if self.privilege != PRIV_M {
                            return Err(illegal);
                        }
                        let mpp = ((self.mstatus & MPP) >> 11) as u8;
                        let mpie = self.mstatus & MPIE != 0;
                        self.mstatus &= !(MIE | MPP);
                        if mpie {
                            self.mstatus |= MIE;
                        }
                        self.mstatus |= MPIE;
                        if mpp != PRIV_M {
                            self.mstatus &= !MPRV;
                        }
                        self.privilege = mpp;
                        r.next_pc = self.mepc;
                    }
                    0x1050_0073 => {
                        // WFI: a no-op in machine mode, illegal in user mode (TW is 1).
                        if self.privilege != PRIV_M {
                            return Err(illegal);
                        }
                    }
                    _ => return Err(illegal),
                },
                4 => return Err(illegal),
                _ => {
                    let csr = insn >> 20;
                    let src = if funct3 & 4 != 0 { rs1 as u32 } else { a };
                    let writes = funct3 & 3 == 1 || rs1 != 0;
                    let read_only = csr >> 10 == 3;
                    let need = ((csr >> 8) & 3) as u8;
                    if self.privilege < need || (writes && read_only) {
                        return Err(illegal);
                    }
                    let old = self.csr_read(io, csr).ok_or(illegal)?;
                    if writes {
                        let new = match funct3 & 3 {
                            1 => src,
                            2 => old | src,
                            _ => old & !src,
                        };
                        self.csr_write(csr, new);
                    }
                    write(r, old);
                }
            },
            _ => return Err(illegal),
        }
        Ok(())
    }
}
