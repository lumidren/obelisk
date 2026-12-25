//! Directed tests of the reference model.
//!
//! The expected values here are worked out by hand from the RISC-V
//! specifications and `docs/architecture.md`, not by running anything. The
//! pipeline is later compared against this model on the same programs.

use iss::*;
use rvasm::Program;
use testprogs::{TestProg, HALT_ADDR, RAM, UCODE};

const UDATA: u32 = 0x8000_2000;

#[derive(Default)]
struct TestIo {
    halted: Option<u32>,
    writes: Vec<(u32, u32)>,
    mip: u32,
    steps: u64,
}

impl Io for TestIo {
    fn mmio_read(&mut self, _addr: u32) -> u32 {
        0
    }
    fn mmio_write(&mut self, addr: u32, data: u32) {
        if addr == HALT_ADDR {
            self.halted = Some(data);
        }
        if addr == 0x1000_020C && data == 0 {
            self.mip = 0x80; // mtimecmp = 0: timer interrupt pending
        }
        self.writes.push((addr, data));
    }
    fn mcycle(&mut self) -> u64 {
        self.steps
    }
    fn mip(&mut self) -> u32 {
        self.mip
    }
}

struct Run {
    m: Machine,
    io: TestIo,
    p: Program,
}

impl Run {
    fn x(&self, name: &str) -> u32 {
        self.m.x[rvasm::reg_number(name).unwrap() as usize]
    }
    fn ram(&self, addr: u32) -> u32 {
        self.m.ram[((addr - RAM) / 4) as usize]
    }
    fn tag(&self, addr: u32) -> u8 {
        self.m.tags[((addr - RAM) / 4) as usize]
    }
}

fn run_prog(t: &TestProg) -> Run {
    let p = t.assemble();
    let mut m = Machine::new(Config::default());
    m.load_rom(&p.words);
    let mut io = TestIo::default();
    while io.halted.is_none() {
        io.steps += 1;
        assert!(io.steps < 200_000, "{}: did not halt (pc {:#x})", t.name, m.pc);
        m.step(&mut io);
    }
    Run { m, io, p }
}

fn run(name: &str) -> Run {
    let all = testprogs::all();
    let t = all.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("no program '{name}'"));
    run_prog(t)
}

/// Run a few instructions given as assembly and return the machine.
fn snippet(body: &str) -> Machine {
    let src = format!("{body}\n li t0, 0x10000010\n sw zero, 0(t0)\n");
    let p = rvasm::assemble(&src, 0).unwrap_or_else(|e| panic!("{e}\n{src}"));
    let mut m = Machine::new(Config::default());
    m.load_rom(&p.words);
    let mut io = TestIo::default();
    let mut n = 0;
    while io.halted.is_none() {
        n += 1;
        assert!(n < 1000, "snippet did not halt");
        m.step(&mut io);
    }
    m
}

#[test]
fn every_program_halts_with_its_own_code() {
    for (i, t) in testprogs::all().iter().enumerate() {
        let r = run_prog(t);
        assert_eq!(r.io.halted, Some(i as u32 + 1), "{}", t.name);
        assert_eq!(r.m.x[0], 0, "{}: x0 is always zero", t.name);
    }
}

