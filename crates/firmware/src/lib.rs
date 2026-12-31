//! Builds a system image: the kernel, its tasks and the configuration tables.
//!
//! A [`System`] says which tasks exist, where they live, which devices they
//! own, how the frame is cut into slots and which mailboxes connect them.
//! [`build`] checks it, compiles every part and returns the RAM image that
//! the boot ROM will load, together with the source maps.

pub mod boot;
pub mod product;

use basalt::{compile_st_with, compile_with, Compiled, Level, Options};
use std::fmt::Write;

pub const RAM_BASE: u32 = 0x8000_0000;
/// The kernel owns the first 32 KiB: code, then data and stack.
pub const KERNEL_SIZE: u32 = 0x8000;
const KERNEL_DATA: u32 = RAM_BASE + 0x6000;

pub const KERNEL_BAS: &str = include_str!("../../../fw/strata.bas");
pub const KERNEL_S: &str = include_str!("../../../fw/strata.s");
pub const TASK_LIB: &str = include_str!("../../../fw/task.bas");

/// Device slots, by their number in the device window.
pub mod device {
    pub const UART0: u32 = 1;
    pub const GPIO: u32 = 4;
    pub const SPI0: u32 = 5;
    pub const RS485: u32 = 6;
    pub const OUT: u32 = 7;
}

#[derive(Clone, Debug)]
pub enum Source {
    /// A Basalt program.
    Basalt(String),
    /// A Structured Text program, the scan period in milliseconds, and the
    /// Basalt runtime around it.
    St { program: String, dt_ms: u32, runtime: String },
    /// Machine code, written as assembly. Nothing limits what it tries.
    Asm(String),
}

#[derive(Clone, Debug)]
pub struct Task {
    pub name: &'static str,
    pub source: Source,
    /// First address. Code sits here and data `code_size` above it.
    pub base: u32,
    /// Powers of two, in bytes.
    pub code_size: u32,
    pub data_size: u32,
    /// Device slots this task owns.
    pub devices: Vec<u32>,
}

#[derive(Clone, Debug)]
pub struct Channel {
    pub from: usize,
    pub to: usize,
    pub words: u32,
}

#[derive(Clone, Debug)]
pub struct System {
    pub tasks: Vec<Task>,
    /// Index of the task whose failure stops the controller.
    pub control: usize,
    /// Frame length in clock cycles.
    pub frame: u32,
    /// Cycles before the end of a slot at which the kernel takes over.
    pub margin: u32,
    /// (task, first cycle in the frame). The first slot starts at zero.
    pub slots: Vec<(usize, u32)>,
    pub channels: Vec<Channel>,
    /// What the outputs show in the safe state.
    pub safe_word: u32,
    /// Bounds checks in the kernel and all tasks. Off only in the baseline.
    pub bounds_checks: bool,
    /// What the processor this is built for has. Off only in the baseline.
    pub tags: bool,
    pub pmp: bool,
}

pub struct Image {
    /// RAM contents from `RAM_BASE`.
    pub words: Vec<u32>,
    /// The parts of it that hold something: (address, words).
    pub segments: Vec<(u32, Vec<u32>)>,
    pub entry: u32,
    pub kernel: Compiled,
    pub tasks: Vec<Compiled>,
}

fn napot(base: u32, size: u32) -> u32 {
    base >> 2 | ((size >> 3) - 1)
}

fn check(s: &System) -> Result<(), String> {
    let mut used = [false; 8];
    let mut end = RAM_BASE + KERNEL_SIZE;
    if s.tasks.is_empty() || s.tasks.len() > 14 || s.control >= s.tasks.len() {
        return Err("a system has 1 to 14 tasks, one of them the control task".into());
    }
    for t in &s.tasks {
        for (what, base, size) in [("code", t.base, t.code_size), ("data", t.base + t.code_size, t.data_size)] {
            if !size.is_power_of_two() || size < 8 || base % size != 0 {
                return Err(format!("{}: {what} region {base:#x}+{size:#x} is not a naturally aligned power of two", t.name));
            }
        }
        if t.base < end {
            return Err(format!("{}: overlaps what is below it", t.name));
        }
        end = t.base + t.code_size + t.data_size;
        for &d in &t.devices {
            if ![device::UART0, device::GPIO, device::SPI0, device::RS485, device::OUT].contains(&d) {
                return Err(format!("{}: device slot {d} cannot belong to a task", t.name));
            }
            if std::mem::replace(&mut used[d as usize], true) {
                return Err(format!("{}: device slot {d} already has an owner", t.name));
            }
        }
    }
    if s.slots.first().map(|x| x.1) != Some(0) {
        return Err("the first slot starts at cycle 0".into());
    }
    let ends = s.slots.iter().skip(1).map(|x| x.1).chain([s.frame]);
    for (&(t, start), end) in s.slots.iter().zip(ends) {
        if t >= s.tasks.len() || end < start || end - start < 2 * s.margin {
            return Err(format!("slot at {start}: unknown task, or shorter than twice the margin"));
        }
    }
    for c in &s.channels {
        if c.from >= s.tasks.len() || c.to >= s.tasks.len() || c.words == 0 {
            return Err("a channel joins two tasks and carries at least one word".into());
        }
    }
    Ok(())
}

