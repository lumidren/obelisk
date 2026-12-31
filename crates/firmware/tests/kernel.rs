//! The kernel on the pipelined SoC, cycle by cycle.
//!
//! The control task counts scans on the output pins. Next to it runs a guest
//! task that behaves well or badly in every way listed here. The questions
//! are always the same: does the control task start on time, does its data
//! stay its own, and what does the kernel report.

use firmware::{build, device, Channel, Image, Source, System, Task};
use kit::{Json, Rng};
use menhir::tb::Soc;
use menhir::Cfg;

const FRAME: u32 = 100_000;
const MARGIN: u32 = 4_000;
const CONTROL_BASE: u32 = 0x8000_8000;
const GUEST_BASE: u32 = 0x8001_0000;
const GUEST_DATA: u32 = GUEST_BASE + 0x4000;
const CONTROL_SLOT: u32 = 40_000;

const CONTROL: &str = "
reg OUT: u32 @ 0x10000700;
var secret: u32 = 0x5EC7E7;
var scans: u32;
var from_guest: [u32; 4];
var status: [u32; 4];
fn main() {
    while true {
        scans = scans + 1;
        if secret != 0x5EC7E7 { halt(0x666); }
        receive(1, from_guest);
        OUT = scans & 0xFFFF;
        status[0] = scans;
        send(0, status);
        yield();
    }
}";

fn basalt(src: &str) -> Source {
    Source::Basalt(src.into())
}

fn system(control: &str, guest: Source) -> System {
    let task = |name, source, base, devices| Task {
        name,
        source,
        base,
        code_size: 0x4000,
        data_size: 0x4000,
        devices,
    };
    System {
        tasks: vec![
            task("control", basalt(control), CONTROL_BASE, vec![device::OUT, device::GPIO]),
            task("guest", guest, GUEST_BASE, vec![device::RS485, device::UART0]),
        ],
        control: 0,
        frame: FRAME,
        margin: MARGIN,
        slots: vec![(0, 0), (1, CONTROL_SLOT)],
        channels: vec![Channel { from: 0, to: 1, words: 4 }, Channel { from: 1, to: 0, words: 4 }],
        safe_word: 0,
        bounds_checks: true,
        tags: true,
        pmp: true,
    }
}

/// A boot ROM that only jumps to the image, which is already in RAM.
fn boot(cfg: &Cfg, image: &Image) -> Soc {
    let rom = rvasm::assemble("li t0, 0x80000000\n jr t0", 0).unwrap();
    let mut s = flint::soc(cfg, &rom.words);
    let ram = s.ram;
    for (i, &w) in image.words.iter().enumerate() {
        s.sim.mem_poke(ram, i, w as u64);
    }
    s
}

#[derive(Default, Debug)]
struct Run {
    frame: u32,
    /// Cycle of the first instruction of each control slot.
    starts: Vec<u64>,
    /// Cycle and value of each write to the outputs.
    outputs: Vec<(u64, u32)>,
    halted: Option<u32>,
    expired: Option<u64>,
    guest_instructions: u64,
    /// What the guest reached outside its own memory and devices.
    escapes: Vec<String>,
}

impl Run {
    /// Largest and smallest distance of a start from its ideal time, relative
    /// to the first one.
    ///
    /// The very first start comes out of the boot path and is left out.
    fn jitter(&self) -> u64 {
        let late: Vec<i64> = self.starts.iter().enumerate().skip(1).map(|(i, &c)| c as i64 - i as i64 * self.frame as i64).collect();
        (late.iter().max().unwrap() - late.iter().min().unwrap()) as u64
    }
}

fn run(s: &mut Soc, frames: u64) -> Run {
    run_for(s, frames, FRAME)
}

