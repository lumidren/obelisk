//! `basalt`: the OBELISK systems language and its compiler.
//!
//! A small, statically typed language with no undefined behaviour: every
//! program has exactly one meaning. Arithmetic wraps, every array index is
//! checked, division by zero traps, every variable starts at zero, and a
//! view of an array cannot outlive the array.
//!
//! ```text
//! const N: u32 = 8;
//! var table: [u32; 8];
//!
//! fn fill(t: &mut [u32]) {
//!     var i: u32 = 0;
//!     while i < len(t) { t[i] = i * i; i = i + 1; }
//! }
//!
//! fn main() -> u32 {
//!     fill(table);
//!     trace(table[N - 1]);
//!     return 0;
//! }
//! ```
//!
//! [`st`] is a second front end: a subset of IEC 61131-3 Structured Text,
//! lowered onto the same tree, so control programs share the checker, the
//! code generator and the source map.
//!
//! [`compile`] runs the whole chain: parse ([`parse`]), type check
//! ([`check`]), generate assembly ([`gen`]), assemble (`rvasm`). The result
//! carries the assembly text and a source map from every instruction address
//! to the source line and column it was generated for.

pub mod ast;
pub mod check;
pub mod gen;
pub mod parse;
pub mod st;

use ast::{Pos, Type};
pub use check::Level;

#[derive(Clone, Debug)]
pub struct Options {
    /// Address the code is linked at.
    pub base: u32,
    /// Address of the first global in RAM.
    pub data_base: u32,
    /// Initial stack pointer.
    pub stack_top: u32,
    /// Emit array bounds checks. Switched off only for the baseline build.
    pub bounds_checks: bool,
    /// Whether kernel calls, CSRs and raw memory can be reached.
    pub level: Level,
    /// Assembly added after the compiled functions: the bodies of `extern fn`s.
    pub asm: String,
}

impl Default for Options {
    fn default() -> Options {
        Options { base: 0, data_base: 0x8000_0000, stack_top: 0x8002_0000, bounds_checks: true, level: Level::Plain, asm: String::new() }
    }
}

/// One entry of the source map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapEntry {
    pub addr: u32,
    pub line: u32,
    pub col: u32,
}

#[derive(Clone, Debug)]
pub struct Global {
    pub name: String,
    pub addr: u32,
    pub ty: Type,
}

pub struct Compiled {
    /// The generated assembly.
    pub asm: String,
    /// The linked image: code, then the initial values of the globals.
    pub program: rvasm::Program,
    /// Source position of every instruction that came from a statement.
    pub map: Vec<MapEntry>,
    pub globals: Vec<Global>,
    /// Number of instruction and data words.
    pub words: usize,
}

impl Compiled {
    /// Source line of the instruction at `addr`, if it came from a statement.
    pub fn line_of(&self, addr: u32) -> Option<u32> {
        self.map.binary_search_by_key(&addr, |m| m.addr).ok().map(|i| self.map[i].line)
    }

    pub fn global(&self, name: &str) -> Option<&Global> {
        self.globals.iter().find(|g| g.name == name)
    }
}

/// Compile a Basalt program to a bare-metal image.
///
/// The image starts with a small entry stub: set the stack pointer, copy the
/// initial values of the globals to RAM, call `main`, write its result to the
/// HALT register.
pub fn compile(src: &str, opt: &Options) -> Result<Compiled, String> {
    let ast = parse::parse(src)?;
    compile_program(&ast, opt)
}

/// Compile a program made of several files. The source map refers to `src`
/// only; code from `libs` has no source positions.
pub fn compile_with(src: &str, libs: &[&str], opt: &Options) -> Result<Compiled, String> {
    let mut ast = ast::Program::default();
    add_libs(&mut ast, libs)?;
    ast.items.extend(parse::parse(src)?.items);
    compile_program(&ast, opt)
}

/// Compile a Structured Text program with a runtime written in Basalt. The
/// runtime supplies `main` and calls `scan()`; see [`st::lower`] for the
/// globals it shares with the control program.
pub fn compile_st_with(src: &str, dt_ms: u32, libs: &[&str], opt: &Options) -> Result<Compiled, String> {
    let mut ast = st::lower(src, dt_ms)?.program;
    add_libs(&mut ast, libs)?;
    compile_program(&ast, opt)
}

fn add_libs(ast: &mut ast::Program, libs: &[&str]) -> Result<(), String> {
    for (i, lib) in libs.iter().enumerate() {
        let mut unit = parse::parse(lib).map_err(|e| format!("library {i}: {e}"))?;
        st::strip_positions(&mut unit.items);
        ast.items.extend(unit.items);
    }
    Ok(())
}

