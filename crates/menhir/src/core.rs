//! The processor core: a five-stage RV32IM pipeline with machine and user
//! modes, precise traps, PMP and memory tags.
//!
//! Stage by stage:
//!
//! * **fetch** presents `pc_f` to the instruction memories (synchronous read).
//! * **decode** receives the word and its tag, decodes it, reads the register
//!   file and settles every fault that depends only on the instruction and
//!   the current privilege: fetch access fault, fetch tag fault, illegal
//!   instruction, `ecall`, `ebreak`.
//! * **execute** forwards operands, runs the ALU and the sequential
//!   multiply/divide unit, resolves branches and presents the data address to
//!   the data memories.
//! * **memory** is the commit point. The data word and its tag arrive here.
//!   Alignment, region, PMP and tag checks are made here, in the same cycle
//!   and the same stage as the write enables they gate (decision D-009).
//!   CSR instructions, `mret`, traps and interrupts also take effect here.
//! * **write-back** writes the register file.
//!
//! The memory and write-back stages never stall, so every instruction is in
//! the memory stage for exactly one cycle and every side effect happens once.

use crate::Cfg;
use quarry::dsl::*;
use quarry::Sig;

pub const RAM_BASE: u64 = 0x8000_0000;
pub const MMIO_BASE: u64 = 0x1000_0000;

/// What the core needs from the rest of the SoC, and what it offers.
pub struct CoreIo {
    // Device bus, driven in the memory stage.
    pub mmio_addr: Sig,
    pub mmio_wdata: Sig,
    pub mmio_we: Sig,
    pub mmio_re: Sig,
    /// The cycle counter, shared with the timer.
    pub mcycle: Sig,
}

/// Signals the SoC must feed back into the core. They are wires because the
/// devices are described after the core.
pub struct CoreIn {
    pub mmio_rdata: Wire,
    /// Owner tags of the eight device slots, 4 bits each.
    pub devtags: Wire,
    pub mtip: Wire,
    pub meip: Wire,
}

fn log2(n: u32) -> u32 {
    assert!(n.is_power_of_two(), "{n} is not a power of two");
    n.trailing_zeros()
}

/// PMP check for the 4-byte granule containing `addr`. Returns 1 if allowed.
/// `perm` selects the permission bit: 0 read, 1 write, 2 execute.
fn pmp_check(cfg: &Cfg, pmpcfg: &[Reg; 4], pmpaddr: &[Reg; 4], addr: Sig, perm: u32, priv_m: Sig) -> Sig {
    if !cfg.pmp {
        return lit(1, 1);
    }
    let a = addr.bits(31, 2);
    let mut cases = Vec::new();
    for i in 0..4 {
        let c = *pmpcfg[i];
        let pa = *pmpaddr[i];
        let mode = c.bits(4, 3);
        let lo = if i == 0 { lit(0, 30) } else { *pmpaddr[i - 1] };
        let tor = lo.leu(a) & a.ltu(pa);
        let na4 = a.eq(pa);
        // NAPOT: the trailing ones of pmpaddr and one more bit are don't-care.
        let dontcare = pa ^ (pa + 1);
        let napot = ((a ^ pa) & !dontcare).is_zero();
        let hit = select(lit(0, 1), &[(mode.eq(1), tor), (mode.eq(2), na4), (mode.eq(3), napot)]);
        let locked = c.bit(7);
        let ok = (priv_m & !locked) | c.bit(perm);
        cases.push((hit, ok));
    }
    select(priv_m, &cases)
}