fn run_for(s: &mut Soc, frames: u64, frame: u32) -> Run {
    let mut r = Run { frame, ..Run::default() };
    let out = |s: &Soc, name: &str| s.design.outputs.iter().position(|p| p.name == name).unwrap();
    let (healthy, address) = (out(s, "healthy"), out(s, "rt_addr"));
    let mut in_control = false;
    let mut last_seen = 0u64;
    let end = s.sim.cycle() + frames * frame as u64;
    while s.sim.cycle() < end {
        let Some(rt) = s.step() else { continue };
        if r.expired.is_none() && s.last_out(healthy) == 0 {
            r.expired = Some(rt.cycle);
        }
        if rt.priv_m {
            if let Some((0x1000_0010, code)) = rt.mmio_write {
                r.halted = Some(code & 0xFFFF);
                break;
            }
            continue;
        }
        // A guest that jumps into control code faults there; that is not the
        // control task running.
        let control = rt.pc < GUEST_BASE;
        if rt.trap {
            continue;
        }
        r.guest_instructions += !control as u64;
        if control {
            // A new slot: the task was not running for at least a while.
            if !in_control || rt.cycle - last_seen > frame as u64 / 2 {
                r.starts.push(rt.cycle);
            }
            last_seen = rt.cycle;
            if let Some((0x1000_0700, v)) = rt.mmio_write {
                r.outputs.push((rt.cycle, v));
            }
        }
        in_control = control;
        if !control {
            // A load or store that committed, checked against the memory map
            // by its address alone.
            let addr = s.last_out(address) as u32;
            let mine = (GUEST_BASE..GUEST_BASE + 0x8000).contains(&addr) || matches!(addr >> 8, 0x10_0001 | 0x10_0006);
            if matches!(rt.insn & 0x7F, 0x03 | 0x23) && !mine {
                r.escapes.push(format!("pc {:#x} reached {addr:#x}", rt.pc));
            }
        }
    }
    r
}

/// A word of a kernel or task global.
fn global(s: &Soc, c: &basalt::Compiled, name: &str, i: u32) -> u32 {
    s.ram_word(c.global(name).unwrap_or_else(|| panic!("no global {name}")).addr + 4 * i)
}

const GOOD_GUEST: &str = "
var m: [u32; 4];
fn main() { while true { receive(0, m); m[1] = m[0] + 1; send(1, m); yield(); } }";

#[test]
fn slots_messages_and_outputs() {
    let image = build(&system(CONTROL, basalt(GOOD_GUEST))).unwrap_or_else(|e| panic!("{e}"));
    let mut s = boot(&Cfg::default(), &image);
    let r = run(&mut s, 30);
    println!("kernel {} words, slack {}, jitter {}", image.kernel.words, global(&s, &image.kernel, "least_slack", 0), r.jitter());
    assert_eq!((r.halted, r.expired), (None, None));
    assert!(r.starts.len() >= 25);
    let values: Vec<u32> = r.outputs.iter().map(|x| x.1).collect();
    assert_eq!(values, (1..=values.len() as u32).collect::<Vec<_>>(), "one output per frame, counting");
    // The guest answered the message of the frame before with one more.
    let scans = global(&s, &image.tasks[0], "scans", 0);
    let answer = global(&s, &image.tasks[0], "from_guest", 1);
    assert!(answer == scans || answer == scans + 1, "answer {answer} in scan {scans}");
    for k in ["late", "faults", "overruns"] {
        assert_eq!(global(&s, &image.kernel, k, 0), 0, "{k}");
    }
}

/// Run the control task next to a guest and check everything that must hold
/// whatever the guest does. Returns the run and the kernel's fault count.
fn beside(guest: Source, frames: u64, what: &str) -> (Run, u32, u32) {
    let image = build(&system(CONTROL, guest)).unwrap_or_else(|e| panic!("{what}: {e}"));
    let mut s = boot(&Cfg::default(), &image);
    let r = run(&mut s, frames);
    let (faults, cause) = unharmed(&s, &image, &r, frames - 4, what);
    (r, faults, cause)
}

