//! A two-pass RV32IM assembler.
//!
//! ```
//! let p = rvasm::assemble("start: addi a0, zero, 5\n j start", 0).unwrap();
//! assert_eq!(p.words, vec![0x0050_0513, 0xFFDF_F06F]);
//! assert_eq!(p.symbols["start"], 0);
//! ```
//!
//! Supported: all of RV32I and M, the CSR instructions, `ecall`, `ebreak`,
//! `mret`, `wfi`, `fence`, the usual pseudo-instructions (`li`, `la`, `mv`,
//! `not`, `neg`, `nop`, `j`, `jr`, `ret`, `call`, `beqz`, `bnez`, `bgt`,
//! `ble`, `bgtu`, `bleu`, `seqz`, `snez`, `csrr`, `csrw`, `csrs`, `csrc`,
//! `csrwi`, `csrsi`, `csrci`),
//! labels, `.equ`, `.word`, `.byte`, `.string`, `.zero`, `.align`, `.org`,
//! and expressions of the form `term (+|-) term` with `%hi()` and `%lo()`.
//!
//! The result keeps a line map: for every emitted word, the source line it
//! came from. That map is the first link of the source-to-instruction chain.

pub mod dis;
pub mod enc;

use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    /// Address of the first word.
    pub base: u32,
    pub words: Vec<u32>,
    pub symbols: HashMap<String, u32>,
    /// Source line (1-based) of each word.
    pub lines: Vec<u32>,
}

impl Program {
    pub fn addr(&self, symbol: &str) -> u32 {
        *self.symbols.get(symbol).unwrap_or_else(|| panic!("no symbol '{symbol}'"))
    }

    /// Source line of the word at `addr`, if it is inside the program.
    pub fn line_of(&self, addr: u32) -> Option<u32> {
        let i = addr.checked_sub(self.base)? / 4;
        self.lines.get(i as usize).copied()
    }

    pub fn end(&self) -> u32 {
        self.base + 4 * self.words.len() as u32
    }
}

const ABI: [&str; 32] = [
    "zero", "ra", "sp", "gp", "tp", "t0", "t1", "t2", "s0", "s1", "a0", "a1", "a2", "a3", "a4", "a5",
    "a6", "a7", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9", "s10", "s11", "t3", "t4", "t5", "t6",
];

pub fn reg_number(name: &str) -> Option<u32> {
    if let Some(i) = ABI.iter().position(|n| *n == name) {
        return Some(i as u32);
    }
    if name == "fp" {
        return Some(8);
    }
    let n = name.strip_prefix('x')?.parse::<u32>().ok()?;
    (n < 32).then_some(n)
}

pub fn reg_name(n: u32) -> &'static str {
    ABI[n as usize]
}

const CSRS: &[(&str, u32)] = &[
    ("mstatus", 0x300),
    ("misa", 0x301),
    ("mie", 0x304),
    ("mtvec", 0x305),
    ("mstatush", 0x310),
    ("mscratch", 0x340),
    ("mepc", 0x341),
    ("mcause", 0x342),
    ("mtval", 0x343),
    ("mip", 0x344),
    ("pmpcfg0", 0x3A0),
    ("pmpaddr0", 0x3B0),
    ("pmpaddr1", 0x3B1),
    ("pmpaddr2", 0x3B2),
    ("pmpaddr3", 0x3B3),
    ("mtag", 0x7C0),
    ("mcycle", 0xB00),
    ("minstret", 0xB02),
    ("mcycleh", 0xB80),
    ("minstreth", 0xB82),
    ("mvendorid", 0xF11),
    ("marchid", 0xF12),
    ("mimpid", 0xF13),
    ("mhartid", 0xF14),
];

pub fn csr_number(name: &str) -> Option<u32> {
    CSRS.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
}

struct Item<'a> {
    line: u32,
    addr: u32,
    /// Size in words, fixed in the first pass.
    size: u32,
    mnemonic: &'a str,
    args: Vec<&'a str>,
}

struct Asm {
    symbols: HashMap<String, u32>,
}

