//! Directed test programs for the processor.
//!
//! Each program is assembly that starts at the reset address, exercises one
//! area, and ends by writing a code to the HALT register of SYSCTL. The
//! reference-model tests run them and assert on the final machine state, with
//! expectations taken from the specification. The lockstep tests run the same
//! programs on the pipeline and compare every retired instruction.
//!
//! Conventions shared by all programs:
//!
//! * `s9` counts traps, `s10` holds the last `mcause`, `s11` the last `mepc`,
//!   `t6` the last `mtval`.
//! * The standard trap handler skips the faulting instruction and returns.
//!   After a fetch fault it returns to `ra` instead. An interrupt masks all
//!   interrupts and resumes. An `ecall` from user mode with `a7 == 93` halts
//!   with the code in `a0`.

pub mod random;

use rvasm::Program;

pub const HALT_ADDR: u32 = 0x1000_0010;
pub const RAM: u32 = 0x8000_0000;
/// Where user-mode code is copied to.
pub const UCODE: u32 = 0x8000_1000;

const PRELUDE: &str = "
    .equ HALT,   0x10000010
    .equ DEVTAG, 0x10000008
    .equ DEVLOCK,0x1000000C
    .equ OUTDATA,0x10000700
    .equ RAM,    0x80000000
    .equ UCODE,  0x80001000
    .equ UDATA,  0x80002000
    .equ MTIMECMP, 0x10000208
    la   t0, trap
    csrw mtvec, t0
    li   s9, 0
    j    main

halt:                       # halt with code a0
    li   t0, HALT
    sw   a0, 0(t0)
hang:
    j    hang

trap:                       # record, skip the faulting instruction, return
    csrr s10, mcause
    csrr s11, mepc
    csrr t6, mtval
    addi s9, s9, 1
    li   t5, 8              # ecall from user mode with a7 == 93: halt
    bne  s10, t5, trap_skip
    li   t5, 93
    beq  a7, t5, halt
trap_skip:
    blt  s10, zero, trap_irq
    li   t5, 1              # a fetch fault has no instruction to skip:
    beq  s10, t5, trap_fetch
    li   t5, 24             # return to the caller of the bad jump instead
    beq  s10, t5, trap_fetch
    addi t5, s11, 4
    csrw mepc, t5
    mret
trap_fetch:
    csrw mepc, ra
    mret
trap_irq:                   # interrupt: mask everything and resume
    csrw mie, zero
    mret
";

/// Copies the code between `ucode` and `ucode_end` to UCODE with tag 1,
/// tags a data page with tag 1, opens PMP for everything and drops to user
/// mode at UCODE. User code must be position independent.
const ENTER_USER: &str = "
enter_user:
    li   t0, 0x110          # RETAG, STAG = 1
    csrw mtag, t0
    la   t1, ucode
    la   t2, ucode_end
    li   t3, UCODE
copy_u:
    lw   t4, 0(t1)
    sw   t4, 0(t3)
    addi t1, t1, 4
    addi t3, t3, 4
    bne  t1, t2, copy_u
    li   t3, UDATA          # sixteen data words owned by task 1
    addi t2, t3, 64
tag_u:
    sw   zero, 0(t3)
    addi t3, t3, 4
    bne  t3, t2, tag_u
    li   t0, 0x001          # owner 1, RETAG off
    csrw mtag, t0
    fence.i
    li   t0, UCODE
    csrw mepc, t0
    ret
";

const OPEN_PMP: &str = "
    li   t0, 0x1FFFFFFF     # entry 0: NAPOT over everything, RWX
    csrw pmpaddr0, t0
    li   t0, 0x1F
    csrw pmpcfg0, t0
";

pub struct TestProg {
    pub name: &'static str,
    pub source: String,
}

impl TestProg {
    pub fn assemble(&self) -> Program {
        rvasm::assemble(&self.source, 0).unwrap_or_else(|e| panic!("{}: {e}", self.name))
    }
}

fn prog(name: &'static str, body: &str) -> TestProg {
    TestProg { name, source: format!("{PRELUDE}\n{body}") }
}