/// Compile a Structured Text control program with a small test runtime:
/// `main` runs `scans` scans and traces the first two words of the output
/// image after each. The scan period seen by timers is `dt_ms`.
///
/// The source map of the result refers to lines of the Structured Text.
pub fn compile_st(src: &str, dt_ms: u32, scans: u32, opt: &Options) -> Result<Compiled, String> {
    let runtime = format!(
        "fn main() -> u32 {{ var n: u32 = 0; while n < {scans} {{ scan(); trace(__out[0]); trace(__out[1]); n = n + 1; }} return 0; }}"
    );
    compile_st_with(src, dt_ms, &[&runtime], opt)
}

/// Compile an already parsed program.
pub fn compile_program(ast: &ast::Program, opt: &Options) -> Result<Compiled, String> {
    let typed = check::check(ast, opt.level)?;
    let Some(main) = typed.funcs.iter().find(|f| f.name == "main") else {
        return Err("the program has no 'main' function".into());
    };
    if !main.params.is_empty() || !(main.ret == Type::U32 || main.ret == Type::Unit) {
        return Err("'main' takes no parameters and returns u32 or nothing".into());
    }

    // Lay the globals out in RAM.
    let mut globals = Vec::new();
    let mut addr = opt.data_base;
    for g in &typed.globals {
        globals.push(Global { name: g.name.clone(), addr, ty: g.ty.clone() });
        let bytes = if g.ty.is_scalar() { 4 } else { g.ty.size() };
        addr += (bytes + 3) & !3;
    }
    let data_words = (addr - opt.data_base) / 4;

    let mut g = gen::Gen::new(opt.bounds_checks);
    let raw = |g: &mut gen::Gen, text: &str| {
        g.asm.push_str(text);
        g.asm.push('\n');
        g.line_pos.push(Pos::default());
    };
    for gl in &globals {
        raw(&mut g, &format!(".equ g_{}, {}", gl.name, gl.addr));
    }
    for line in [
        "_start:".to_string(),
        format!("    li sp, {}", opt.stack_top),
        "    la a0, __data_load".to_string(),
        format!("    li a1, {}", opt.data_base),
        format!("    li a2, {data_words}"),
        "    beqz a2, .Lstart_main".to_string(),
        ".Lstart_copy:".to_string(),
        "    lw a3, 0(a0)".to_string(),
        "    sw a3, 0(a1)".to_string(),
        "    addi a0, a0, 4".to_string(),
        "    addi a1, a1, 4".to_string(),
        "    addi a2, a2, -1".to_string(),
        "    bnez a2, .Lstart_copy".to_string(),
        ".Lstart_main:".to_string(),
        "    call f_main".to_string(),
        if main.ret == Type::Unit { "    li a0, 0".to_string() } else { "    nop".to_string() },
        format!("    li t0, {}", gen::HALT_ADDR),
        "    sw a0, 0(t0)".to_string(),
        ".Lstart_spin:".to_string(),
        "    j .Lstart_spin".to_string(),
        // A failed run-time check: HALT with kind << 12 | line.
        "__panic:".to_string(),
        "    slli a0, a0, 12".to_string(),
        "    or a0, a0, a1".to_string(),
        format!("    li t0, {}", gen::HALT_ADDR),
        "    sw a0, 0(t0)".to_string(),
        ".Lpanic_spin:".to_string(),
        "    j .Lpanic_spin".to_string(),
    ] {
        raw(&mut g, &line);
    }
    for f in &typed.funcs {
        g.func(f);
    }
    for line in opt.asm.lines() {
        raw(&mut g, line);
    }
    raw(&mut g, "__data_load:");
    // The data image: the same layout as the globals in RAM.
    let mut image = gen::Gen::new(false);
    image.globals(&typed.globals);
    for line in image.asm.lines() {
        // Labels of the image would clash with the .equ symbols: keep only the words.
        if line.trim_start().starts_with(".word") {
            raw(&mut g, line);
        }
    }

    let program = rvasm::assemble(&g.asm, opt.base).map_err(|e| format!("internal error: generated assembly did not assemble: {e}"))?;
    let mut map = Vec::new();
    for (i, &asm_line) in program.lines.iter().enumerate() {
        let pos = g.line_pos[asm_line as usize - 1];
        if pos.line != 0 {
            map.push(MapEntry { addr: opt.base + 4 * i as u32, line: pos.line, col: pos.col });
        }
    }
    Ok(Compiled { words: program.words.len(), asm: g.asm, program, map, globals })
}