/// Register-register and register-immediate arithmetic against Rust integers.
#[test]
fn integer_operations_on_corner_values() {
    let corners: [u32; 9] = [0, 1, 2, 31, 32, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFE, 0xFFFF_FFFF];
    type F = fn(u32, u32) -> u32;
    let ops: [(&str, F); 18] = [
        ("add", |a, b| a.wrapping_add(b)),
        ("sub", |a, b| a.wrapping_sub(b)),
        ("sll", |a, b| a << (b & 31)),
        ("slt", |a, b| ((a as i32) < (b as i32)) as u32),
        ("sltu", |a, b| (a < b) as u32),
        ("xor", |a, b| a ^ b),
        ("srl", |a, b| a >> (b & 31)),
        ("sra", |a, b| ((a as i32) >> (b & 31)) as u32),
        ("or", |a, b| a | b),
        ("and", |a, b| a & b),
        ("mul", |a, b| a.wrapping_mul(b)),
        ("mulh", |a, b| ((a as i32 as i64).wrapping_mul(b as i32 as i64) >> 32) as u32),
        ("mulhsu", |a, b| ((a as i32 as i128 * b as i128) >> 32) as u32),
        ("mulhu", |a, b| ((a as u64 * b as u64) >> 32) as u32),
        // Division results for zero divisors and overflow are fixed by the
        // M extension: quotient all ones or the dividend, remainder the
        // dividend or zero.
        ("div", |a, b| {
            if b == 0 {
                u32::MAX
            } else {
                (a as i32).wrapping_div(b as i32) as u32
            }
        }),
        ("divu", |a, b| if b == 0 { u32::MAX } else { a / b }),
        ("rem", |a, b| if b == 0 { a } else { (a as i32).wrapping_rem(b as i32) as u32 }),
        ("remu", |a, b| if b == 0 { a } else { a % b }),
    ];
    for (name, f) in ops {
        for &a in &corners {
            for &b in &corners {
                let m = snippet(&format!("li a1, {a}\n li a2, {b}\n {name} a0, a1, a2"));
                assert_eq!(m.x[10], f(a, b), "{name} {a:#x}, {b:#x}");
            }
        }
    }
    // The two overflow cases, spelled out.
    let m = snippet("li a1, 0x80000000\n li a2, -1\n div a0, a1, a2\n rem a3, a1, a2");
    assert_eq!((m.x[10], m.x[13]), (0x8000_0000, 0));

    let imm_ops: [(&str, F); 6] = [
        ("addi", |a, i| a.wrapping_add(i)),
        ("slti", |a, i| ((a as i32) < (i as i32)) as u32),
        ("sltiu", |a, i| (a < i) as u32),
        ("xori", |a, i| a ^ i),
        ("ori", |a, i| a | i),
        ("andi", |a, i| a & i),
    ];
    for (name, f) in imm_ops {
        for &a in &corners {
            for imm in [-2048i32, -1, 0, 1, 2047] {
                let m = snippet(&format!("li a1, {a}\n {name} a0, a1, {imm}"));
                assert_eq!(m.x[10], f(a, imm as u32), "{name} {a:#x}, {imm}");
            }
        }
    }
    for &a in &corners {
        for sh in [0u32, 1, 15, 31] {
            let m = snippet(&format!("li a1, {a}\n slli a0, a1, {sh}\n srli a2, a1, {sh}\n srai a3, a1, {sh}"));
            assert_eq!(m.x[10], a << sh);
            assert_eq!(m.x[12], a >> sh);
            assert_eq!(m.x[13], ((a as i32) >> sh) as u32);
        }
    }
    let m = snippet("lui a0, 0xABCDE\n here: auipc a1, 0x1\n la a2, here");
    assert_eq!(m.x[10], 0xABCD_E000);
    assert_eq!(m.x[11], m.x[12] + 0x1000);
}

#[test]
fn loads_and_stores() {
    let r = run("loads_stores");
    assert_eq!(r.x("a1"), 0xF1);
    assert_eq!(r.x("a2"), 0xFFFF_FFA5, "lb sign-extends");
    assert_eq!(r.x("a3"), 0x80);
    assert_eq!(r.x("a4"), 0xFFFF_A5F1, "lh sign-extends");
    assert_eq!(r.x("a5"), 0x80C3);
    assert_eq!(r.x("a6"), 0xFFFF_80C3);
    assert_eq!(r.x("a7"), 0x80C3_A5F1);
    assert_eq!(r.x("s0"), 0xBEEF_11F1, "little-endian byte and half stores");
    assert_eq!(r.x("s1"), 0xBEEF_11F1);
    assert_eq!(r.x("s2"), 0xBEEF_1100);
    assert_eq!(r.x("s9"), 0, "no traps");
}