fn user_prog(name: &'static str, main: &str, ucode: &str) -> TestProg {
    TestProg {
        name,
        source: format!("{PRELUDE}\n{ENTER_USER}\nmain:\n{main}\n    call enter_user\n    mret\nucode:\n{ucode}\nucode_end:\n    nop\n"),
    }
}

pub fn all() -> Vec<TestProg> {
    vec![
        prog(
            "loads_stores",
            "
main:
    li   t0, RAM
    li   t1, 0x80C3A5F1
    sw   t1, 0(t0)
    lb   a0, 0(t0)          # 0xF1 -> sign extended
    lbu  a1, 0(t0)
    lb   a2, 1(t0)          # 0xA5
    lbu  a3, 3(t0)          # 0x80
    lh   a4, 0(t0)          # 0xA5F1
    lhu  a5, 2(t0)          # 0x80C3
    lh   a6, 2(t0)
    lw   a7, 0(t0)
    li   t2, 0x11
    sb   t2, 1(t0)          # word becomes 0x80C311F1
    li   t2, 0xBEEF
    sh   t2, 2(t0)          # word becomes 0xBEEF11F1
    lw   s0, 0(t0)
    sw   s0, 4(t0)          # store then immediately load the same word
    lw   s1, 4(t0)
    sb   zero, 4(t0)
    lw   s2, 4(t0)          # back-to-back byte store and word load
    li   a0, 1
    j    halt
",
        ),
        prog(
            "branches",
            "
main:
    li   a1, -5
    li   a2, 7
    li   s0, 0
    beq  a1, a1, b1
    addi s0, s0, 100
b1: addi s0, s0, 1
    bne  a1, a2, b2
    addi s0, s0, 100
b2: addi s0, s0, 1
    blt  a1, a2, b3         # signed: -5 < 7
    addi s0, s0, 100
b3: addi s0, s0, 1
    bltu a2, a1, b4         # unsigned: 7 < 0xFFFFFFFB
    addi s0, s0, 100
b4: addi s0, s0, 1
    bge  a2, a1, b5
    addi s0, s0, 100
b5: addi s0, s0, 1
    bgeu a1, a2, b6
    addi s0, s0, 100
b6: addi s0, s0, 1
    li   s1, 0              # not-taken forms fall through
    beq  a1, a2, bad
    bne  a1, a1, bad
    blt  a2, a1, bad
    bltu a1, a2, bad
    bge  a1, a2, bad
    bgeu a2, a1, bad
    addi s1, s1, 1
    li   t0, 10             # a counted loop
    li   s2, 0
loop:
    add  s2, s2, t0
    addi t0, t0, -1
    bnez t0, loop
    li   a0, 2
    j    halt
bad:
    li   a0, 0xBAD
    j    halt
",
        ),
        prog(
            "jumps",
            "
main:
    jal  s0, j1             # s0 = address after the jal
j1: la   t0, j2
    addi t0, t0, 1          # jalr clears bit 0
    jalr s1, t0, 0
    nop
j2: call fn
    mv   s2, ra
    la   t0, j3
    addi t0, t0, 2          # bit 1 set: instruction address misaligned
    jalr s3, t0, 0          # traps; s3 must stay zero
    mv   s4, s10            # cause
    mv   s5, t6             # mtval = the bad target
    mv   s6, s11            # mepc = the jalr itself
j3: li   a0, 3
    j    halt
fn: addi s7, s7, 1
    ret
",
        ),
        prog(
            "data_faults",
            "
main:
    li   t0, RAM
    li   a0, 0x1234
    lw   a0, 1(t0)          # load misaligned: cause 4, a0 unchanged
    mv   s0, s10
    mv   s1, t6
    lh   a1, 3(t0)          # cause 4
    mv   s2, s10
    sw   a0, 2(t0)          # store misaligned: cause 6
    mv   s3, s10
    sh   a0, 1(t0)          # cause 6
    mv   s4, s10
    li   t1, 0x40000000
    lw   a2, 0(t1)          # unmapped: cause 5
    mv   s5, s10
    sw   a0, 0(t1)          # unmapped: cause 7
    mv   s6, s10
    sw   a0, 0x40(zero)     # store to ROM: cause 7
    mv   s7, s10
    li   t1, 0x10000400
    lb   a3, 0(t1)          # byte access to a device: cause 5
    mv   s8, s10
    lw   a4, 0x40(zero)     # loading from ROM is fine
    li   a5, 0x5555
    li   a0, 4
    j    halt
",
        ),
        prog(
            "fetch_fault",
            "
main:
    la   t0, after
    csrw mscratch, t0
    la   t0, special        # this test needs its own handler
    csrw mtvec, t0
    li   t1, 0x40000000
    jr   t1                 # the fetch at the target faults: cause 1
after:
    li   a0, 5
    j    halt
special:
    csrr s10, mcause
    csrr s11, mepc          # the unmapped address
    csrr t6, mtval
    addi s9, s9, 1
    csrr t5, mscratch
    csrw mepc, t5
    mret
",
        ),
        prog(
            "illegal",
            "
main:
    .word 0xFFFFFFFF        # illegal: cause 2, mtval = the word
    mv   s0, s10
    mv   s1, t6
    .word 0x00000000
    mv   s2, t6
    csrw mvendorid, t0      # write to a read-only CSR
    mv   s3, s10
    csrr t0, 0x7FF          # a CSR that does not exist
    mv   s4, s10
    .word 0x0000400B        # an opcode that is not implemented
    mv   s5, s10
    .word 0x02005033        # funct7 = 1 is MUL-space: this one is DIVU, legal
    .word 0x40001033        # SLL with funct7 = 0x20: illegal
    mv   s6, s9             # trap count so far
    csrrs t1, mvendorid, zero   # reading a read-only CSR without writing is legal
    wfi                     # no-op in machine mode
    fence
    mv   s7, s9
    li   a0, 6
    j    halt
",
        ),
        prog(
            "csr_warl",
            "
main:
    li   t0, -1
    csrw mscratch, t0
    csrr a1, mscratch
    csrw mepc, t0
    csrr a2, mepc           # low two bits read zero
    csrw mie, t0
    csrr a3, mie            # only MTIE and MEIE exist
    csrw mcause, t0
    csrr a4, mcause
    csrw mtag, t0
    csrr a5, mtag           # nine bits
    csrr a6, misa
    csrw pmpaddr3, t0
    csrr a7, pmpaddr3       # thirty bits
    li   t0, 0x02           # W without R is reserved
    csrw pmpcfg0, t0
    csrr s0, pmpcfg0
    li   t0, 0x0800         # MPP = 01 does not exist
    csrw mstatus, t0
    csrr s1, mstatus
    li   t0, -1
    csrw mstatus, t0
    csrr s2, mstatus
    csrw mstatus, zero
    csrrsi s3, mstatus, 8   # returns the old value, sets MIE
    csrrci s4, mstatus, 8   # returns the value with MIE, clears it
    csrr s5, mstatus
    li   t0, 0x12345678
    csrrw s6, mscratch, t0  # swap
    csrrw s7, mscratch, s6
    csrw mtvec, t0
    csrr s8, mtvec          # low two bits read zero
    csrw mtag, zero
    li   a0, 7
    j    halt
",
        ),
        prog(
            "ecall_m",
            "
main:
    li   t0, 8
    csrs mstatus, t0        # MIE on
    ecall                   # cause 11 from machine mode
    mv   s0, s10
    mv   s1, s11
    la   s2, special
    csrw mtvec, s2
    ebreak                  # cause 3, handled by `special`
    li   a0, 8
    j    halt
special:                    # look at mstatus inside the handler
    csrr s3, mstatus        # MIE off, MPIE on, MPP = 11
    csrr s4, mcause
    csrr t5, mepc
    addi t5, t5, 4
    csrw mepc, t5
    mret
",
        ),
        user_prog(
            "user_basic",
            OPEN_PMP,
            "
    li   s0, 1
    ecall                   # cause 8, handler returns here
    mv   s1, s10
    csrr s2, mstatus        # CSR access from user mode: illegal
    mv   s3, s10
    mret                    # illegal in user mode
    mv   s4, s10
    wfi                     # illegal in user mode
    mv   s5, s10
    li   t0, HALT
    sw   s0, 0(t0)          # SYSCTL belongs to the kernel: tag fault on store
    mv   s6, s10
    lw   s7, 0x40(zero)     # ROM is tagged kernel: tag fault on load
    mv   s8, s10
    li   a7, 93
    li   a0, 9
    ecall
",
        ),
        user_prog(
            "pmp_user",
            "
    li   t0, 0x20000400     # entry 0: NAPOT 4 KiB at UCODE (0x80001000), R-X
    addi t0, t0, 0x1FF
    csrw pmpaddr0, t0
    li   t0, 0x20000800     # entry 1: NA4 at UDATA, RW-
    csrw pmpaddr1, t0
    li   t0, 0x20000804     # entry 2/3: TOR [UDATA+16, UDATA+32), R--
    csrw pmpaddr2, t0
    li   t0, 0x20000808
    csrw pmpaddr3, t0
    li   t1, 0x09000000     # cfg3 = TOR R, cfg2 = OFF, cfg1 = NA4 RW, cfg0 = NAPOT RX
    li   t2, 0x00001300
    or   t0, t1, t2
    ori  t0, t0, 0x1D
    csrw pmpcfg0, t0
",
            "
    li   t0, UDATA
    li   t1, 0x77
    sw   t1, 0(t0)          # NA4 word: allowed
    lw   s0, 0(t0)
    sw   t1, 4(t0)          # next word: no entry matches, cause 7
    mv   s1, s10
    lw   s2, 4(t0)          # cause 5
    mv   s3, s10
    lw   s4, 16(t0)         # TOR region is readable
    mv   s5, s9
    sw   t1, 16(t0)         # but not writable: cause 7
    mv   s6, s10
    lw   s7, 32(t0)         # just past the TOR region: cause 5
    mv   s8, s10
    li   t1, UCODE
    sw   t1, 0(t1)          # code page is not writable: cause 7
    mv   a1, s10
    li   t2, UDATA
    jalr ra, t2, 0          # data is not executable: cause 1, handler returns here
    mv   a2, s11            # mepc = UDATA
    mv   a3, s10
    li   a7, 93
    li   a0, 10
    ecall
",
        ),
        prog(
            "pmp_locked",
            "
main:
    li   t0, RAM
    li   t1, 0x55
    sw   t1, 0(t0)
    li   t2, 0x20000000     # NA4 at RAM, locked, read only
    csrw pmpaddr0, t2
    li   t2, 0x91
    csrw pmpcfg0, t2
    lw   s0, 0(t0)          # allowed
    sw   zero, 0(t0)        # machine mode is bound by a locked entry: cause 7
    mv   s1, s10
    lw   s2, 0(t0)          # still 0x55
    csrw pmpcfg0, zero      # locked: ignored
    csrr s3, pmpcfg0
    li   t2, 0x12345
    csrw pmpaddr0, t2       # locked: ignored
    csrr s4, pmpaddr0
    sw   t1, 4(t0)          # other words are free for machine mode
    lw   s5, 4(t0)
    li   t2, 0x8900         # entry 1: TOR, locked: also locks pmpaddr0 (already) and nothing else
    csrs pmpcfg0, t2
    csrr s6, pmpcfg0
    li   a0, 11
    j    halt
",
        ),
        user_prog(
            "tags_user",
            &format!(
                "{OPEN_PMP}
    li   t0, 0x120          # words owned by task 2
    csrw mtag, t0
    li   t1, UDATA
    li   t2, 0x2222
    sw   t2, 64(t1)
    li   t2, 0x00008067     # a `ret` owned by task 2
    sw   t2, 68(t1)
    li   t0, 0x1F0          # one shared read-only word
    csrw mtag, t0
    li   t2, 0x5555
    sw   t2, 72(t1)
    csrw mtag, zero
"
            ),
            "
    li   t0, UDATA
    li   t1, 0x1111
    sw   t1, 0(t0)          # own word
    lw   s0, 0(t0)
    li   s1, 0xAA
    lw   s1, 64(t0)         # foreign word: tag fault on load (25), s1 keeps 0xAA
    mv   s2, s10
    mv   s3, t6
    sw   t1, 64(t0)         # tag fault on store (26), memory unchanged
    mv   s4, s10
    sb   t1, 65(t0)         # byte store to a foreign word: also 26
    mv   s5, s10
    lw   s6, 72(t0)         # shared word: readable
    sw   t1, 72(t0)         # shared word: not writable (26)
    mv   s7, s10
    addi t2, t0, 68
    jalr ra, t2, 0          # foreign code: tag fault on fetch (24)
    mv   s8, s10
    mv   a1, s11            # mepc = the foreign address
    li   a7, 93
    li   a0, 12
    ecall
",
        ),
        prog(
            "tags_machine",
            "
main:
    li   t0, RAM
    li   t1, 0x100
    sw   t1, 0(t0)          # tag stays 0
    li   t2, 0x130          # RETAG, STAG = 3
    csrw mtag, t2
    sw   t1, 4(t0)          # tag becomes 3
    sb   t1, 8(t0)          # a byte store retags the whole word
    li   t2, 0x030          # STAG = 3 but RETAG off
    csrw mtag, t2
    sw   t1, 12(t0)         # tag stays 0
    sw   zero, 4(t0)        # keeps tag 3
    lw   s0, 4(t0)          # machine mode reads anything
    li   a0, 13
    j    halt
",
        ),
        prog(
            "mprv",
            &format!(
                "
main:
{OPEN_PMP}
    li   t0, RAM
    li   t1, 0x120          # a word owned by task 2
    csrw mtag, t1
    li   t2, 0x2222
    sw   t2, 0(t0)
    li   t1, 0x110          # a word owned by task 1
    csrw mtag, t1
    li   t2, 0x1111
    sw   t2, 4(t0)
    li   t1, 0x001          # owner 1
    csrw mtag, t1
    li   t1, 0x20000        # MPRV on, MPP = user
    csrs mstatus, t1
    lw   s0, 4(t0)          # the kernel reads task 1's word as task 1 would: allowed
    li   s1, 0xAA
    lw   s1, 0(t0)          # task 2's word: tag fault on load even in machine mode
    mv   s2, s10
    sw   t2, 0(t0)          # and on store
    mv   s3, s10
    li   t3, 0x7FF
    sw   t3, 4(t0)          # allowed; MPRV never retags
    csrr s4, mstatus        # the handler's mret keeps MPRV because MPP was restored to M
    li   t1, 0x20000
    csrc mstatus, t1
    lw   s5, 0(t0)          # plain machine mode again
    lw   s6, 4(t0)
    li   a0, 14
    j    halt
"
            ),
        ),
        user_prog(
            "devtag",
            &format!(
                "{OPEN_PMP}
    li   t0, DEVTAG
    li   t1, 0x10000001     # slot 7 (OUT) to task 1; slot 0 write is ignored
    sw   t1, 0(t0)
    lw   s0, 0(t0)
"
            ),
            "
    li   t0, OUTDATA
    li   t1, 0x5A
    sw   t1, 0(t0)          # task 1 owns OUT: allowed
    mv   s1, s9
    li   t2, DEVTAG
    sw   zero, 0(t2)        # SYSCTL is the kernel's: tag fault (26)
    mv   s2, s10
    lw   s3, 0(t2)          # and on load (25)
    mv   s4, s10
    li   t2, 0x10000100
    sw   t1, 0(t2)          # UART0 is not ours: 26
    mv   s5, s10
    sb   t1, 0(t0)          # byte access to a device: access fault (7) before the tag is looked at
    mv   s6, s10
    li   a7, 93
    li   a0, 15
    ecall
",
        ),
        prog(
            "devlock",
            "
main:
    li   t0, DEVTAG
    li   t1, 0x20000000     # slot 7 to task 2
    sw   t1, 0(t0)
    li   t2, DEVLOCK
    li   t3, 1
    sw   t3, 0(t2)
    li   t1, 0x30000000
    sw   t1, 0(t0)          # locked: ignored
    lw   s0, 0(t0)
    lw   s1, 0(t2)
    sw   zero, 0(t2)        # the lock cannot be cleared
    lw   s2, 0(t2)
    li   a0, 16
    j    halt
",
        ),
        prog(
            "irq_timer",
            "
main:
    li   t0, MTIMECMP       # compare value 0: the timer interrupt is pending at once
    sw   zero, 0(t0)
    sw   zero, 4(t0)
    li   t0, 0x80           # MTIE
    csrw mie, t0
    li   s0, 0
wait_masked:                # MIE is off: the pending interrupt must not be taken
    addi s0, s0, 1
    li   t1, 40
    bne  s0, t1, wait_masked
    mv   s1, s9             # zero traps so far
    csrsi mstatus, 8        # MIE on: taken before the next instruction
    nop
    nop
    mv   s2, s9
    mv   s3, s10            # 0x80000007
    csrr s4, mstatus        # MIE restored by mret
    li   a0, 17
    j    halt
",
        ),
        user_prog(
            "irq_user",
            &format!(
                "{OPEN_PMP}
    li   t0, MTIMECMP
    sw   zero, 0(t0)
    sw   zero, 4(t0)
    li   t0, 0x80
    csrw mie, t0            # MIE stays off: user mode takes interrupts regardless
"
            ),
            "
    li   s0, 0
spin:
    addi s0, s0, 1
    li   t1, 30
    bne  s0, t1, spin
    mv   s1, s9
    mv   s2, s10
    li   a7, 93
    li   a0, 18
    ecall
",
        ),
        prog(
            "x0_and_forwarding",
            "
main:
    li   zero, 55           # writes to x0 vanish
    addi a1, zero, 0
    li   t0, 1
    add  t1, t0, t0         # 2, back-to-back dependencies
    add  t2, t1, t1         # 4
    add  t3, t2, t1         # 6
    add  t4, t3, t0         # 7
    li   s0, RAM
    sw   t4, 0(s0)
    lw   s1, 0(s0)          # load then use at once
    addi s2, s1, 1
    lw   s3, 0(s0)
    sw   s3, 4(s0)          # load then store the loaded value
    lw   s4, 4(s0)
    add  s5, s4, s4
    mul  s6, s5, s5         # 196
    div  s7, s6, t4         # 28
    rem  s8, s6, t3         # 196 % 6 = 4
    beq  s8, t2, good       # branch on a value just produced by the divider
    li   a0, 0xBAD
    j    halt
good:
    li   a0, 19
    j    halt
",
        ),
        prog(
            "tags_reserved",
            &format!(
                "
main:
{OPEN_PMP}
    li   t0, RAM
    li   t1, 0x1F0          # one shared word
    csrw mtag, t1
    li   t2, 0x5555
    sw   t2, 0(t0)
    csrw mtag, zero         # owner register 0; the next word keeps the kernel tag
    li   t2, 0x4444
    sw   t2, 4(t0)
    li   t1, 0x20000        # MPRV on, MPP = user
    csrs mstatus, t1
    li   s0, 0xAA
    lw   s0, 4(t0)          # owner 0 does not make kernel words readable: 25
    mv   s1, s10
    sw   t2, 4(t0)          # nor writable: 26
    mv   s2, s10
    lw   s3, 0(t0)          # shared words stay readable
    li   t1, 0x00F
    csrw mtag, t1           # owner register 15
    sw   t2, 0(t0)          # owner 15 does not make shared words writable: 26
    mv   s4, s10
    lw   s5, 0(t0)
    li   t1, 0x20000
    csrc mstatus, t1
    li   a0, 20
    j    halt
"
            ),
        ),
    ]
}
