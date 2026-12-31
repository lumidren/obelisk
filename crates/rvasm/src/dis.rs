//! The way back: the text of an instruction word.
//!
//! The text is what [`crate::assemble`] accepts for the same word at the same
//! address. A word that is not an RV32IM or machine-level instruction comes
//! back as `.word`.

use crate::{reg_name as r, CSRS};

pub fn disassemble(w: u32, pc: u32) -> String {
    let (rd, rs1, rs2) = (r(w >> 7 & 31), r(w >> 15 & 31), r(w >> 20 & 31));
    let (f3, f7) = ((w >> 12 & 7) as usize, w >> 25);
    let imm_i = (w as i32) >> 20;
    let data = || format!(".word {w:#010x}");
    let pick = |names: [&str; 8]| if names[f3].is_empty() { None } else { Some(names[f3].to_string()) };
    let text = match w & 0x7F {
        0x37 => Some(format!("lui {rd}, {:#x}", w >> 12)),
        0x17 => Some(format!("auipc {rd}, {:#x}", w >> 12)),
        0x6F => {
            let off = ((w as i32) >> 31) << 20 | (w & 0xFF000) as i32 | (w >> 9 & 0x800) as i32 | (w >> 20 & 0x7FE) as i32;
            Some(format!("jal {rd}, {:#x}", pc.wrapping_add(off as u32)))
        }
        0x67 if f3 == 0 => Some(format!("jalr {rd}, {imm_i}({rs1})")),
        0x63 => {
            let off = ((w as i32) >> 31) << 12 | (w << 4 & 0x800) as i32 | (w >> 20 & 0x7E0) as i32 | (w >> 7 & 0x1E) as i32;
            pick(["beq", "bne", "", "", "blt", "bge", "bltu", "bgeu"]).map(|n| format!("{n} {rs1}, {rs2}, {:#x}", pc.wrapping_add(off as u32)))
        }
        0x03 => pick(["lb", "lh", "lw", "", "lbu", "lhu", "", ""]).map(|n| format!("{n} {rd}, {imm_i}({rs1})")),
        0x23 => {
            let off = ((w as i32) >> 25) << 5 | (w >> 7 & 31) as i32;
            pick(["sb", "sh", "sw", "", "", "", "", ""]).map(|n| format!("{n} {rs2}, {off}({rs1})"))
        }
        0x13 => match (f3, f7) {
            (1, 0) => Some(format!("slli {rd}, {rs1}, {}", w >> 20 & 31)),
            (5, 0) => Some(format!("srli {rd}, {rs1}, {}", w >> 20 & 31)),
            (5, 0x20) => Some(format!("srai {rd}, {rs1}, {}", w >> 20 & 31)),
            (1 | 5, _) => None,
            _ => pick(["addi", "", "slti", "sltiu", "xori", "", "ori", "andi"]).map(|n| format!("{n} {rd}, {rs1}, {imm_i}")),
        },
        0x33 => match f7 {
            0 => pick(["add", "sll", "slt", "sltu", "xor", "srl", "or", "and"]),
            0x20 => pick(["sub", "", "", "", "", "sra", "", ""]),
            1 => pick(["mul", "mulh", "mulhsu", "mulhu", "div", "divu", "rem", "remu"]),
            _ => None,
        }
        .map(|n| format!("{n} {rd}, {rs1}, {rs2}")),
        0x73 if f3 == 0 => match w {
            crate::enc::ECALL => Some("ecall".into()),
            crate::enc::EBREAK => Some("ebreak".into()),
            crate::enc::MRET => Some("mret".into()),
            crate::enc::WFI => Some("wfi".into()),
            _ => None,
        },
        0x73 => {
            let csr = CSRS.iter().find(|c| c.1 == w >> 20).map_or(format!("{:#x}", w >> 20), |c| c.0.to_string());
            let source = if f3 >= 5 { (w >> 15 & 31).to_string() } else { rs1.to_string() };
            pick(["", "csrrw", "csrrs", "csrrc", "", "csrrwi", "csrrsi", "csrrci"]).map(|n| format!("{n} {rd}, {csr}, {source}"))
        }
        _ if w == crate::enc::FENCE => Some("fence".into()),
        _ if w == crate::enc::FENCE_I => Some("fence.i".into()),
        _ => None,
    };
    text.unwrap_or_else(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever the text says assembles to the same word again.
    #[test]
    fn text_assembles_to_the_same_word() {
        let mut x = 0x1234_5678u32;
        let (mut real, pc) = (0, 0x8000_0000u32);
        for i in 0..200_000u32 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            // Real opcodes most of the time.
            let ops = [0x37, 0x17, 0x6F, 0x67, 0x63, 0x03, 0x23, 0x13, 0x33, 0x73];
            let mut w = if i % 8 == 0 { x } else { x & !0x7F | ops[(i % 10) as usize] };
            if i % 3 == 0 {
                w &= 0x41FF_FFFF; // makes the register forms likely
            }
            let text = disassemble(w, pc);
            real += !text.starts_with(".word") as u32;
            match crate::assemble(&text, pc) {
                Ok(p) => assert_eq!(p.words, vec![w], "{w:#010x} -> {text}"),
                // The assembler refuses jumps to odd addresses; the text is
                // still what the word says.
                Err(e) => panic!("{w:#010x} -> {text}: {e}"),
            }
        }
        assert!(real > 80_000, "{real}");
    }
}