fn split_args(s: &str) -> Vec<&str> {
    let s = s.trim();
    if s.is_empty() {
        return Vec::new();
    }
    // Commas inside quotes or parentheses do not split.
    let mut out = Vec::new();
    let mut depth = 0;
    let mut quote = false;
    let mut start = 0;
    for (i, c) in s.char_indices() {
        match c {
            '"' => quote = !quote,
            '(' if !quote => depth += 1,
            ')' if !quote => depth -= 1,
            ',' if !quote && depth == 0 => {
                out.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(s[start..].trim());
    out
}

fn strip_comment(line: &str) -> &str {
    let mut quote = false;
    let b = line.as_bytes();
    for i in 0..b.len() {
        match b[i] {
            b'"' => quote = !quote,
            b'#' if !quote => return &line[..i],
            b'/' if !quote && b.get(i + 1) == Some(&b'/') => return &line[..i],
            _ => {}
        }
    }
    line
}

fn parse_number(s: &str) -> Option<i64> {
    let s = s.trim();
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r.trim()),
        None => (false, s),
    };
    let s = s.replace('_', "");
    let v = if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else if let Some(b) = s.strip_prefix("0b") {
        i64::from_str_radix(b, 2).ok()?
    } else if s.len() == 3 && s.starts_with('\'') && s.ends_with('\'') {
        s.as_bytes()[1] as i64
    } else if !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) {
        s.parse::<i64>().ok()?
    } else {
        return None;
    };
    Some(if neg { -v } else { v })
}

impl Asm {
    /// Evaluate an expression. `None` means it uses a symbol not defined yet.
    fn eval(&self, s: &str, here: u32) -> Result<Option<i64>, String> {
        let s = s.trim();
        for (prefix, hi) in [("%hi(", true), ("%lo(", false)] {
            if let Some(inner) = s.strip_prefix(prefix).and_then(|r| r.strip_suffix(')')) {
                let Some(v) = self.eval(inner, here)? else { return Ok(None) };
                let v = v as u32;
                return Ok(Some(if hi {
                    (v.wrapping_add(0x800) >> 12) as i64
                } else {
                    let lo = (v & 0xFFF) as i64;
                    if lo >= 0x800 {
                        lo - 0x1000
                    } else {
                        lo
                    }
                }));
            }
        }
        // Split on top-level + and - (a leading sign belongs to the first term).
        let mut total: i64 = 0;
        let mut sign = 1i64;
        let mut start = 0;
        let bytes = s.as_bytes();
        let mut i = 0;
        while i <= bytes.len() {
            let at_end = i == bytes.len();
            let is_op = !at_end && (bytes[i] == b'+' || bytes[i] == b'-') && i > start;
            if at_end || is_op {
                let term = s[start..i].trim();
                if term.is_empty() {
                    return Err(format!("bad expression '{s}'"));
                }
                let v = if let Some(n) = parse_number(term) {
                    n
                } else if term == "." {
                    here as i64
                } else if let Some(v) = self.symbols.get(term) {
                    *v as i64
                } else if term.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'.')
                    && !term.as_bytes()[0].is_ascii_digit()
                {
                    return Ok(None);
                } else {
                    return Err(format!("bad term '{term}' in '{s}'"));
                };
                total += sign * v;
                if !at_end {
                    sign = if bytes[i] == b'+' { 1 } else { -1 };
                }
                start = i + 1;
            }
            i += 1;
        }
        Ok(Some(total))
    }

    fn value(&self, s: &str, here: u32) -> Result<i64, String> {
        self.eval(s, here)?.ok_or_else(|| format!("undefined symbol in '{s}'"))
    }
}

fn need_reg(s: &str) -> Result<u32, String> {
    reg_number(s).ok_or_else(|| format!("'{s}' is not a register"))
}

/// Split `offset(reg)` into its parts. A bare `(reg)` has offset zero.
fn mem_operand(s: &str) -> Result<(&str, u32), String> {
    let open = s.rfind('(').ok_or_else(|| format!("expected offset(register), got '{s}'"))?;
    let inner = s[open + 1..].strip_suffix(')').ok_or_else(|| format!("missing ')' in '{s}'"))?;
    let off = s[..open].trim();
    Ok((if off.is_empty() { "0" } else { off }, need_reg(inner.trim())?))
}