#[test]
fn branches() {
    let r = run("branches");
    assert_eq!(r.x("s0"), 6, "all six taken branches skipped their penalty");
    assert_eq!(r.x("s1"), 1, "all six untaken branches fell through");
    assert_eq!(r.x("s2"), 55);
}

#[test]
fn jumps_and_misaligned_target() {
    let r = run("jumps");
    let (j1, j2, j3) = (r.p.addr("j1"), r.p.addr("j2"), r.p.addr("j3"));
    assert_eq!(r.x("s0"), j1);
    assert_eq!(r.x("s1"), j2 - 4, "jalr links the next instruction");
    assert_eq!(r.x("s7"), 1, "the function ran once");
    assert_eq!(r.x("s2"), j2 + 4);
    assert_eq!(r.x("s3"), 0, "a jump that traps does not link");
    assert_eq!(r.x("s4"), CAUSE_FETCH_MISALIGNED);
    assert_eq!(r.x("s5"), j3 + 2, "mtval is the bad target");
    assert_eq!(r.x("s6"), j3 - 16, "mepc is the jump, not the target");
    assert_eq!(r.x("s9"), 1);
}

#[test]
fn data_access_faults() {
    let r = run("data_faults");
    assert_eq!(r.x("s0"), CAUSE_LOAD_MISALIGNED);
    assert_eq!(r.x("s1"), RAM + 1);
    assert_eq!(r.x("s2"), CAUSE_LOAD_MISALIGNED);
    assert_eq!(r.x("s3"), CAUSE_STORE_MISALIGNED);
    assert_eq!(r.x("s4"), CAUSE_STORE_MISALIGNED);
    assert_eq!(r.x("s5"), CAUSE_LOAD_ACCESS);
    assert_eq!(r.x("s6"), CAUSE_STORE_ACCESS);
    assert_eq!(r.x("s7"), CAUSE_STORE_ACCESS, "ROM is not writable");
    assert_eq!(r.x("s8"), CAUSE_LOAD_ACCESS, "devices take word accesses only");
    assert_eq!(r.x("s9"), 8);
    assert_eq!((r.x("a1"), r.x("a2"), r.x("a3")), (0, 0, 0), "a faulting load writes nothing");
    assert_eq!(r.x("a4"), r.p.words[0x10], "ROM reads as data");
    assert_eq!(r.x("a5"), 0x5555);
    assert_eq!(r.ram(RAM), 0, "a faulting store writes nothing");
    assert_eq!(r.m.rom, {
        let mut rom = vec![0; r.m.cfg.rom_words];
        rom[..r.p.words.len()].copy_from_slice(&r.p.words);
        rom
    });
}

#[test]
fn fetch_fault_reports_the_target() {
    let r = run("fetch_fault");
    assert_eq!(r.x("s10"), CAUSE_FETCH_ACCESS);
    assert_eq!(r.x("s11"), 0x4000_0000, "mepc is the address that could not be fetched");
    assert_eq!(r.x("t6"), 0x4000_0000);
    assert_eq!(r.x("s9"), 1);
}

#[test]
fn illegal_instructions() {
    let r = run("illegal");
    assert_eq!(r.x("s0"), CAUSE_ILLEGAL);
    assert_eq!(r.x("s1"), 0xFFFF_FFFF, "mtval is the instruction");
    assert_eq!(r.x("s2"), 0);
    assert_eq!(r.x("s3"), CAUSE_ILLEGAL, "write to a read-only CSR");
    assert_eq!(r.x("s4"), CAUSE_ILLEGAL, "unknown CSR");
    assert_eq!(r.x("s5"), CAUSE_ILLEGAL);
    assert_eq!(r.x("s6"), 6);
    assert_eq!(r.x("s7"), 6, "reading a read-only CSR, wfi and fence are legal in machine mode");
}

