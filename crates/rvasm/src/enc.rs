//! Instruction encoders, one function per instruction format.
//!
//! Registers are numbers 0 to 31. Immediates are checked: an encoder panics
//! on a value that does not fit, because silently truncating an immediate
//! produces a different program.

fn reg(r: u32) -> u32 {
    assert!(r < 32, "register x{r} does not exist");
    r
}

fn fits_signed(v: i32, bits: u32) -> bool {
    let lim = 1i32 << (bits - 1);
    (-lim..lim).contains(&v)
}

pub fn r_type(opcode: u32, funct3: u32, funct7: u32, rd: u32, rs1: u32, rs2: u32) -> u32 {
    funct7 << 25 | reg(rs2) << 20 | reg(rs1) << 15 | funct3 << 12 | reg(rd) << 7 | opcode
}

pub fn i_type(opcode: u32, funct3: u32, rd: u32, rs1: u32, imm: i32) -> u32 {
    assert!(fits_signed(imm, 12), "immediate {imm} does not fit in 12 bits");
    (imm as u32 & 0xFFF) << 20 | reg(rs1) << 15 | funct3 << 12 | reg(rd) << 7 | opcode
}

pub fn s_type(opcode: u32, funct3: u32, rs1: u32, rs2: u32, imm: i32) -> u32 {
    assert!(fits_signed(imm, 12), "offset {imm} does not fit in 12 bits");
    let u = imm as u32;
    (u >> 5 & 0x7F) << 25 | reg(rs2) << 20 | reg(rs1) << 15 | funct3 << 12 | (u & 0x1F) << 7 | opcode
}

pub fn b_type(funct3: u32, rs1: u32, rs2: u32, offset: i32) -> u32 {
    assert!(fits_signed(offset, 13), "branch offset {offset} is out of range");
    let u = offset as u32;
    (u >> 12 & 1) << 31
        | (u >> 5 & 0x3F) << 25
        | reg(rs2) << 20
        | reg(rs1) << 15
        | funct3 << 12
        | (u >> 1 & 0xF) << 8
        | (u >> 11 & 1) << 7
        | 0x63
}

/// `imm20` is the upper 20 bits, already shifted down.
pub fn u_type(opcode: u32, rd: u32, imm20: u32) -> u32 {
    assert!(imm20 < 1 << 20, "upper immediate {imm20:#x} does not fit in 20 bits");
    imm20 << 12 | reg(rd) << 7 | opcode
}

pub fn j_type(rd: u32, offset: i32) -> u32 {
    assert!(fits_signed(offset, 21), "jump offset {offset} is out of range");
    let u = offset as u32;
    (u >> 20 & 1) << 31 | (u >> 1 & 0x3FF) << 21 | (u >> 11 & 1) << 20 | (u >> 12 & 0xFF) << 12 | reg(rd) << 7 | 0x6F
}

pub fn lui(rd: u32, imm20: u32) -> u32 {
    u_type(0x37, rd, imm20)
}
pub fn auipc(rd: u32, imm20: u32) -> u32 {
    u_type(0x17, rd, imm20)
}
pub fn jal(rd: u32, offset: i32) -> u32 {
    j_type(rd, offset)
}
pub fn jalr(rd: u32, rs1: u32, imm: i32) -> u32 {
    i_type(0x67, 0, rd, rs1, imm)
}
pub fn addi(rd: u32, rs1: u32, imm: i32) -> u32 {
    i_type(0x13, 0, rd, rs1, imm)
}
pub fn csr(funct3: u32, rd: u32, csr: u32, rs1_or_imm: u32) -> u32 {
    assert!(csr < 4096, "CSR number {csr:#x} does not exist");
    csr << 20 | reg(rs1_or_imm) << 15 | funct3 << 12 | reg(rd) << 7 | 0x73
}

pub const ECALL: u32 = 0x0000_0073;
pub const EBREAK: u32 = 0x0010_0073;
pub const MRET: u32 = 0x3020_0073;
pub const WFI: u32 = 0x1050_0073;
pub const NOP: u32 = 0x0000_0013;
pub const FENCE: u32 = 0x0FF0_000F;
pub const FENCE_I: u32 = 0x0000_100F;

/// The two words of `li rd, value` for a value that needs both.
pub fn li32(rd: u32, value: u32) -> [u32; 2] {
    // addi sign-extends its 12 bits, so round the upper part.
    let hi = value.wrapping_add(0x800) >> 12;
    let lo = (value & 0xFFF) as i32;
    let lo = if lo >= 0x800 { lo - 0x1000 } else { lo };
    [lui(rd, hi), addi(rd, rd, lo)]
}