/// Number of words an item occupies. Must not depend on symbol values that
/// are still unknown, so `li` with a symbol and `la` always take two.
fn size_of(asm: &Asm, it: &Item) -> Result<u32, String> {
    Ok(match it.mnemonic {
        "li" => {
            if it.args.len() != 2 {
                return Err("li needs a register and a value".into());
            }
            match asm.eval(it.args[1], it.addr)? {
                // 0xFFFFFFFF is -1: judge the value as the 32-bit pattern it is.
                Some(v) if (-2048..2048).contains(&(v as u32 as i32)) => 1,
                _ => 2,
            }
        }
        "la" => 2,
        _ => 1,
    })
}

fn pack_bytes(bytes: &[u8]) -> Vec<u32> {
    bytes
        .chunks(4)
        .map(|c| {
            let mut w = [0u8; 4];
            w[..c.len()].copy_from_slice(c);
            u32::from_le_bytes(w)
        })
        .collect()
}

fn encode(asm: &Asm, it: &Item) -> Result<Vec<u32>, String> {
    use enc::*;
    let a = &it.args;
    let argc = |n: usize| -> Result<(), String> {
        if a.len() == n {
            Ok(())
        } else {
            Err(format!("'{}' takes {} operand(s), got {}", it.mnemonic, n, a.len()))
        }
    };
    let val = |s: &str| asm.value(s, it.addr);
    let imm = |s: &str| -> Result<i32, String> {
        let v = val(s)?;
        if !(-(1i64 << 31)..(1i64 << 32)).contains(&v) {
            return Err(format!("value {v} does not fit in 32 bits"));
        }
        Ok(v as i32)
    };
    let imm12 = |s: &str| -> Result<i32, String> {
        let v = val(s)?;
        if !(-2048..2048).contains(&v) {
            return Err(format!("immediate {v} does not fit in 12 bits"));
        }
        Ok(v as i32)
    };
    let rel = |s: &str, bits: u32| -> Result<i32, String> {
        let off = val(s)? - it.addr as i64;
        let lim = 1i64 << (bits - 1);
        if off & 1 != 0 || !(-lim..lim).contains(&off) {
            return Err(format!("target '{s}' is out of range or odd (offset {off})"));
        }
        Ok(off as i32)
    };
    let csr_of = |s: &str| -> Result<u32, String> {
        match csr_number(s) {
            Some(n) => Ok(n),
            None => {
                let v = val(s)?;
                if (0..4096).contains(&v) {
                    Ok(v as u32)
                } else {
                    Err(format!("'{s}' is not a CSR"))
                }
            }
        }
    };

    const OPS: &[(&str, u32, u32)] = &[
        ("add", 0, 0x00),
        ("sub", 0, 0x20),
        ("sll", 1, 0x00),
        ("slt", 2, 0x00),
        ("sltu", 3, 0x00),
        ("xor", 4, 0x00),
        ("srl", 5, 0x00),
        ("sra", 5, 0x20),
        ("or", 6, 0x00),
        ("and", 7, 0x00),
        ("mul", 0, 0x01),
        ("mulh", 1, 0x01),
        ("mulhsu", 2, 0x01),
        ("mulhu", 3, 0x01),
        ("div", 4, 0x01),
        ("divu", 5, 0x01),
        ("rem", 6, 0x01),
        ("remu", 7, 0x01),
    ];
    const OP_IMMS: &[(&str, u32)] =
        &[("addi", 0), ("slti", 2), ("sltiu", 3), ("xori", 4), ("ori", 6), ("andi", 7)];
    const SHIFTS: &[(&str, u32, u32)] = &[("slli", 1, 0x00), ("srli", 5, 0x00), ("srai", 5, 0x20)];
    const LOADS: &[(&str, u32)] = &[("lb", 0), ("lh", 1), ("lw", 2), ("lbu", 4), ("lhu", 5)];
    const STORES: &[(&str, u32)] = &[("sb", 0), ("sh", 1), ("sw", 2)];
    const BRANCHES: &[(&str, u32, bool)] = &[
        ("beq", 0, false),
        ("bne", 1, false),
        ("blt", 4, false),
        ("bge", 5, false),
        ("bltu", 6, false),
        ("bgeu", 7, false),
        ("bgt", 4, true),
        ("ble", 5, true),
        ("bgtu", 6, true),
        ("bleu", 7, true),
    ];
    const CSR_OPS: &[(&str, u32)] =
        &[("csrrw", 1), ("csrrs", 2), ("csrrc", 3), ("csrrwi", 5), ("csrrsi", 6), ("csrrci", 7)];

    let m = it.mnemonic;
    if let Some(&(_, f3, f7)) = OPS.iter().find(|o| o.0 == m) {
        argc(3)?;
        return Ok(vec![r_type(0x33, f3, f7, need_reg(a[0])?, need_reg(a[1])?, need_reg(a[2])?)]);
    }
    if let Some(&(_, f3)) = OP_IMMS.iter().find(|o| o.0 == m) {
        argc(3)?;
        return Ok(vec![i_type(0x13, f3, need_reg(a[0])?, need_reg(a[1])?, imm12(a[2])?)]);
    }
    if let Some(&(_, f3, f7)) = SHIFTS.iter().find(|o| o.0 == m) {
        argc(3)?;
        let sh = val(a[2])?;
        if !(0..32).contains(&sh) {
            return Err(format!("shift amount {sh} is outside 0..31"));
        }
        return Ok(vec![r_type(0x13, f3, f7, need_reg(a[0])?, need_reg(a[1])?, sh as u32)]);
    }
    if let Some(&(_, f3)) = LOADS.iter().find(|o| o.0 == m) {
        argc(2)?;
        let (off, base) = mem_operand(a[1])?;
        return Ok(vec![i_type(0x03, f3, need_reg(a[0])?, base, imm12(off)?)]);
    }
    if let Some(&(_, f3)) = STORES.iter().find(|o| o.0 == m) {
        argc(2)?;
        let (off, base) = mem_operand(a[1])?;
        return Ok(vec![s_type(0x23, f3, base, need_reg(a[0])?, imm12(off)?)]);
    }
    if let Some(&(_, f3, swap)) = BRANCHES.iter().find(|o| o.0 == m) {
        argc(3)?;
        let (x, y) = (need_reg(a[0])?, need_reg(a[1])?);
        let (x, y) = if swap { (y, x) } else { (x, y) };
        return Ok(vec![b_type(f3, x, y, rel(a[2], 13)?)]);
    }
    if let Some(&(_, f3)) = CSR_OPS.iter().find(|o| o.0 == m) {
        argc(3)?;
        let src = if f3 >= 5 {
            let v = val(a[2])?;
            if !(0..32).contains(&v) {
                return Err(format!("CSR immediate {v} is outside 0..31"));
            }
            v as u32
        } else {
            need_reg(a[2])?
        };
        return Ok(vec![csr(f3, need_reg(a[0])?, csr_of(a[1])?, src)]);
    }
    Ok(match m {
        "lui" | "auipc" => {
            argc(2)?;
            let v = val(a[1])?;
            if !(0..1 << 20).contains(&v) {
                return Err(format!("upper immediate {v:#x} does not fit in 20 bits"));
            }
            vec![u_type(if m == "lui" { 0x37 } else { 0x17 }, need_reg(a[0])?, v as u32)]
        }
        "jal" => match a.len() {
            1 => vec![jal(1, rel(a[0], 21)?)],
            2 => vec![jal(need_reg(a[0])?, rel(a[1], 21)?)],
            _ => return Err("jal takes a target, or a register and a target".into()),
        },
        "jalr" => match a.len() {
            1 => vec![jalr(1, need_reg(a[0])?, 0)],
            2 => {
                let (off, base) = mem_operand(a[1])?;
                vec![jalr(need_reg(a[0])?, base, imm12(off)?)]
            }
            3 => vec![jalr(need_reg(a[0])?, need_reg(a[1])?, imm12(a[2])?)],
            _ => return Err("bad jalr operands".into()),
        },
        "j" => {
            argc(1)?;
            vec![jal(0, rel(a[0], 21)?)]
        }
        "call" => {
            argc(1)?;
            vec![jal(1, rel(a[0], 21)?)]
        }
        "jr" => {
            argc(1)?;
            vec![jalr(0, need_reg(a[0])?, 0)]
        }
        "ret" => {
            argc(0)?;
            vec![jalr(0, 1, 0)]
        }
        "nop" => {
            argc(0)?;
            vec![NOP]
        }
        "mv" => {
            argc(2)?;
            vec![addi(need_reg(a[0])?, need_reg(a[1])?, 0)]
        }
        "not" => {
            argc(2)?;
            vec![i_type(0x13, 4, need_reg(a[0])?, need_reg(a[1])?, -1)]
        }
        "neg" => {
            argc(2)?;
            vec![r_type(0x33, 0, 0x20, need_reg(a[0])?, 0, need_reg(a[1])?)]
        }
        "seqz" => {
            argc(2)?;
            vec![i_type(0x13, 3, need_reg(a[0])?, need_reg(a[1])?, 1)]
        }
        "snez" => {
            argc(2)?;
            vec![r_type(0x33, 3, 0, need_reg(a[0])?, 0, need_reg(a[1])?)]
        }
        "beqz" | "bnez" => {
            argc(2)?;
            vec![b_type(if m == "beqz" { 0 } else { 1 }, need_reg(a[0])?, 0, rel(a[1], 13)?)]
        }
        "li" => {
            argc(2)?;
            let rd = need_reg(a[0])?;
            let v = imm(a[1])?;
            if it.size == 1 {
                vec![addi(rd, 0, v)]
            } else {
                li32(rd, v as u32).to_vec()
            }
        }
        "la" => {
            argc(2)?;
            li32(need_reg(a[0])?, imm(a[1])? as u32).to_vec()
        }
        "csrr" => {
            argc(2)?;
            vec![csr(2, need_reg(a[0])?, csr_of(a[1])?, 0)]
        }
        "csrw" | "csrs" | "csrc" => {
            argc(2)?;
            let f3 = match m {
                "csrw" => 1,
                "csrs" => 2,
                _ => 3,
            };
            vec![csr(f3, 0, csr_of(a[0])?, need_reg(a[1])?)]
        }
        "csrwi" | "csrsi" | "csrci" => {
            argc(2)?;
            let f3 = match m {
                "csrwi" => 5,
                "csrsi" => 6,
                _ => 7,
            };
            let v = val(a[1])?;
            if !(0..32).contains(&v) {
                return Err(format!("CSR immediate {v} is outside 0..31"));
            }
            vec![csr(f3, 0, csr_of(a[0])?, v as u32)]
        }
        "ecall" => vec![ECALL],
        "ebreak" => vec![EBREAK],
        "mret" => vec![MRET],
        "wfi" => vec![WFI],
        "fence" => vec![FENCE],
        "fence.i" => vec![FENCE_I],
        ".word" => {
            let mut v = Vec::new();
            for x in a {
                v.push(imm(x)? as u32);
            }
            v
        }
        other => return Err(format!("unknown instruction '{other}'")),
    })
}