#[test]
fn csr_fields_are_legalised() {
    let r = run("csr_warl");
    assert_eq!(r.x("a1"), 0xFFFF_FFFF);
    assert_eq!(r.x("a2"), 0xFFFF_FFFC);
    assert_eq!(r.x("a3"), 0x880);
    assert_eq!(r.x("a4"), 0x8000_001F);
    assert_eq!(r.x("a5"), 0x1FF);
    assert_eq!(r.x("a6"), 0x4010_1100, "misa: RV32 with I, M and U");
    assert_eq!(r.x("a7"), 0x3FFF_FFFF);
    assert_eq!(r.x("s0"), 0, "W without R is not kept");
    assert_eq!(r.x("s1"), 0x0020_0000, "MPP = 01 reads back as 00; TW is always 1");
    assert_eq!(r.x("s2"), 0x0022_1888, "MIE, MPIE, MPP, MPRV, TW");
    assert_eq!(r.x("s3"), 0x0020_0000);
    assert_eq!(r.x("s4"), 0x0020_0008);
    assert_eq!(r.x("s5"), 0x0020_0000);
    assert_eq!(r.x("s6"), 0xFFFF_FFFF);
    assert_eq!(r.x("s7"), 0x1234_5678);
    assert_eq!(r.x("s8"), 0x1234_5678);
    assert_eq!(r.x("s9"), 0);
}

#[test]
fn ecall_and_trap_entry_state() {
    let r = run("ecall_m");
    assert_eq!(r.x("s0"), CAUSE_ECALL_M);
    assert_eq!(r.x("s3"), 0x0020_1880, "in the handler: MIE off, MPIE on, MPP = machine");
    assert_eq!(r.x("s4"), CAUSE_BREAKPOINT);
    assert_eq!(r.m.privilege, PRIV_M);
}

#[test]
fn user_mode_is_confined() {
    let r = run("user_basic");
    assert_eq!(r.x("s0"), 1);
    assert_eq!(r.x("s1"), CAUSE_ECALL_U);
    assert_eq!(r.x("s2"), 0, "the CSR read did not happen");
    assert_eq!(r.x("s3"), CAUSE_ILLEGAL);
    assert_eq!(r.x("s4"), CAUSE_ILLEGAL, "mret in user mode");
    assert_eq!(r.x("s5"), CAUSE_ILLEGAL, "wfi in user mode");
    assert_eq!(r.x("s6"), CAUSE_TAG_STORE, "the kernel's device");
    assert_eq!(r.x("s8"), CAUSE_TAG_LOAD, "ROM belongs to the kernel");
    assert_eq!(r.x("s7"), 0);
    assert_eq!(r.x("s9"), 7);
    assert_eq!(r.io.writes, vec![(HALT_ADDR, 9)], "the only device write is the halt from the handler");
    assert_eq!(r.tag(UCODE), 1);
}

#[test]
fn pmp_bounds_user_mode() {
    let r = run("pmp_user");
    assert_eq!(r.x("s0"), 0x77);
    assert_eq!(r.x("s1"), CAUSE_STORE_ACCESS, "no entry matches");
    assert_eq!(r.x("s3"), CAUSE_LOAD_ACCESS);
    assert_eq!(r.x("s2"), 0);
    assert_eq!(r.x("s4"), 0);
    assert_eq!(r.x("s5"), 2, "the TOR region is readable");
    assert_eq!(r.x("s6"), CAUSE_STORE_ACCESS, "and not writable");
    assert_eq!(r.x("s8"), CAUSE_LOAD_ACCESS, "the top of a TOR region is exclusive");
    assert_eq!(r.x("a1"), CAUSE_STORE_ACCESS, "code is not writable");
    assert_eq!(r.x("a2"), UDATA, "mepc of a fetch fault is the target");
    assert_eq!(r.x("a3"), CAUSE_FETCH_ACCESS, "data is not executable");
    assert_eq!(r.x("s9"), 7);
    assert_eq!(r.ram(UDATA), 0x77);
    assert_eq!(r.ram(UDATA + 4), 0);
    assert_eq!(r.ram(UDATA + 16), 0);
}