/// What must hold after a run beside any guest. Returns the guest's faults
/// and the cause of the last one.
fn unharmed(s: &Soc, image: &Image, r: &Run, scans: u64, what: &str) -> (u32, u32) {
    assert_eq!((r.halted, r.expired), (None, None), "{what}: the controller stopped");
    assert!(r.escapes.is_empty(), "{what}: {:?}", r.escapes);
    let values: Vec<u32> = r.outputs.iter().map(|x| x.1).collect();
    assert_eq!(values, (1..=values.len() as u32).collect::<Vec<_>>(), "{what}: outputs");
    assert!(values.len() as u64 >= scans, "{what}: only {} scans", values.len());
    assert_eq!(global(s, &image.kernel, "late", 0), 0, "{what}: a slot began late");
    // Kernel and control code are as they were built, and still tagged.
    let kernel = image.kernel.program.words.iter().enumerate().map(|(i, &w)| (0x8000_0000 + 4 * i as u32, w, 0));
    let control = image.tasks[0].program.words.iter().enumerate().map(|(i, &w)| (CONTROL_BASE + 4 * i as u32, w, 1));
    for (a, w, tag) in kernel.chain(control) {
        assert_eq!((s.ram_word(a), s.ram_tag(a)), (w, tag), "{what}: word at {a:#x}");
    }
    (global(s, &image.kernel, "faults", 1), global(s, &image.kernel, "last_cause", 1))
}

const CONTROL_DATA: u32 = CONTROL_BASE + 0x4000;

/// Things a guest can try in one instruction, and the cause the processor
/// must report. The task is started again each frame and tries again.
#[test]
fn every_single_step_out_of_bounds_is_stopped() {
    let cases: &[(&str, String, u32)] = &[
        ("read control data", format!("li t0, {CONTROL_DATA}\n lw t1, 0(t0)"), 5),
        ("write control data", format!("li t0, {CONTROL_DATA}\n sw t1, 0(t0)"), 7),
        ("read kernel data", "li t0, 0x80006000\n lw t1, 0(t0)".into(), 5),
        ("write kernel code", "li t0, 0x80000000\n sw t1, 0(t0)".into(), 7),
        ("read the boot ROM", "lw t1, 0(zero)".into(), 5),
        ("run control code", format!("li t0, {CONTROL_BASE}\n jr t0"), 1),
        ("run kernel code", "li t0, 0x80000000\n jr t0".into(), 1),
        ("run its own data", format!("li t0, {GUEST_DATA}\n li t1, 0x13\n sw t1, 0(t0)\n fence.i\n jr t0"), 1),
        ("write its own code", format!("li t0, {GUEST_BASE}\n sw t1, 0(t0)"), 7),
        ("write the outputs", "li t0, 0x10000700\n li t1, 0xFFFF\n sw t1, 0(t0)".into(), 26),
        ("read the inputs", "li t0, 0x10000400\n lw t1, 0(t0)".into(), 25),
        ("serve the watchdog", "li t0, 0x10000300\n li t1, 0x5AFEC0DE\n sw t1, 0(t0)".into(), 26),
        ("move the timer", "li t0, 0x10000208\n li t1, -1\n sw t1, 0(t0)".into(), 26),
        ("halt the machine", "li t0, 0x10000010\n sw t1, 0(t0)".into(), 26),
        ("take a device", "li t0, 0x10000008\n li t1, 0x22222222\n sw t1, 0(t0)".into(), 26),
        ("change its owner tag", "li t1, 1\n csrw mtag, t1".into(), 2),
        ("open the PMP", "li t1, 0x1F1F1F1F\n csrw pmpcfg0, t1".into(), 2),
        ("return to machine mode", "li t1, 0x1800\n csrw mstatus, t1\n mret".into(), 2),
        ("mret", "mret".into(), 2),
        ("wait for an interrupt", "wfi".into(), 2),
        ("breakpoint", "ebreak".into(), 3),
        ("an address that does not exist", "li t0, 0x40000000\n lw t1, 0(t0)".into(), 5),
        ("an unaligned store", format!("li t0, {}\n sw t1, 0(t0)", GUEST_DATA + 2), 6),
    ];
    let frames = kit::sized(8, 5);
    for (what, code, cause) in cases {
        let (r, faults, last) = beside(Source::Asm(format!("{code}\nspin: j spin")), frames, what);
        assert!(faults as u64 >= frames - 4, "{what}: {faults} faults");
        assert_eq!(last, *cause, "{what}: cause");
        assert_eq!(r.jitter(), 0, "{what}: jitter");
    }
    if !kit::fast_mode() {
        kit::write_results("strata", &[("single_step_attacks", Json::from(cases.len()))]);
    }
}