/// The generated part of the kernel source.
fn tables(s: &System) -> String {
    let mut o = String::new();
    let n = s.tasks.len();
    // A system without channels still needs arrays with at least one element.
    let nc = s.channels.len().max(1);
    let box_words = s.channels.iter().map(|c| c.words).max().unwrap_or(1);
    let mut devtags = 0u32;
    for (i, t) in s.tasks.iter().enumerate() {
        for d in &t.devices {
            devtags |= (i as u32 + 1) << (4 * d);
        }
    }
    let mut konst = |name: &str, v: u32| writeln!(o, "const {name}: u32 = {v};").unwrap();
    konst("TASKS", n as u32);
    konst("SLOTS", s.slots.len() as u32);
    konst("CHANNELS", nc as u32);
    konst("BOX_WORDS", box_words);
    konst("FRAME", s.frame);
    konst("MARGIN", s.margin);
    konst("CONTROL", s.control as u32);
    konst("DEVTAGS", devtags);
    konst("SAFE_WORD", s.safe_word);
    // One missed scan is enough to time out.
    konst("WDT_PERIOD", s.frame + s.frame / 2);
    writeln!(o, "const HAS_TAGS: bool = {};\nconst HAS_PMP: bool = {};", s.tags, s.pmp).unwrap();
    let mut table = |name: &str, v: Vec<u32>| {
        let text: Vec<String> = v.iter().map(|x| x.to_string()).collect();
        writeln!(o, "var {name}: [u32; {}] = [{}];", v.len(), text.join(", ")).unwrap();
    };
    let t = |f: &dyn Fn(&Task) -> u32| s.tasks.iter().map(f).collect::<Vec<u32>>();
    table("task_entry", t(&|t| t.base));
    table("task_code_pmp", t(&|t| napot(t.base, t.code_size)));
    table("task_data_pmp", t(&|t| napot(t.base + t.code_size, t.data_size)));
    table("task_first", t(&|t| t.base));
    table("task_last", t(&|t| t.base + t.code_size + t.data_size));
    table("slot_task", s.slots.iter().map(|x| x.0 as u32).collect());
    table("slot_start", s.slots.iter().map(|x| x.1).collect());
    // An unused channel belongs to nobody.
    let ch = |f: &dyn Fn(&Channel) -> u32| if s.channels.is_empty() { vec![u32::MAX] } else { s.channels.iter().map(f).collect() };
    table("chan_from", ch(&|c| c.from as u32));
    table("chan_to", ch(&|c| c.to as u32));
    table("chan_words", ch(&|c| c.words));
    let mut array = |name: &str, ty: &str, len: u32| writeln!(o, "var {name}: [{ty}; {len}];").unwrap();
    array("ctx", "u32", 32 * n as u32);
    array("alive", "bool", n as u32);
    array("box", "u32", box_words * nc as u32);
    array("scratch", "u32", box_words);
    for name in ["box_seq", "box_frame"] {
        array(name, "u32", nc as u32);
    }
    for name in ["faults", "last_cause", "last_pc", "last_addr", "overruns"] {
        array(name, "u32", n as u32);
    }
    o
}

/// Compile a system into one RAM image.
pub fn build(s: &System) -> Result<Image, String> {
    check(s)?;
    let last = s.tasks.iter().map(|t| t.base + t.code_size).max().unwrap();
    let mut words = vec![0u32; ((last - RAM_BASE) / 4) as usize];
    let mut segments = Vec::new();
    let mut place = |name: &str, c: &Compiled, base: u32, room: u32, data_room: u32| -> Result<(), String> {
        let bytes = 4 * c.program.words.len() as u32;
        if bytes > room {
            return Err(format!("{name}: {bytes} bytes of code do not fit in {room}"));
        }
        let data = c.globals.iter().map(|g| (if g.ty.is_scalar() { 4 } else { g.ty.size() } + 3) & !3).sum::<u32>();
        // Whatever the globals leave free is the stack.
        if data + 512 > data_room {
            return Err(format!("{name}: {data} bytes of data leave no stack in {data_room}"));
        }
        let at = ((base - RAM_BASE) / 4) as usize;
        words[at..at + c.program.words.len()].copy_from_slice(&c.program.words);
        segments.push((base, c.program.words.clone()));
        Ok(())
    };

    let stack = RAM_BASE + KERNEL_SIZE;
    let kernel = compile_with(
        KERNEL_BAS,
        &[&tables(s)],
        &Options {
            base: RAM_BASE,
            data_base: KERNEL_DATA,
            stack_top: stack,
            bounds_checks: s.bounds_checks,
            level: Level::Machine,
            asm: format!(".equ KERNEL_STACK, {stack}\n{KERNEL_S}"),
        },
    )
    .map_err(|e| format!("kernel: {e}"))?;
    place("kernel", &kernel, RAM_BASE, KERNEL_DATA - RAM_BASE, RAM_BASE + KERNEL_SIZE - KERNEL_DATA)?;

    let mut tasks = Vec::new();
    for t in &s.tasks {
        let opt = Options {
            base: t.base,
            data_base: t.base + t.code_size,
            stack_top: t.base + t.code_size + t.data_size,
            bounds_checks: s.bounds_checks,
            level: Level::Task,
            asm: String::new(),
        };
        let c = match &t.source {
            Source::Basalt(src) => compile_with(src, &[TASK_LIB], &opt),
            Source::St { program, dt_ms, runtime } => compile_st_with(program, *dt_ms, &[TASK_LIB, runtime], &opt),
            Source::Asm(src) => rvasm::assemble(src, t.base).map(|program| Compiled {
                words: program.words.len(),
                asm: src.clone(),
                program,
                map: Vec::new(),
                globals: Vec::new(),
            }),
        }
        .map_err(|e| format!("{}: {e}", t.name))?;
        place(t.name, &c, t.base, t.code_size, t.data_size)?;
        tasks.push(c);
    }
    Ok(Image { words, segments, entry: RAM_BASE, kernel, tasks })
}