#[test]
fn locked_pmp_binds_machine_mode() {
    let r = run("pmp_locked");
    assert_eq!(r.x("s0"), 0x55);
    assert_eq!(r.x("s1"), CAUSE_STORE_ACCESS);
    assert_eq!(r.x("s2"), 0x55);
    assert_eq!(r.x("s3"), 0x91, "a locked entry cannot be reconfigured");
    assert_eq!(r.x("s4"), 0x2000_0000, "or moved");
    assert_eq!(r.x("s5"), 0x55);
    assert_eq!(r.x("s6"), 0x8991);
    assert_eq!(r.x("s9"), 1);
}

#[test]
fn tags_stop_user_mode_at_foreign_words() {
    let r = run("tags_user");
    assert_eq!(r.x("s0"), 0x1111);
    assert_eq!(r.x("s1"), 0xAA, "rule T7: the destination register is untouched");
    assert_eq!(r.x("s2"), CAUSE_TAG_LOAD);
    assert_eq!(r.x("s3"), UDATA + 64);
    assert_eq!(r.x("s4"), CAUSE_TAG_STORE);
    assert_eq!(r.x("s5"), CAUSE_TAG_STORE, "rule T10: a byte store is checked against its word");
    assert_eq!(r.x("s6"), 0x5555, "rule T4: shared words are readable");
    assert_eq!(r.x("s7"), CAUSE_TAG_STORE, "rule T5: and never writable");
    assert_eq!(r.x("s8"), CAUSE_TAG_FETCH);
    assert_eq!(r.x("a1"), UDATA + 68);
    assert_eq!(r.x("s9"), 6);
    assert_eq!(r.ram(UDATA + 64), 0x2222, "rule T7: memory is untouched");
    assert_eq!(r.ram(UDATA + 72), 0x5555);
    assert_eq!((r.tag(UDATA), r.tag(UDATA + 64), r.tag(UDATA + 72)), (1, 2, 15), "rule T9: no tag changed");
}

#[test]
fn only_machine_mode_with_retag_changes_tags() {
    let r = run("tags_machine");
    assert_eq!((r.ram(RAM), r.tag(RAM)), (0x100, 0));
    assert_eq!((r.ram(RAM + 4), r.tag(RAM + 4)), (0, 3), "a store without RETAG keeps the tag");
    assert_eq!((r.ram(RAM + 8), r.tag(RAM + 8)), (0, 3), "a byte store retags the word");
    assert_eq!((r.ram(RAM + 12), r.tag(RAM + 12)), (0x100, 0), "STAG alone does nothing");
    assert_eq!(r.x("s9"), 0);
}

#[test]
fn mprv_makes_the_kernel_obey_the_task_rules() {
    let r = run("mprv");
    assert_eq!(r.x("s0"), 0x1111);
    assert_eq!(r.x("s1"), 0xAA);
    assert_eq!(r.x("s2"), CAUSE_TAG_LOAD);
    assert_eq!(r.x("s3"), CAUSE_TAG_STORE);
    assert_eq!(r.x("s4"), 0x0022_0080, "MPRV survives a trap and return to machine mode");
    assert_eq!(r.x("s5"), 0x2222);
    assert_eq!(r.x("s6"), 0x7FF);
    assert_eq!((r.tag(RAM), r.tag(RAM + 4)), (2, 1));
    assert_eq!(r.x("s9"), 2);
}