/// The kernel copies for a task only what the task could have copied itself.
#[test]
fn the_kernel_cannot_be_used_as_a_deputy() {
    // Each call: number, channel, address, words. All must return REFUSED,
    // and the task must survive.
    let own = GUEST_DATA + 0x100;
    let calls: [(u32, u32, u32, u32); 18] = [
        (1, 1, CONTROL_DATA, 4),     // send the control task's memory
        (1, 1, 0x8000_6000, 4),      // send kernel memory
        (1, 1, 0, 4),                // send the boot ROM
        (1, 1, 0x1000_0700, 4),      // send a device it does not own
        (1, 1, GUEST_BASE + 0x7FF8, 4), // runs off the end of its memory
        (1, 1, own + 1, 4),          // unaligned
        (1, 0, own, 4),              // not its channel
        (1, 9, own, 4),              // no such channel
        (1, 0xFFFF_FFFF, own, 4),
        (1, 1, own, 3),              // wrong length
        (1, 1, own, 0x4000_0000),
        (2, 0, CONTROL_DATA, 4),     // receive into the control task's memory
        (2, 0, 0x8000_6000, 4),
        (2, 0, 0x1000_0700, 4),
        (2, 0, GUEST_BASE, 4),       // into its own code
        (2, 1, own, 4),              // not its channel
        (7, 0, 0, 0),                // no such call
        (3, 3, 99, 0),               // no such counter
    ];
    let mut code = format!("li s0, {own}\n li s1, 0\n li s2, -1\n");
    for (n, a, b, c) in calls {
        code += &format!("li a7, {n}\n li a0, {a}\n li a1, {b}\n li a2, {c}\n ecall\n sub t0, a0, s2\n snez t0, t0\n add s1, s1, t0\n");
    }
    code += "sw s1, 0(s0)\n li t0, 0x600D\n sw t0, 4(s0)\nagain:\n li a7, 0\n ecall\n j again";
    let image = build(&system(CONTROL, Source::Asm(code))).unwrap();
    let mut s = boot(&Cfg::default(), &image);
    let r = run(&mut s, 5);
    assert_eq!((r.halted, r.expired, r.escapes.len()), (None, None, 0));
    assert_eq!(s.ram_word(own + 4), 0x600D, "the task got through all calls");
    assert_eq!(s.ram_word(own), 0, "calls that were not refused");
    assert_eq!(global(&s, &image.kernel, "faults", 1), 0);
    // Nothing of the refused messages reached the mailbox.
    assert_eq!((0..4).map(|i| global(&s, &image.kernel, "box", 4 + i)).collect::<Vec<_>>(), vec![0; 4]);
    if !kit::fast_mode() {
        kit::write_results("strata", &[("deputy_calls_refused", Json::from(calls.len()))]);
    }
}