pub fn core(cfg: &Cfg, rom_image: &[u32]) -> (CoreIo, CoreIn) {
    let rom_aw = log2(cfg.rom_words);
    let ram_aw = log2(cfg.ram_words);
    let tagw = if cfg.tags { 4 } else { 0 };
    let ramw = 32 + tagw;

    let inp = CoreIn {
        mmio_rdata: wire("mmio_rdata", 32),
        devtags: wire("devtags", 32),
        mtip: wire("mtip", 1),
        meip: wire("meip", 1),
    };

    // ---- memories ----------------------------------------------------------
    let rom = mem("rom", cfg.rom_words, 32);
    let image: Vec<u64> = rom_image.iter().map(|&w| w as u64).collect();
    rom.init(&image);
    let ram = mem("ram", cfg.ram_words, ramw);
    let regs = mem("regs", 32, 32);

    // ---- control wires that feed backwards -----------------------------------
    let flush_m = wire("flush_m", 1);
    let m_target = wire("m_target", 32);
    let redirect_e = wire("redirect_e", 1);
    let e_target = wire("e_target", 32);
    let stall_ex = wire("stall_ex", 1);
    let load_use = wire("load_use", 1);
    let stall_id = (*load_use | *stall_ex).named("stall_id");
    let redirect = (*flush_m | *redirect_e).named("redirect");

    // ---- architectural state (written in the memory stage) -------------------
    let priv_m = reg("priv_m", 1, 1); // 1 = machine, 0 = user
    let st_mie = reg("mstatus_mie", 1, 0);
    let st_mpie = reg("mstatus_mpie", 1, 0);
    let st_mpp_m = reg("mstatus_mpp_m", 1, 0);
    let st_mprv = reg("mstatus_mprv", 1, 0);
    let mie_mtie = reg("mie_mtie", 1, 0);
    let mie_meie = reg("mie_meie", 1, 0);
    let mtvec = reg("mtvec", 30, 0);
    let mscratch = reg("mscratch", 32, 0);
    let mepc = reg("mepc", 30, 0);
    let mcause_irq = reg("mcause_irq", 1, 0);
    let mcause_code = reg("mcause_code", 5, 0);
    let mtval = reg("mtval", 32, 0);
    let pmpcfg: [Reg; 4] = std::array::from_fn(|i| reg(&format!("pmpcfg{i}"), 8, 0));
    let pmpaddr: [Reg; 4] = std::array::from_fn(|i| reg(&format!("pmpaddr{i}"), 30, 0));
    let mtag = reg("mtag", 9, 0);
    let mcycle = reg("mcycle", 64, 0);
    let minstret = reg("minstret", 64, 0);
    mcycle.next(*mcycle + 1);
    let owner = mtag.bits(3, 0).named("owner");

    // ---- fetch ---------------------------------------------------------------
    let pc_f = reg("pc_f", 32, 0);
    let pc_d = reg("pc_d", 32, 0);
    let valid_d = reg("valid_d", 1, 0);
    let (rom_a_q, ram_a_q) = scope("fetch", || {
        let next = select(
            *pc_f + 4,
            &[(*flush_m, *m_target), (*redirect_e, *e_target), (stall_id, *pc_f)],
        )
        .named("pc_next");
        pc_f.next(next);
        let en = (!stall_id | redirect).named("en");
        pc_d.when(!stall_id, *pc_f);
        valid_d.when(!stall_id, 1);
        valid_d.when(redirect, 0);
        (
            rom.read_sync(pc_f.bits(rom_aw + 1, 2), en).named("rom_q"),
            ram.read_sync(pc_f.bits(ram_aw + 1, 2), en).named("ram_q"),
        )
    });

    // ---- write-back registers (declared early for the bypass) ---------------
    let w_we = reg("w_we", 1, 0);
    let w_rd = reg("w_rd", 5, 0);
    let w_data = reg("w_data", 32, 0);

    // ---- decode ----------------------------------------------------------------
    struct Dec {
        insn: Sig,
        rs1v: Sig,
        rs2v: Sig,
        imm: Sig,
        exc: Sig,
        cause: Sig,
        alu_op: Sig,
        op1_sel: Sig,
        op2_imm: Sig,
        is_branch: Sig,
        is_jal: Sig,
        is_jalr: Sig,
        is_load: Sig,
        is_store: Sig,
        is_muldiv: Sig,
        is_csr: Sig,
        is_mret: Sig,
        is_fence: Sig,
        rd_we: Sig,
        rs1: Sig,
        rs2: Sig,
    }
    let d = scope("decode", || {
        let in_rom = pc_d.bits(31, rom_aw + 2).is_zero().named("pc_in_rom");
        let in_ram = pc_d.bits(31, ram_aw + 2).eq(RAM_BASE >> (ram_aw + 2)).named("pc_in_ram");
        let insn = mux(in_ram, ram_a_q.bits(31, 0), rom_a_q).named("insn");
        let ftag = if cfg.tags { mux(in_ram, ram_a_q.bits(35, 32), lit(0, 4)) } else { lit(0, 4) };

        let opcode = insn.bits(6, 0);
        let rd = insn.bits(11, 7);
        let f3 = insn.bits(14, 12);
        let rs1 = insn.bits(19, 15).named("rs1");
        let rs2 = insn.bits(24, 20).named("rs2");
        let f7 = insn.bits(31, 25);
        let op = |v: u64| opcode.eq(v);
        let is_lui = op(0x37);
        let is_auipc = op(0x17);
        let is_jal = op(0x6F);
        let is_jalr = op(0x67) & f3.eq(0);
        let is_branch = op(0x63) & !f3.bits(2, 1).eq(1);
        let is_load = op(0x03) & (f3.eq(0) | f3.eq(1) | f3.eq(2) | f3.eq(4) | f3.eq(5));
        let is_store = op(0x23) & (f3.eq(0) | f3.eq(1) | f3.eq(2));
        let shift_imm_ok = mux(f3.eq(1), f7.eq(0), mux(f3.eq(5), f7.eq(0) | f7.eq(0x20), lit(1, 1)));
        let is_opimm = op(0x13) & shift_imm_ok;
        let f7_base = f7.eq(0);
        let f7_alt = f7.eq(0x20) & (f3.eq(0) | f3.eq(5));
        let is_muldiv = op(0x33) & f7.eq(1);
        let is_op = op(0x33) & (f7_base | f7_alt);
        let is_fence = op(0x0F) & (f3.eq(0) | f3.eq(1));
        let is_system = op(0x73);
        let sys0 = is_system & f3.eq(0);
        let is_ecall = sys0 & insn.bits(31, 7).eq(0);
        let is_ebreak = sys0 & insn.bits(31, 7).eq(0x0010_0073u64 >> 7);
        let is_mret_enc = sys0 & insn.bits(31, 7).eq(0x3020_0073u64 >> 7);
        let is_wfi_enc = sys0 & insn.bits(31, 7).eq(0x1050_0073u64 >> 7);
        let is_mret = is_mret_enc & *priv_m;
        let is_wfi = is_wfi_enc & *priv_m;

        // CSR instructions: legal if the CSR exists, the privilege suffices and
        // a read-only CSR is not written.
        let csr = insn.bits(31, 20);
        let is_csr_enc = is_system & !f3.eq(0) & !f3.eq(4);
        let c = |v: u64| csr.eq(v);
        let mut exists = vec![
            c(0x300), c(0x301), c(0x304), c(0x305), c(0x310), c(0x340), c(0x341), c(0x342), c(0x343),
            c(0x344), c(0xB00), c(0xB02), c(0xB80), c(0xB82), c(0xF11), c(0xF12), c(0xF13), c(0xF14),
            c(0xF15),
        ];
        if cfg.pmp {
            exists.extend([c(0x3A0), c(0x3B0), c(0x3B1), c(0x3B2), c(0x3B3)]);
        }
        if cfg.tags {
            exists.push(c(0x7C0));
        }
        let csr_exists = any_of(&exists);
        let csr_writes = f3.bits(1, 0).eq(1) | rs1.any();
        let csr_ro = csr.bits(11, 10).eq(3);
        // Every implemented CSR is a machine CSR (bits 9:8 = 11).
        let csr_ok = csr_exists & *priv_m & !(csr_writes & csr_ro);
        let is_csr = is_csr_enc & csr_ok;

        let legal = any_of(&[
            is_lui, is_auipc, is_jal, is_jalr, is_branch, is_load, is_store, is_opimm, is_op,
            is_muldiv, is_fence, is_ecall, is_ebreak, is_mret, is_wfi, is_csr,
        ])
        .named("legal");

        // Immediates.
        let sign = insn.bit(31);
        let imm_i = insn.bits(31, 20).sext(32);
        let imm_s = cat(&[insn.bits(31, 25), insn.bits(11, 7)]).sext(32);
        let imm_b = cat(&[sign, insn.bit(7), insn.bits(30, 25), insn.bits(11, 8), lit(0, 1)]).sext(32);
        let imm_u = cat(&[insn.bits(31, 12), lit(0, 12)]);
        let imm_j = cat(&[sign, insn.bits(19, 12), insn.bit(20), insn.bits(30, 21), lit(0, 1)]).sext(32);
        let imm = select(
            imm_i,
            &[(is_store, imm_s), (is_branch, imm_b), (is_lui | is_auipc, imm_u), (is_jal, imm_j)],
        )
        .named("imm");

        // ALU operation: {alt, funct3} for OP and OP-IMM, plain add otherwise.
        let alt = (is_op & f7_alt) | (is_opimm & f3.eq(5) & f7.eq(0x20));
        let alu_op = mux(is_op | is_opimm, cat(&[alt, f3]), lit(0, 4)).named("alu_op");
        // Operand 1: 0 = rs1, 1 = pc, 2 = zero.
        let op1_sel = select(lit(0, 2), &[(is_auipc | is_jal | is_branch, lit(1, 2)), (is_lui, lit(2, 2))]);
        let op2_imm = !(is_op | is_muldiv);

        // Faults that are known here.
        let fetch_access = !(in_rom | in_ram)
            | !pmp_check(cfg, &pmpcfg, &pmpaddr, *pc_d, 2, *priv_m);
        let fetch_tag = if cfg.tags {
            // Tags 0 (kernel) and 15 (shared) are never owned by a task.
            let own = ftag.eq(owner) & ftag.any() & !ftag.eq(15);
            !*priv_m & !(own | ftag.eq(15))
        } else {
            lit(0, 1)
        };
        let exc = (fetch_access | fetch_tag | !legal | is_ecall | is_ebreak).named("exc");
        let cause = select(
            lit(2, 5),
            &[
                (fetch_access, lit(1, 5)),
                (fetch_tag, lit(24, 5)),
                (!legal, lit(2, 5)),
                (is_ebreak, lit(3, 5)),
                (is_ecall, mux(*priv_m, lit(11, 5), lit(8, 5))),
            ],
        )
        .named("cause");

        // Register file read, with the write-back bypass.
        let read = |r: Sig| {
            let raw = regs.read(r);
            let hit = *w_we & w_rd.eq(r);
            mux(r.is_zero(), lit(0, 32), mux(hit, *w_data, raw))
        };
        let rs1v = read(rs1).named("rs1v");
        let rs2v = read(rs2).named("rs2v");
        let writes_rd = is_lui | is_auipc | is_jal | is_jalr | is_load | is_opimm | is_op | is_muldiv | is_csr;
        let rd_we = (writes_rd & rd.any()).named("rd_we");
        Dec {
            insn,
            rs1v,
            rs2v,
            imm,
            exc,
            cause,
            alu_op,
            op1_sel,
            op2_imm,
            is_branch,
            is_jal,
            is_jalr,
            is_load,
            is_store,
            is_muldiv,
            is_csr,
            is_mret,
            is_fence,
            rd_we,
            rs1,
            rs2,
        }
    });

    // ---- execute -----------------------------------------------------------
    let e_valid = reg("e_valid", 1, 0);
    let m_valid = reg("m_valid", 1, 0);
    // Memory-stage values needed for forwarding.
    let m_rd_we = reg("m_rd_we", 1, 0);
    let m_insn = reg("m_insn", 32, 0);
    let m_result = reg("m_result", 32, 0);
    let m_is_load = reg("m_is_load", 1, 0);
    let m_is_csr = reg("m_is_csr", 1, 0);

    struct Ex {
        pc: Sig,
        insn: Sig,
        result: Sig,
        wdata: Sig,
        exc: Sig,
        cause: Sig,
        is_load: Sig,
        is_store: Sig,
        is_csr: Sig,
        is_mret: Sig,
        is_fence: Sig,
        rd_we: Sig,
        mem_en: Sig,
        addr: Sig,
    }
    let e = scope("ex", || {
        let adv = !*stall_ex; // the stage takes a new instruction
        let r = |name: &str, w: u32, v: Sig| {
            let x = reg(name, w, 0);
            x.when(adv, v);
            *x
        };
        let pc = r("pc", 32, *pc_d);
        let insn = r("insn", 32, d.insn);
        let imm = r("imm", 32, d.imm);
        let exc_in = r("exc_in", 1, d.exc);
        let cause_in = r("cause_in", 5, d.cause);
        let alu_op = r("alu_op", 4, d.alu_op);
        let op1_sel = r("op1_sel", 2, d.op1_sel);
        let op2_imm = r("op2_imm", 1, d.op2_imm);
        let is_branch = r("is_branch", 1, d.is_branch);
        let is_jal = r("is_jal", 1, d.is_jal);
        let is_jalr = r("is_jalr", 1, d.is_jalr);
        let is_load = r("is_load", 1, d.is_load);
        let is_store = r("is_store", 1, d.is_store);
        let is_muldiv = r("is_muldiv", 1, d.is_muldiv);
        let is_csr = r("is_csr", 1, d.is_csr);
        let is_mret = r("is_mret", 1, d.is_mret);
        let is_fence = r("is_fence", 1, d.is_fence);
        let rd_we = r("rd_we", 1, d.rd_we);
        let rs1 = insn.bits(19, 15);
        let rs2 = insn.bits(24, 20);
        let rd = insn.bits(11, 7);
        let f3 = insn.bits(14, 12);

        // Valid bit: a bubble on a load-use stall, cleared by any redirect.
        e_valid.next(*valid_d);
        e_valid.when(*load_use, 0);
        e_valid.when(*stall_ex, *e_valid);
        e_valid.when(redirect, 0);

        // Load-use hazard: the instruction in decode needs a register that
        // the load here will only have in write-back.
        let d_uses_rs1 = !(d.is_jal | d.op1_sel.eq(2) | (d.op1_sel.eq(1) & !d.is_branch));
        let d_uses_rs2 = d.is_branch | d.is_store | !d.op2_imm;
        load_use.assign(
            *valid_d
                & *e_valid
                & is_load
                & rd_we
                & ((d_uses_rs1 & d.rs1.eq(rd)) | (d_uses_rs2 & d.rs2.eq(rd))),
        );

        // Forwarding: memory stage first, then write-back, then the value
        // read in decode.
        let m_rd = m_insn.bits(11, 7);
        let m_fwd_ok = *m_valid & *m_rd_we & !*m_is_load & !*m_is_csr;
        let rs1_reg = reg("rs1v", 32, 0);
        let rs2_reg = reg("rs2v", 32, 0);
        let fwd = |r: Sig, v: Sig| {
            select(v, &[(m_fwd_ok & m_rd.eq(r), *m_result), (*w_we & w_rd.eq(r), *w_data)])
        };
        let a = fwd(rs1, *rs1_reg).named("a");
        let b = fwd(rs2, *rs2_reg).named("b");
        // While stalled the forwarding sources move on, so keep what they said.
        rs1_reg.next(mux(adv, d.rs1v, a));
        rs2_reg.next(mux(adv, d.rs2v, b));

        let op1 = select(a, &[(op1_sel.eq(1), pc), (op1_sel.eq(2), lit(0, 32))]);
        let op2 = mux(op2_imm, imm, b);
        let sh = op2.bits(4, 0);
        let sum = (op1 + op2).named("sum");
        let alu = scope("alu", || {
            select(
                sum,
                &[
                    (alu_op.eq(0b1000), op1 - op2),
                    (alu_op.eq(0b0001), op1.shl(sh)),
                    (alu_op.eq(0b0010), op1.lts(op2).zext(32)),
                    (alu_op.eq(0b0011), op1.ltu(op2).zext(32)),
                    (alu_op.eq(0b0100), op1 ^ op2),
                    (alu_op.eq(0b0101), op1.shr(sh)),
                    (alu_op.eq(0b1101), op1.sra(sh)),
                    (alu_op.eq(0b0110), op1 | op2),
                    (alu_op.eq(0b0111), op1 & op2),
                ],
            )
            .named("out")
        });

        // Branches and jumps.
        let eq = a.eq(b);
        let lt = a.lts(b);
        let ltu = a.ltu(b);
        let cond = select(
            eq,
            &[(f3.eq(1), !eq), (f3.eq(4), lt), (f3.eq(5), !lt), (f3.eq(6), ltu), (f3.eq(7), !ltu)],
        );
        let jalr_target = cat(&[(a + imm).bits(31, 1), lit(0, 1)]);
        let target = mux(is_jalr, jalr_target, sum).named("target");
        let live = (*e_valid & !exc_in).named("live");
        let taken = (live & (is_jal | is_jalr | (is_branch & cond))).named("taken");
        let misaligned = (taken & target.bit(1)).named("misaligned");
        redirect_e.assign(taken & !misaligned);
        e_target.assign(target);

        // Sequential multiply and divide (decision D-010).
        let (md_result, md_done) = scope("muldiv", || {
            let busy = reg("busy", 1, 0);
            let done = reg("done", 1, 0);
            let count = reg("count", 5, 0);
            let hi = reg("hi", 33, 0);
            let lo = reg("lo", 32, 0);
            let opb = reg("opb", 32, 0);
            let neg_lo = reg("neg_lo", 1, 0);
            let neg_hi = reg("neg_hi", 1, 0);
            let is_div = f3.bit(2);
            let want = live & is_muldiv;
            let start = (want & !*busy & !*done).named("start");
            // Signedness of each operand: MUL/MULH signed-signed, MULHSU
            // signed-unsigned, MULHU unsigned; DIV/REM signed, DIVU/REMU not.
            let a_signed = mux(is_div, !f3.bit(0), !f3.bits(1, 0).eq(3));
            let b_signed = mux(is_div, !f3.bit(0), !f3.bit(1));
            let a_neg = a_signed & a.bit(31);
            let b_neg = b_signed & b.bit(31);
            let a_abs = mux(a_neg, lit(0, 32) - a, a);
            let b_abs = mux(b_neg, lit(0, 32) - b, b);
            // Multiply: add the multiplicand into the high half when the low
            // bit of the multiplier is set, then shift the pair right.
            let add = (hi.bits(31, 0).zext(33) + mux(lo.bit(0), opb.zext(33), lit(0, 33))).named("mul_add");
            let mul_hi = add.bits(32, 1).zext(33);
            let mul_lo = cat(&[add.bit(0), lo.bits(31, 1)]);
            // Divide: shift the pair left, subtract the divisor if it fits.
            let shifted = cat(&[hi.bits(31, 0), lo.bit(31)]).named("div_shift");
            let fits = shifted.geu(opb.zext(33));
            let div_hi = mux(fits, shifted - opb.zext(33), shifted);
            let div_lo = cat(&[lo.bits(30, 0), fits]);
            let step_div = reg("is_div", 1, 0);
            hi.when(*busy, mux(*step_div, div_hi, mul_hi));
            lo.when(*busy, mux(*step_div, div_lo, mul_lo));
            hi.when(start, 0);
            lo.when(start, a_abs);
            opb.when(start, b_abs);
            step_div.when(start, is_div);
            // The quotient of a division by zero is all ones and stays so.
            neg_lo.when(start, mux(is_div, (a_neg ^ b_neg) & b.any(), a_neg ^ b_neg));
            // The remainder takes the sign of the dividend.
            neg_hi.when(start, mux(is_div, a_neg, a_neg ^ b_neg));
            count.when(*busy, *count + 1);
            count.when(start, 0);
            busy.when(*busy & count.eq(31), 0);
            busy.when(start, 1);
            done.when(*busy & count.eq(31), 1);
            done.when(adv, 0);
            // Any redirect from the memory stage abandons the operation.
            busy.when(*flush_m, 0);
            done.when(*flush_m, 0);
            // Result: 64-bit product, or quotient (lo) and remainder (hi).
            let prod = cat(&[hi.bits(31, 0), *lo]);
            let prod_s = mux(*neg_lo, lit(0, 64) - prod, prod);
            let quot = mux(*neg_lo, lit(0, 32) - *lo, *lo);
            let rem = mux(*neg_hi, lit(0, 32) - hi.bits(31, 0), hi.bits(31, 0));
            let result = select(
                prod_s.bits(31, 0),
                &[
                    (f3.bit(2) & !f3.bit(1), quot),
                    (f3.bit(2) & f3.bit(1), rem),
                    (f3.bits(1, 0).any(), prod_s.bits(63, 32)),
                ],
            )
            .named("result");
            stall_ex.assign(want & !*done);
            (result, *done)
        });
        let _ = md_done;

        let link = pc + 4;
        // A load or store always carries its address forward, whatever else
        // the control bits say: the address that is checked in the memory
        // stage is then by construction the address that was read here.
        let result = select(
            alu,
            &[(is_load | is_store, sum), (misaligned, target), (is_jal | is_jalr, link), (is_muldiv, md_result)],
        )
        .named("result");
        let exc = (exc_in | misaligned).named("exc");
        let cause = mux(exc_in, cause_in, lit(0, 5));
        let mem_en = (live & (is_load | is_store)).named("mem_en");
        Ex {
            pc,
            insn,
            result,
            wdata: mux(is_csr, a, b),
            exc,
            cause,
            is_load,
            is_store,
            is_csr,
            is_mret,
            is_fence,
            rd_we,
            mem_en,
            addr: sum,
        }
    });

    // Data memories are read in execute so the word is there in memory stage.
    let ram_b_q = ram.read_sync(e.addr.bits(ram_aw + 1, 2), e.mem_en).named("ram_b_q");
    let rom_b_q = rom.read_sync(e.addr.bits(rom_aw + 1, 2), e.mem_en).named("rom_b_q");

    // ---- memory: the commit stage -------------------------------------------
    let io = scope("mem", || {
        m_valid.next(*e_valid);
        m_valid.when(*stall_ex, 0);
        m_valid.when(*flush_m, 0);
        let pc = reg("pc", 32, 0);
        pc.next(e.pc);
        m_insn.next(e.insn);
        m_result.next(e.result);
        m_rd_we.next(e.rd_we);
        m_is_load.next(e.is_load);
        m_is_csr.next(e.is_csr);
        let r = |name: &str, w: u32, v: Sig| {
            let x = reg(name, w, 0);
            x.next(v);
            *x
        };
        let wdata = r("wdata", 32, e.wdata);
        let exc_in = r("exc_in", 1, e.exc);
        let cause_in = r("cause_in", 5, e.cause);
        let is_store = r("is_store", 1, e.is_store);
        let is_mret = r("is_mret", 1, e.is_mret);
        let is_fence = r("is_fence", 1, e.is_fence);
        let insn = *m_insn;
        let is_load = *m_is_load;
        let is_csr = *m_is_csr;
        let addr = *m_result;
        let f3 = insn.bits(14, 12);
        let size = f3.bits(1, 0);
        let off = addr.bits(1, 0);

        // A store that wrote the word this instruction just read: use its data.
        let byp_valid = reg("byp_valid", 1, 0);
        let byp_word = reg("byp_word", ramw, 0);
        let word = mux(*byp_valid, *byp_word, ram_b_q).named("word");
        let ram_word = word.bits(31, 0);
        let ram_tag = if cfg.tags { word.bits(35, 32) } else { lit(0, 4) };

        // Where the address points.
        let a_rom = addr.bits(31, rom_aw + 2).is_zero().named("a_rom");
        let a_ram = addr.bits(31, ram_aw + 2).eq(RAM_BASE >> (ram_aw + 2)).named("a_ram");
        let a_mmio = addr.bits(31, 11).eq(MMIO_BASE >> 11).named("a_mmio");
        let slot = addr.bits(10, 8);
        let devtag = inp.devtags.shr(cat(&[slot, lit(0, 2)])).bits(3, 0).named("devtag");

        // Privilege that data accesses are checked against (mstatus.MPRV).
        let eff_m = mux(*priv_m & *st_mprv, *st_mpp_m, *priv_m).named("eff_m");

        // The checks, in the order the architecture fixes.
        let is_mem = is_load | is_store;
        let misaligned = (size.eq(1) & off.bit(0)) | (size.eq(2) & off.any());
        let word_access = size.eq(2);
        let region_ok = mux(is_store, a_ram | (a_mmio & word_access), a_ram | a_rom | (a_mmio & word_access));
        let pmp_r = pmp_check(cfg, &pmpcfg, &pmpaddr, addr, 0, eff_m).named("pmp_r");
        let pmp_w = pmp_check(cfg, &pmpcfg, &pmpaddr, addr, 1, eff_m).named("pmp_w");
        let pmp_ok = mux(is_store, pmp_w, pmp_r).named("pmp_ok");
        let access_fault = (!region_ok | !pmp_ok).named("access_fault");
        let tag_ok = if cfg.tags {
            let tag = select(lit(0, 4), &[(a_ram, ram_tag), (a_mmio, devtag)]).named("tag");
            let own = (tag.eq(owner) & tag.any() & !tag.eq(15)).named("tag_own");
            // The shared tag grants a read, never a write: a store is judged
            // as a store even if the load bit were also set.
            (eff_m | own | (is_load & !is_store & tag.eq(15))).named("tag_ok")
        } else {
            lit(1, 1)
        };
        let mem_exc = (is_mem & !exc_in & (misaligned | access_fault | !tag_ok)).named("mem_exc");
        let mem_cause = select(
            mux(is_store, lit(26, 5), lit(25, 5)),
            &[
                (misaligned, mux(is_store, lit(6, 5), lit(4, 5))),
                (access_fault, mux(is_store, lit(7, 5), lit(5, 5))),
            ],
        );

        // Interrupts are taken in place of the instruction in this stage.
        let irq_ext = *inp.meip & *mie_meie;
        let irq_tim = *inp.mtip & *mie_mtie;
        let irq = (*m_valid & (irq_ext | irq_tim) & (!*priv_m | *st_mie)).named("irq");
        let exc = (exc_in | mem_exc).named("exc");
        let trap = (*m_valid & (irq | exc)).named("trap");
        let commit = (*m_valid & !irq & !exc).named("commit");

        // Loads.
        let src = select(ram_word, &[(a_rom, rom_b_q), (a_mmio, *inp.mmio_rdata)]);
        let shifted = src.shr(cat(&[off, lit(0, 3)]));
        let byte = shifted.bits(7, 0);
        let half = shifted.bits(15, 0);
        let load_data = select(
            shifted,
            &[
                (f3.eq(0), byte.sext(32)),
                (f3.eq(1), half.sext(32)),
                (f3.eq(4), byte.zext(32)),
                (f3.eq(5), half.zext(32)),
            ],
        )
        .named("load_data");

        // Stores: merge into the word that was read, write the whole word.
        let bshift = cat(&[off, lit(0, 3)]);
        let mask = select(
            lit(0xFFFF_FFFF, 32),
            &[(size.eq(0), lit(0xFF, 32).shl(bshift)), (size.eq(1), lit(0xFFFF, 32).shl(bshift))],
        );
        let new_word = ((ram_word & !mask) | (wdata.shl(bshift) & mask)).named("new_word");
        let ram_we = (commit & is_store & a_ram).named("ram_we");
        let ram_wdata = if cfg.tags {
            // Rule T8: only a machine-privilege store with RETAG set changes the tag.
            let new_tag = mux(eff_m & mtag.bit(8), mtag.bits(7, 4), ram_tag).named("new_tag");
            cat(&[new_tag, new_word])
        } else {
            new_word
        };
        let ram_waddr = addr.bits(ram_aw + 1, 2);
        ram.write(ram_we, ram_waddr, ram_wdata);
        byp_valid.next(ram_we & e.mem_en & e.addr.bits(ram_aw + 1, 2).eq(ram_waddr));
        byp_word.next(ram_wdata);
        let mmio_we = (commit & is_store & a_mmio).named("mmio_we");
        let mmio_re = (commit & is_load & a_mmio).named("mmio_re");

        // CSRs.
        let csr = insn.bits(31, 20);
        let mstatus = cat(&[
            lit(0, 10),
            lit(1, 1), // TW
            lit(0, 3),
            *st_mprv,
            lit(0, 4),
            *st_mpp_m,
            *st_mpp_m,
            lit(0, 3),
            *st_mpie,
            lit(0, 3),
            *st_mie,
            lit(0, 3),
        ])
        .named("mstatus");
        let mip = cat(&[lit(0, 20), *inp.meip, lit(0, 3), *inp.mtip, lit(0, 7)]).named("mip");
        let mie = cat(&[lit(0, 20), *mie_meie, lit(0, 3), *mie_mtie, lit(0, 7)]);
        let mut rd_cases = vec![
            (csr.eq(0x300), mstatus),
            (csr.eq(0x301), lit(0x4010_1100, 32)),
            (csr.eq(0x304), mie),
            (csr.eq(0x305), cat(&[*mtvec, lit(0, 2)])),
            (csr.eq(0x340), *mscratch),
            (csr.eq(0x341), cat(&[*mepc, lit(0, 2)])),
            (csr.eq(0x342), cat(&[*mcause_irq, lit(0, 26), *mcause_code])),
            (csr.eq(0x343), *mtval),
            (csr.eq(0x344), mip),
            (csr.eq(0xB00), mcycle.bits(31, 0)),
            (csr.eq(0xB80), mcycle.bits(63, 32)),
            (csr.eq(0xB02), minstret.bits(31, 0)),
            (csr.eq(0xB82), minstret.bits(63, 32)),
        ];
        if cfg.pmp {
            rd_cases.push((csr.eq(0x3A0), cat(&[*pmpcfg[3], *pmpcfg[2], *pmpcfg[1], *pmpcfg[0]])));
            for i in 0..4 {
                rd_cases.push((csr.eq(0x3B0 + i as u64), pmpaddr[i].zext(32)));
            }
        }
        if cfg.tags {
            rd_cases.push((csr.eq(0x7C0), mtag.zext(32)));
        }
        let csr_rdata = select(lit(0, 32), &rd_cases).named("csr_rdata");
        let csr_src = mux(f3.bit(2), insn.bits(19, 15).zext(32), wdata);
        let csr_new = select(
            csr_src,
            &[(f3.bits(1, 0).eq(2), csr_rdata | csr_src), (f3.bits(1, 0).eq(3), csr_rdata & !csr_src)],
        )
        .named("csr_new");
        // Decode already refuses CSR instructions and mret in user mode. The
        // privilege is checked again here, at the point of effect, so that
        // nothing a pipeline register holds can change machine state from
        // user mode.
        let csr_we =
            (commit & is_csr & *priv_m & (f3.bits(1, 0).eq(1) | insn.bits(19, 15).any())).named("csr_we");
        let wr = |n: u64| csr_we & csr.eq(n);

        // Trap entry values.
        let irq_code = mux(irq_ext, lit(11, 5), lit(7, 5));
        let cause = select(mem_cause, &[(irq, irq_code), (exc_in, cause_in)]).named("cause");
        let tval = select(
            addr, // misaligned jump target, or the data address
            &[
                (irq, lit(0, 32)),
                (exc_in & (cause_in.eq(1) | cause_in.eq(24)), *pc),
                (exc_in & cause_in.eq(2), insn),
                (exc_in & (cause_in.eq(3) | cause_in.eq(8) | cause_in.eq(11)), lit(0, 32)),
            ],
        )
        .named("tval");
        let do_mret = (commit & is_mret & *priv_m).named("do_mret");

        // mstatus
        let w300 = wr(0x300);
        st_mie.when(w300, csr_new.bit(3));
        st_mpie.when(w300, csr_new.bit(7));
        st_mpp_m.when(w300, csr_new.bits(12, 11).eq(3));
        st_mprv.when(w300, csr_new.bit(17));
        st_mie.when(do_mret, *st_mpie);
        st_mpie.when(do_mret, 1);
        st_mpp_m.when(do_mret, 0);
        st_mprv.when(do_mret & !*st_mpp_m, 0);
        priv_m.when(do_mret, *st_mpp_m);
        st_mpie.when(trap, *st_mie);
        st_mie.when(trap, 0);
        st_mpp_m.when(trap, *priv_m);
        priv_m.when(trap, 1);

        mie_mtie.when(wr(0x304), csr_new.bit(7));
        mie_meie.when(wr(0x304), csr_new.bit(11));
        mtvec.when(wr(0x305), csr_new.bits(31, 2));
        mscratch.when(wr(0x340), csr_new);
        mepc.when(wr(0x341), csr_new.bits(31, 2));
        mepc.when(trap, pc.bits(31, 2));
        mcause_irq.when(wr(0x342), csr_new.bit(31));
        mcause_code.when(wr(0x342), csr_new.bits(4, 0));
        mcause_irq.when(trap, irq);
        mcause_code.when(trap, cause);
        mtval.when(wr(0x343), csr_new);
        mtval.when(trap, tval);
        if cfg.pmp {
            for i in 0..4 {
                let byte = csr_new.bits(8 * i as u32 + 7, 8 * i as u32);
                // Bits 6:5 do not exist; W without R is reserved and becomes no access.
                let w_ok = byte.bit(1) & byte.bit(0);
                let legal = cat(&[byte.bit(7), lit(0, 2), byte.bits(4, 2), w_ok, byte.bit(0)]);
                pmpcfg[i].when(wr(0x3A0) & !pmpcfg[i].bit(7), legal);
                let next_tor_locked = if i < 3 {
                    pmpcfg[i + 1].bit(7) & pmpcfg[i + 1].bits(4, 3).eq(1)
                } else {
                    lit(0, 1)
                };
                pmpaddr[i].when(
                    wr(0x3B0 + i as u64) & !pmpcfg[i].bit(7) & !next_tor_locked,
                    csr_new.bits(29, 0),
                );
            }
        }
        if cfg.tags {
            mtag.when(wr(0x7C0), csr_new.bits(8, 0));
        }
        minstret.when(commit, *minstret + 1);

        // Redirects from this stage.
        let resume = is_csr | is_fence;
        flush_m.assign(trap | (commit & (is_mret | resume)));
        m_target.assign(select(
            *pc + 4,
            &[(trap, cat(&[*mtvec, lit(0, 2)])), (do_mret, cat(&[*mepc, lit(0, 2)]))],
        ));

        // Write-back.
        let rd_data = select(*m_result, &[(is_load, load_data), (is_csr, csr_rdata)]).named("rd_data");
        let rd_we = (commit & *m_rd_we).named("rd_we");
        w_we.next(rd_we);
        w_rd.next(insn.bits(11, 7));
        w_data.next(rd_data);
        regs.write(*w_we, *w_rd, *w_data);

        // The retire port: what the instruction in the commit stage did.
        output("rt_valid", *m_valid);
        output("rt_trap", trap);
        output("rt_irq", irq);
        output("rt_cause", cause);
        output("rt_tval", tval);
        output("rt_pc", *pc);
        output("rt_insn", insn);
        output("rt_priv_m", *priv_m);
        output("rt_rd_we", rd_we);
        output("rt_rd", insn.bits(11, 7));
        output("rt_rd_data", rd_data);
        output("rt_ram_we", ram_we);
        output("rt_ram_addr", ram_waddr.zext(32));
        output("rt_ram_data", ram_wdata.zext(36));
        output("rt_mmio_we", mmio_we);
        output("rt_mmio_re", mmio_re);
        output("rt_addr", addr);
        output("rt_wdata", wdata);
        output("rt_mip", mip);
        output("rt_is_csr", commit & is_csr);
        output("rt_csr", csr);

        CoreIo { mmio_addr: addr.bits(10, 0), mmio_wdata: wdata, mmio_we, mmio_re, mcycle: *mcycle }
    });

    (io, inp)
}