#[test]
fn kernel_and_shared_tags_are_never_owned() {
    let r = run("tags_reserved");
    assert_eq!(r.x("s0"), 0xAA, "rule T6a: owner 0 reads no kernel word");
    assert_eq!(r.x("s1"), CAUSE_TAG_LOAD);
    assert_eq!(r.x("s2"), CAUSE_TAG_STORE);
    assert_eq!(r.x("s3"), 0x5555);
    assert_eq!(r.x("s4"), CAUSE_TAG_STORE, "rule T6a: owner 15 writes no shared word");
    assert_eq!(r.x("s5"), 0x5555);
    assert_eq!(r.x("s9"), 3);
    assert_eq!((r.ram(RAM), r.ram(RAM + 4)), (0x5555, 0x4444));
}

#[test]
fn devices_follow_the_tag_rule() {
    let r = run("devtag");
    assert_eq!(r.x("s0"), 0x1000_0000, "slot 0 cannot be given away");
    assert_eq!(r.x("s1"), 0, "the owner writes its device freely");
    assert_eq!(r.x("s2"), CAUSE_TAG_STORE);
    assert_eq!(r.x("s4"), CAUSE_TAG_LOAD);
    assert_eq!(r.x("s3"), 0);
    assert_eq!(r.x("s5"), CAUSE_TAG_STORE);
    assert_eq!(r.x("s6"), CAUSE_STORE_ACCESS, "the access fault comes before the tag fault");
    assert_eq!(r.io.writes, vec![(0x1000_0700, 0x5A), (HALT_ADDR, 15)], "no forbidden write reached a device");
    assert_eq!(r.m.devtag, [0, 0, 0, 0, 0, 0, 0, 1]);

    let r = run("devlock");
    assert_eq!(r.x("s0"), 0x2000_0000);
    assert_eq!((r.x("s1"), r.x("s2")), (1, 1), "the lock is sticky");
}

#[test]
fn interrupts() {
    let r = run("irq_timer");
    assert_eq!(r.x("s0"), 40);
    assert_eq!(r.x("s1"), 0, "not taken while MIE is off in machine mode");
    assert_eq!(r.x("s2"), 1);
    assert_eq!(r.x("s3"), INTERRUPT | IRQ_TIMER);
    assert_eq!(r.x("s4"), 0x0020_0088, "mret restored MIE");
    let r = run("irq_user");
    assert_eq!(r.x("s0"), 30);
    assert_eq!(r.x("s1"), 1, "user mode takes an enabled interrupt whatever MIE says");
    assert_eq!(r.x("s2"), INTERRUPT | IRQ_TIMER);
    assert_eq!(r.x("s9"), 2);
}

#[test]
fn forwarding_shaped_sequences() {
    let r = run("x0_and_forwarding");
    assert_eq!((r.x("t1"), r.x("t2"), r.x("t3"), r.x("t4")), (2, 4, 6, 7));
    assert_eq!((r.x("s1"), r.x("s2"), r.x("s4"), r.x("s5")), (7, 8, 7, 14));
    assert_eq!((r.x("s6"), r.x("s7"), r.x("s8")), (196, 28, 4));
}

#[test]
fn protections_can_be_compiled_out() {
    // The baseline build: tags off. The same program that faulted now reads
    // and overwrites another task's word.
    let all = testprogs::all();
    let t = all.iter().find(|t| t.name == "tags_user").unwrap();
    let p = t.assemble();
    let mut m = Machine::new(Config { tags: false, ..Config::default() });
    m.load_rom(&p.words);
    let mut io = TestIo::default();
    let mut n = 0;
    // Without tags `csrw mtag` is an illegal instruction; the handler skips it.
    while io.halted.is_none() && n < 100_000 {
        m.step(&mut io);
        n += 1;
    }
    assert_eq!(io.halted, Some(12));
    assert_eq!(m.x[9], 0x2222, "s1: the foreign word was read");
    assert_eq!(m.ram[((UDATA + 64 - RAM) / 4) as usize] & 0xFF, 0x11, "and overwritten");
}