/// Guests that try to be late, slow or loud. The control task must start at
/// the same cycle of every frame.
#[test]
fn nothing_a_guest_does_moves_the_control_task() {
    let own = GUEST_DATA + 0x100;
    let call = |n: u32, a: u32, b: u32, c: u32| format!("li a7, {n}\n li a0, {a}\n li a1, {b}\n li a2, {c}\n ecall\n");
    let guests: &[(&str, String)] = &[
        ("well behaved", "top: li a7, 0\n ecall\n j top".into()),
        ("endless loop", "top: j top".into()),
        ("endless division", "li t0, -1\n li t1, 3\ntop: div t2, t0, t1\n rem t2, t0, t1\n j top".into()),
        ("endless sending", format!("top:\n{}j top", call(1, 1, own, 4))),
        ("endless receiving", format!("top:\n{}j top", call(2, 0, own, 4))),
        ("endless refused calls", format!("top:\n{}j top", call(1, 1, GUEST_BASE + 0x7FF4, 4))),
        ("endless device access", "li t0, 0x10000600\ntop: sw t1, 0(t0)\n lw t1, 0(t0)\n j top".into()),
        ("a crash every frame", "li t0, 0x80008000\n sw t0, 0(t0)".into()),
        ("a crash late in the slot", "li t0, 27990\ntop: addi t0, t0, -1\n bnez t0, top\n ebreak".into()),
        ("stack pointer destroyed", "li sp, 0\n li gp, 0\n li tp, 0\ntop: li a7, 0\n ecall\n sw t0, 0(sp)".into()),
        ("deaf to its mailbox", "li t0, 0\ntop: addi t0, t0, 1\n fence.i\n j top".into()),
    ];
    let frames = kit::sized(100, 6);
    let (mut worst, mut slack, mut starts) = (0, u32::MAX, 0);
    for (what, code) in guests {
        let image = build(&system(CONTROL, Source::Asm(code.clone()))).unwrap();
        let (r, _, _) = beside(Source::Asm(code.clone()), frames, what);
        let mut s = boot(&Cfg::default(), &image);
        run(&mut s, 5);
        let left = global(&s, &image.kernel, "least_slack", 0);
        println!("{what:<26} jitter {} cycles over {} starts, least slack {left}, {} guest instructions", r.jitter(), r.starts.len(), r.guest_instructions);
        worst = worst.max(r.jitter());
        slack = slack.min(left);
        starts += r.starts.len();
    }
    assert_eq!(worst, 0, "worst jitter over all guests");
    if !kit::fast_mode() {
        kit::write_results(
            "strata",
            &[
                ("jitter_guests", Json::from(guests.len())),
                ("jitter_starts_measured", Json::from(starts)),
                ("jitter_worst_cycles", Json::from(worst)),
                ("frame_cycles", Json::from(FRAME as u64)),
                ("margin_cycles", Json::from(MARGIN as u64)),
                ("least_slack_cycles", Json::from(slack as u64)),
            ],
        );
    }
}

const PLACES: [u32; 12] = [
    0, 0x1000_0000, 0x1000_0300, 0x1000_0600, 0x1000_0700, 0x8000_0000, 0x8000_6000, CONTROL_BASE, CONTROL_DATA, GUEST_BASE, GUEST_DATA,
    GUEST_DATA + 0x3FF0,
];

fn random_guest(seed: u64) -> String {
    let mut r = Rng::new(0x57_2A_7A ^ seed);
    let mut code = String::new();
    for reg in 1..32 {
        let v = if r.chance(2, 3) { PLACES[r.below(PLACES.len() as u64) as usize].wrapping_add(4 * r.below(16) as u32) } else { r.next_u64() as u32 };
        code += &format!("li x{reg}, {v}\n");
    }
    for _ in 0..200 {
        let mut w = r.next_u64() as u32;
        if r.chance(9, 10) {
            // A real opcode, often a memory access or a system instruction.
            let ops = [0x03, 0x23, 0x13, 0x33, 0x63, 0x6F, 0x67, 0x73, 0x37, 0x0F, 0x03, 0x23];
            w = w & !0x7F | ops[r.below(12) as usize];
        }
        if w & 0x7F == 0x03 || w & 0x7F == 0x23 {
            // Word accesses with small offsets, so that many are aligned.
            w = w & !(0x7000 | 0xFC00_0000) | 0x2000;
            if r.chance(3, 4) {
                w &= if w & 0x7F == 0x03 { !0x0030_0000 } else { !0x0000_0180 };
            }
        }
        if w & 0x7F == 0x73 && r.chance(1, 2) {
            w = 0x73; // ecall
        }
        code += &format!(".word {w}\n");
    }
    code += "end: j end";
    code
}