/// Words of a data directive whose size depends only on its text.
fn data_words(it: &Item, asm: &Asm) -> Result<Option<Vec<u32>>, String> {
    Ok(Some(match it.mnemonic {
        ".byte" => {
            let mut bytes = Vec::new();
            for x in &it.args {
                let v = asm.value(x, it.addr)?;
                if !(-128..256).contains(&v) {
                    return Err(format!("byte value {v} is out of range"));
                }
                bytes.push(v as u8);
            }
            pack_bytes(&bytes)
        }
        ".string" | ".asciz" | ".ascii" => {
            let s = it.args.first().ok_or("missing string")?;
            let inner = s.strip_prefix('"').and_then(|r| r.strip_suffix('"')).ok_or("expected a quoted string")?;
            let mut bytes = Vec::new();
            let mut chars = inner.chars();
            while let Some(c) = chars.next() {
                if c == '\\' {
                    match chars.next() {
                        Some('n') => bytes.push(b'\n'),
                        Some('r') => bytes.push(b'\r'),
                        Some('t') => bytes.push(b'\t'),
                        Some('0') => bytes.push(0),
                        Some('\\') => bytes.push(b'\\'),
                        Some('"') => bytes.push(b'"'),
                        other => return Err(format!("bad escape {other:?}")),
                    }
                } else {
                    let mut buf = [0u8; 4];
                    bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                }
            }
            if it.mnemonic != ".ascii" {
                bytes.push(0);
            }
            pack_bytes(&bytes)
        }
        ".zero" | ".space" => {
            let n = asm.value(it.args.first().ok_or("missing size")?, it.addr)?;
            if n < 0 || n % 4 != 0 {
                return Err(format!("size {n} must be a non-negative multiple of 4"));
            }
            vec![0; (n / 4) as usize]
        }
        _ => return Ok(None),
    }))
}

