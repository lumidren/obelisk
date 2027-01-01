//! The controller that is being watched, and the maps from addresses back to
//! programs, lines and variables.

use basalt::Compiled;
use cistern::Plant;
use firmware::boot::{self, factory_flash, sign_image, test_signer, FLASH_BYTES};
use firmware::product::{self, COMM_BASE, CONTROL_BASE, GUEST_BASE, REGION, WATER_ST};
use firmware::{build, Image};
use menhir::flash::Flash;
use menhir::Cfg;
use rig::works::Works;
use rig::Rig;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Rom,
    Kernel,
    Control,
    Guest,
    Comm,
}

impl Who {
    pub fn name(self) -> &'static str {
        match self {
            Who::Rom => "boot ROM",
            Who::Kernel => "kernel",
            Who::Control => "control",
            Who::Guest => "diagnostics",
            Who::Comm => "communication",
        }
    }
}

/// Everything needed to build the same controller again.
pub struct Machine {
    pub protected: bool,
    pub image: Image,
    pub rom: Compiled,
    flash: Vec<u8>,
    /// Structured Text type of each variable of the control program.
    pub types: HashMap<String, String>,
    /// The control program this machine runs, as text. The comparison build
    /// runs one without plausibility checks.
    pub source: String,
}

/// A variable, or an element of an array.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub kind: String,
}

impl Machine {
    pub fn new(protected: bool) -> Machine {
        let mut signer = test_signer("microscope");
        let public = signer.public_key();
        let rom = if protected { boot::rom(&public) } else { boot::rom_without_checks(&public) }.expect("the boot ROM compiles");
        let image = build(&product::system(protected, None)).unwrap_or_else(|e| panic!("{e}"));
        let flash = factory_flash(&sign_image(&mut signer, &image, 1, 0), 1, 0);
        let source = if protected { WATER_ST.to_string() } else { product::trusting() };
        Machine { protected, image, rom, flash, types: types_of(&source), source }
    }

    pub fn cfg(&self) -> Cfg {
        if self.protected {
            Cfg::default()
        } else {
            Cfg::default().baseline()
        }
    }

    /// The controller at the moment the power comes on.
    pub fn switch_on(&self, seed: u64) -> Works {
        let mut f = Flash::new(FLASH_BYTES);
        f.mem.copy_from_slice(&self.flash);
        Works::new(Rig::new(&self.cfg(), &self.rom.program.words, f), Plant::new(seed))
    }

    pub fn who(&self, pc: u32) -> Who {
        match pc {
            0..=0xFFFF => Who::Rom,
            _ if pc < CONTROL_BASE => Who::Kernel,
            _ if pc < CONTROL_BASE + 2 * REGION => Who::Control,
            _ if pc < COMM_BASE => Who::Guest,
            _ => Who::Comm,
        }
    }

    fn program(&self, pc: u32) -> (&Compiled, Who) {
        let who = self.who(pc);
        let c = match who {
            Who::Rom => &self.rom,
            Who::Kernel => &self.image.kernel,
            Who::Control => &self.image.tasks[0],
            Who::Guest => &self.image.tasks[1],
            Who::Comm => &self.image.tasks[2],
        };
        (c, who)
    }

    /// The assembly text of the instruction at `pc`, unless the word there is
    /// not what was built (somebody replaced the program).
    pub fn text(&self, pc: u32, word: u32) -> String {
        let (c, _) = self.program(pc);
        let i = (pc.wrapping_sub(c.program.base) / 4) as usize;
        match (c.program.words.get(i), c.program.lines.get(i)) {
            (Some(&w), Some(&line)) if w == word => c.asm.lines().nth(line as usize - 1).unwrap_or("").trim().split(' ').map(in_hex).collect::<Vec<_>>().join(" ").replace("g___", "__").replace("g_", ""),
            _ => rvasm::dis::disassemble(word, pc),
        }
    }

    /// Line of the Structured Text program, for an address in the control task.
    pub fn st_line(&self, pc: u32) -> Option<u32> {
        (self.who(pc) == Who::Control).then(|| self.image.tasks[0].line_of(pc)).flatten()
    }

    /// The variable of the control task at a RAM address.
    pub fn variable(&self, addr: u32) -> Option<Variable> {
        let g = self.image.tasks[0].globals.iter().find(|g| {
            let size = if g.ty.is_scalar() { 4 } else { g.ty.size().max(4) };
            (g.addr..g.addr + size).contains(&addr)
        })?;
        let i = (addr - g.addr) / 4;
        Some(match g.name.as_str() {
            "__in" => Variable { name: format!("input word {i}"), kind: "WORD".into() },
            "__out" => Variable { name: format!("output word {i}"), kind: "WORD".into() },
            n if g.ty.is_scalar() => {
                let shown = n.replace("__", ".");
                Variable { kind: self.types.get(n).cloned().unwrap_or_else(|| field_type(n).into()), name: shown }
            }
            n => Variable { name: format!("{n}[{i}]"), kind: "WORD".into() },
        })
    }

    pub fn address(&self, name: &str) -> Option<u32> {
        self.image.tasks[0].global(name).map(|g| g.addr)
    }

    pub fn kernel_address(&self, name: &str) -> u32 {
        self.image.kernel.global(name).unwrap_or_else(|| panic!("the kernel has no '{name}'")).addr
    }
}

/// Large numbers are addresses or masks: easier to read in hexadecimal.
fn in_hex(t: &str) -> String {
    match t.parse::<u32>() {
        Ok(v) if v > 4096 => format!("{v:#x}"),
        _ => t.to_string(),
    }
}

/// Type of a function block field by its name.
fn field_type(n: &str) -> &'static str {
    match n.rsplit("__").next() {
        Some("q" | "m" | "q1") => "BOOL",
        Some("et") => "TIME",
        _ => "INT",
    }
}

/// `name -> type` from the VAR block, comments removed.
fn types_of(st: &str) -> HashMap<String, String> {
    let mut clean = String::new();
    let mut rest = st;
    while let Some(i) = rest.find("(*") {
        clean += &rest[..i];
        rest = rest[i..].find("*)").map_or("", |j| &rest[i + j + 2..]);
    }
    clean += rest;
    let vars = clean.split("END_VAR").next().unwrap_or("").split_once("VAR").map_or("", |x| x.1);
    let mut out = HashMap::new();
    for d in vars.split(';') {
        let Some((names, ty)) = d.split_once(':') else { continue };
        let ty = ty.split(":=").next().unwrap().trim().to_string();
        for n in names.split(" AT ").next().unwrap().split(',') {
            out.insert(n.trim().to_lowercase(), ty.clone());
        }
    }
    out
}

/// Direct output bits: (bit, name) as declared in the control program.
pub const OUTPUTS: [(u32, &str, &str); 5] = [
    (0, "V-101", "v101"),
    (1, "P-101", "p101"),
    (2, "P-201", "p201"),
    (3, "P-301", "p301"),
    (4, "Alarm", "alarm"),
];

/// Every word of the diagnostics task's code region.
pub fn guest_region() -> std::ops::Range<u32> {
    GUEST_BASE..GUEST_BASE + REGION
}