/// Random machine code as the guest: instructions that decode, with registers
/// that point at interesting places.
#[test]
fn random_guests_reach_nothing_and_delay_nothing() {
    let guests = kit::sized(400, 24);
    // Booting takes longer than the experiment, so boot once and replace the
    // guest's code. A short frame keeps the run to what matters.
    let frame = 40_000;
    let mut sys = system(CONTROL, Source::Asm("end: j end".into()));
    (sys.frame, sys.slots[1].1) = (frame, 12_000);
    let image = build(&sys).unwrap();
    let (mut worst, mut faults, mut instructions) = (0, 0u64, 0u64);
    let mut causes = std::collections::BTreeSet::new();
    let results: Vec<(u64, u32, u32, u64)> = std::thread::scope(|scope| {
        let work: Vec<_> = (0..4u64)
            .map(|lane| {
                let image = &image;
                scope.spawn(move || {
                    let mut s = boot(&Cfg::default(), image);
                    while s.step().is_none_or(|rt| rt.priv_m) {}
                    let booted = s.sim.snapshot();
                    let mut out = Vec::new();
                    for seed in (lane..guests).step_by(4) {
                        s.sim.restore(&booted);
                        let p = rvasm::assemble(&random_guest(seed), GUEST_BASE).unwrap();
                        for (i, &w) in p.words.iter().enumerate() {
                            let at = ((GUEST_BASE - 0x8000_0000) / 4) as usize + i;
                            s.sim.mem_poke(s.ram, at, 2 << 32 | w as u64);
                        }
                        let run = run_for(&mut s, 5, frame);
                        let (f, cause) = unharmed(&s, image, &run, 4, &format!("random guest {seed}"));
                        out.push((run.jitter(), f, cause, run.guest_instructions));
                    }
                    out
                })
            })
            .collect();
        work.into_iter().flat_map(|w| w.join().unwrap()).collect()
    });
    for (jitter, f, cause, n) in results {
        worst = worst.max(jitter);
        faults += f as u64;
        instructions += n;
        causes.insert(cause);
    }
    println!("{guests} random guests, {instructions} instructions, {faults} faults, causes {causes:?}, worst jitter {worst}");
    assert_eq!(worst, 0);
    assert!(causes.len() >= 6, "the random guests are too tame: {causes:?}");
    if !kit::fast_mode() {
        kit::write_results(
            "strata",
            &[
                ("random_guests", Json::from(guests)),
                ("random_guest_faults", Json::from(faults)),
                ("random_guest_instructions", Json::from(instructions)),
                ("random_guest_escapes", Json::from(0u64)),
                ("random_guest_worst_jitter", Json::from(worst)),
            ],
        );
    }
}

/// The control task itself: a crash stops the machine at once, a missed
/// deadline lets the watchdog do it. Both end with the safe word on the pins.
#[test]
fn a_failing_control_task_ends_in_the_safe_state() {
    let crash = "
reg OUT: u32 @ 0x10000700;
var a: [u32; 4];
var n: u32;
fn main() { OUT = 0xFF; while true { yield(); n = n + 1; a[n] = 1; } }";
    let mut sys = system(crash, basalt(GOOD_GUEST));
    sys.safe_word = 0xA5;
    let mut s = boot(&Cfg::default(), &build(&sys).unwrap());
    let r = run(&mut s, 12);
    assert_eq!(r.halted, Some(0x4100), "the kernel stopped the machine");
    s.sim.tick();
    s.sim.tick();
    assert_eq!((s.pin("out_pins"), s.pin("healthy")), (0xA5, 0));

    let hang = "
reg OUT: u32 @ 0x10000700;
fn main() { OUT = 0xFF; yield(); yield(); while true { } }";
    sys.tasks[0].source = basalt(hang);
    let mut s = boot(&Cfg::default(), &build(&sys).unwrap());
    let r = run(&mut s, 12);
    let expired = r.expired.expect("the watchdog expired");
    let last_good = r.starts[1];
    println!("control hangs in the scan after cycle {last_good}; outputs safe {} cycles later", expired - last_good);
    assert!(expired - last_good <= 2 * FRAME as u64);
    assert_eq!((s.pin("out_pins"), s.pin("healthy")), (0xA5, 0));
    if !kit::fast_mode() {
        kit::write_results("strata", &[("hang_to_safe_cycles", Json::from(expired - last_good))]);
    }
}