/// Assemble `source` to be loaded at `base`.
pub fn assemble(source: &str, base: u32) -> Result<Program, String> {
    assert!(base % 4 == 0, "base address must be word aligned");
    let mut asm = Asm { symbols: HashMap::new() };
    let mut items: Vec<Item> = Vec::new();
    let mut addr = base;

    // Pass 1: labels, sizes, addresses.
    for (ln, raw) in source.lines().enumerate() {
        let line = ln as u32 + 1;
        let err = |e: String| format!("line {line}: {e}");
        let mut text = strip_comment(raw).trim();
        // Any number of leading labels.
        loop {
            let Some(colon) = text.find(':') else { break };
            let name = text[..colon].trim();
            let is_label = !name.is_empty()
                && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'.')
                && !name.as_bytes()[0].is_ascii_digit();
            if !is_label {
                break;
            }
            if asm.symbols.insert(name.to_string(), addr).is_some() {
                return Err(err(format!("symbol '{name}' defined twice")));
            }
            text = text[colon + 1..].trim();
        }
        if text.is_empty() {
            continue;
        }
        let (mnemonic, rest) = match text.find(char::is_whitespace) {
            Some(i) => (&text[..i], &text[i..]),
            None => (text, ""),
        };
        let args = split_args(rest);
        match mnemonic {
            ".equ" | ".set" => {
                if args.len() != 2 {
                    return Err(err(".equ needs a name and a value".into()));
                }
                let v = asm.value(args[1], addr).map_err(&err)?;
                if asm.symbols.insert(args[0].to_string(), v as u32).is_some() {
                    return Err(err(format!("symbol '{}' defined twice", args[0])));
                }
                continue;
            }
            ".align" => {
                let n = asm.value(args.first().copied().unwrap_or("2"), addr).map_err(&err)?;
                if !(2..=16).contains(&n) {
                    return Err(err(format!(".align {n}: use 2 to 16 (a power of two in bytes)")));
                }
                let step = 1u32 << n;
                let target = (addr + step - 1) & !(step - 1);
                if target > addr {
                    items.push(Item { line, addr, size: (target - addr) / 4, mnemonic: ".pad", args: vec![] });
                    addr = target;
                }
                continue;
            }
            ".org" => {
                let v = asm.value(args.first().copied().unwrap_or(""), addr).map_err(&err)? as u32;
                if v < addr || v % 4 != 0 {
                    return Err(err(format!(".org {v:#x} is behind the current address {addr:#x} or unaligned")));
                }
                if v > addr {
                    items.push(Item { line, addr, size: (v - addr) / 4, mnemonic: ".pad", args: vec![] });
                    addr = v;
                }
                continue;
            }
            ".text" | ".data" | ".globl" | ".global" | ".section" => continue,
            _ => {}
        }
        let mut it = Item { line, addr, size: 0, mnemonic, args };
        let words = match data_words(&it, &asm) {
            Ok(Some(w)) => w.len() as u32,
            Ok(None) if mnemonic == ".word" => it.args.len() as u32,
            Ok(None) => size_of(&asm, &it).map_err(&err)?,
            // Data whose values use later symbols: size comes from the text alone.
            Err(_) if mnemonic == ".byte" => (it.args.len() as u32 + 3) / 4,
            Err(e) => return Err(err(e)),
        };
        it.size = words;
        addr += 4 * words;
        items.push(it);
    }

    // Pass 2: encode.
    let mut words: Vec<u32> = Vec::new();
    let mut lines: Vec<u32> = Vec::new();
    for it in items.iter() {
        let err = |e: String| format!("line {}: {e}", it.line);
        let here = base + 4 * words.len() as u32;
        debug_assert_eq!(here, it.addr);
        let emitted = if it.mnemonic == ".pad" {
            vec![0; it.size as usize]
        } else if let Some(w) = data_words(it, &asm).map_err(&err)? {
            w
        } else {
            // A panic inside an encoder is an out-of-range operand.
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| encode(&asm, it)));
            match r {
                Ok(v) => v.map_err(&err)?,
                Err(p) => {
                    let msg = p
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                        .unwrap_or_else(|| "operand out of range".into());
                    return Err(err(msg));
                }
            }
        };
        if emitted.len() as u32 != it.size {
            return Err(err(format!("'{}' changed size between passes", it.mnemonic)));
        }
        for w in emitted {
            words.push(w);
            lines.push(it.line);
        }
    }
    Ok(Program { base, words, symbols: asm.symbols, lines })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(src: &str) -> u32 {
        let p = assemble(src, 0).unwrap_or_else(|e| panic!("{src}: {e}"));
        assert_eq!(p.words.len(), 1, "{src}");
        p.words[0]
    }

    /// Encodings checked by hand against the instruction formats in the
    /// RISC-V unprivileged specification.
    #[test]
    fn known_encodings() {
        assert_eq!(one("addi x1, x0, 1"), 0x0010_0093);
        assert_eq!(one("add x3, x1, x2"), 0x0020_81B3);
        assert_eq!(one("sub x3, x1, x2"), 0x4020_81B3);
        assert_eq!(one("lui x5, 0x12345"), 0x1234_52B7);
        assert_eq!(one("auipc x1, 0"), 0x0000_0097);
        assert_eq!(one("jal x1, 8"), 0x0080_00EF);
        assert_eq!(one("beq x1, x2, 8"), 0x0020_8463);
        assert_eq!(one("x: bne x1, x0, x-4"), 0xFE00_9EE3);
        assert_eq!(one("sw x2, 4(x1)"), 0x0020_A223);
        assert_eq!(one("lw x3, 4(x1)"), 0x0040_A183);
        assert_eq!(one("lbu x3, -1(x1)"), 0xFFF0_C183);
        assert_eq!(one("mul x3, x1, x2"), 0x0220_81B3);
        assert_eq!(one("divu x3, x1, x2"), 0x0220_D1B3);
        assert_eq!(one("srai x1, x1, 3"), 0x4030_D093);
        assert_eq!(one("slli x1, x1, 31"), 0x01F0_9093);
        assert_eq!(one("ret"), 0x0000_8067);
        assert_eq!(one("ecall"), 0x0000_0073);
        assert_eq!(one("ebreak"), 0x0010_0073);
        assert_eq!(one("mret"), 0x3020_0073);
        assert_eq!(one("wfi"), 0x1050_0073);
        assert_eq!(one("csrrw x1, mstatus, x2"), 0x3001_10F3);
        assert_eq!(one("csrr t0, mcause"), 0x3420_22F3);
        assert_eq!(one("csrrsi x0, mstatus, 8"), 0x3004_6073);
        assert_eq!(one("csrsi mstatus, 8"), 0x3004_6073);
        assert_eq!(one("nop"), 0x0000_0013);
        assert_eq!(one("mv a0, a1"), 0x0005_8513);
    }

    #[test]
    fn abi_names() {
        assert_eq!(reg_number("zero"), Some(0));
        assert_eq!(reg_number("sp"), Some(2));
        assert_eq!(reg_number("fp"), Some(8));
        assert_eq!(reg_number("a0"), Some(10));
        assert_eq!(reg_number("t6"), Some(31));
        assert_eq!(reg_number("x32"), None);
        for i in 0..32 {
            assert_eq!(reg_number(reg_name(i)), Some(i));
        }
    }

    #[test]
    fn li_picks_the_short_form_and_rounds_the_upper_part() {
        assert_eq!(assemble("li a0, 5", 0).unwrap().words, vec![0x0050_0513]);
        assert_eq!(assemble("li a0, -1", 0).unwrap().words, vec![0xFFF0_0513]);
        // 0x12345FFF: the low 12 bits are negative as an addi immediate.
        let p = assemble("li a0, 0x12345FFF", 0).unwrap();
        assert_eq!(p.words, vec![enc::lui(10, 0x12346), enc::addi(10, 10, -1)]);
        let p = assemble("li a0, 0xFFFFFFFF", 0).unwrap();
        assert_eq!(p.words.len(), 1, "all ones is -1");
        let p = assemble("li a0, 0x80000000", 0).unwrap();
        assert_eq!(p.words, vec![enc::lui(10, 0x80000), enc::addi(10, 10, 0)]);
    }

    #[test]
    fn labels_forward_and_backward_with_a_line_map() {
        let src = "
            .equ COUNT, 3
            start:
                li   t0, COUNT        # line 4
            loop:
                addi t0, t0, -1
                bnez t0, loop
                la   a0, data         # two words
                lw   a1, 4(a0)
                j    done
                nop
            done:
                ebreak
            data:
                .word 0x11111111, done, data + 4
                .byte 1, 2, 3, 4, 5
                .string \"ok\"
        ";
        let p = assemble(src, 0x8000_0000).unwrap();
        assert_eq!(p.addr("start"), 0x8000_0000);
        assert_eq!(p.addr("loop"), 0x8000_0004);
        let done = p.addr("done");
        let data = p.addr("data");
        assert_eq!(done, 0x8000_0020);
        assert_eq!(data, 0x8000_0024);
        let at = |a: u32| p.words[((a - p.base) / 4) as usize];
        assert_eq!(at(data), 0x1111_1111);
        assert_eq!(at(data + 4), done);
        assert_eq!(at(data + 8), data + 4);
        assert_eq!(at(data + 12), 0x0403_0201);
        assert_eq!(at(data + 16), 5);
        assert_eq!(at(data + 20), u32::from_le_bytes(*b"ok\0\0"));
        assert_eq!(p.line_of(0x8000_0000), Some(4));
        assert_eq!(p.line_of(0x8000_000C), p.line_of(0x8000_0010), "both words of la share a line");
        assert_eq!(p.line_of(p.end()), None);
        // bnez t0, loop is a backward branch of -4.
        assert_eq!(at(0x8000_0008), enc::b_type(1, 5, 0, -4));
    }

    #[test]
    fn align_org_and_zero() {
        let p = assemble("nop\n.align 4\nx: nop\n.org 0x40\ny: .zero 8\nz: nop", 0).unwrap();
        assert_eq!(p.addr("x"), 16);
        assert_eq!(p.addr("y"), 0x40);
        assert_eq!(p.addr("z"), 0x48);
        assert_eq!(p.words.len(), 0x4C / 4);
        assert_eq!(p.words[1], 0, "padding is zero");
    }

    #[test]
    fn errors_name_the_line() {
        let cases = [
            ("nop\nfoo x1, x2", "line 2: unknown instruction"),
            ("addi x1, x0, 5000", "line 1: immediate 5000 does not fit"),
            ("addi x1, x0", "takes 3 operand"),
            ("lw x1, 4(q9)", "not a register"),
            ("j nowhere", "undefined symbol"),
            ("a: nop\na: nop", "defined twice"),
            ("slli x1, x1, 32", "outside 0..31"),
            ("beq x1, x2, 3", "odd"),
            (".zero 3", "multiple of 4"),
            ("csrr t0, nosuchcsr", "undefined symbol"),
        ];
        for (src, want) in cases {
            let e = assemble(src, 0).unwrap_err();
            assert!(e.contains(want), "for `{src}` wanted '{want}' in '{e}'");
        }
    }

    #[test]
    fn hi_lo_recombine() {
        for v in [0u32, 1, 0x7FF, 0x800, 0xFFF, 0x1000, 0x1234_5FFF, 0x8000_0800, 0xFFFF_FFFF] {
            let p = assemble(&format!("lui a0, %hi({v})\naddi a0, a0, %lo({v})"), 0).unwrap();
            let hi = p.words[0] >> 12;
            let lo = (p.words[1] as i32) >> 20;
            assert_eq!((hi << 12).wrapping_add(lo as u32), v, "value {v:#x}");
        }
    }
}