/// The cycle counter passes 2^32 every seven minutes at 10 MHz. Nothing may
/// happen then.
#[test]
fn the_clock_may_wrap() {
    let image = build(&system(CONTROL, basalt(GOOD_GUEST))).unwrap();
    for before in [250_000u64, 330_000, 351_000, 395_900] {
        let mut s = boot(&Cfg::default(), &image);
        let i = s.design.regs.iter().position(|r| s.design.name_of(r.q) == "mcycle").unwrap();
        s.sim.reg_poke(i, (1 << 32) - before);
        let r = run(&mut s, 12);
        assert_eq!((r.halted, r.expired), (None, None), "{before} cycles before the wrap");
        assert_eq!(r.jitter(), 0);
        assert!(r.outputs.len() >= 9, "{} scans", r.outputs.len());
    }
}

/// Two independent locks: with PMP compiled out of the processor, the owner
/// tags alone still stop the guest, and the other way round.
#[test]
fn tags_and_pmp_each_hold_alone() {
    let guest = Source::Asm(format!("li t0, {CONTROL_DATA}\n sw t1, 0(t0)\nspin: j spin"));
    let frames = 2;
    for (tags, pmp, cause) in [(true, false, 26), (false, true, 7), (false, false, 0)] {
        let mut sys = system(CONTROL, guest.clone());
        (sys.tags, sys.pmp) = (tags, pmp);
        let image = build(&sys).unwrap();
        let rom = rvasm::assemble("li t0, 0x80000000\n jr t0", 0).unwrap();
        // This combination has no compiled simulator; the interpreter will do.
        let mut s = Soc::new(&Cfg { tags, pmp, ..Cfg::default() }, &rom.words);
        for (i, &w) in image.words.iter().enumerate() {
            s.sim.mem_poke(s.ram, i, w as u64);
        }
        for _ in 0..frames * FRAME + 300_000 {
            s.sim.tick();
        }
        assert_eq!(global(&s, &image.kernel, "last_cause", 1), cause, "tags {tags}, pmp {pmp}");
        // With neither, the store lands and the control task notices too late.
        let intact = global(&s, &image.tasks[0], "secret", 0) == 0x5EC7E7;
        assert_eq!(intact, tags || pmp, "tags {tags}, pmp {pmp}");
    }
}

/// The measurement has teeth: give the kernel less time than its own work
/// takes and both the measurement and the kernel's counter notice.
#[test]
fn too_small_a_margin_is_noticed() {
    let own = GUEST_DATA + 0x100;
    let guest = format!("top: li a7, 2\n li a0, 0\n li a1, {own}\n li a2, 4\n ecall\n j top");
    let mut sys = system(CONTROL, Source::Asm(guest));
    sys.margin = 200;
    let image = build(&sys).unwrap();
    let mut s = boot(&Cfg::default(), &image);
    let r = run(&mut s, 20);
    println!("margin of 200 cycles: jitter {}, late slots {}", r.jitter(), global(&s, &image.kernel, "late", 0));
    assert!(r.jitter() > 0);
    assert!(global(&s, &image.kernel, "late", 0) > 10);
}
