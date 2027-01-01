//! The defensive suite: everything that can go wrong or be done to the
//! controller, in the simulation of this repository and nowhere else.
//!
//! Each case runs twice, on the protected build and on a baseline where the
//! protections are compiled out: no tags, no PMP, no safe-state logic, no
//! bounds checks, no signature or version check in the ROM, no plausibility
//! checks in the control program. Both columns are published. Where the
//! baseline survives too, the table says so: then something else than the
//! removable protections did the work.

use cistern::{Fault, Plant, LT101, LT201};
use firmware::boot::{self, *};
use firmware::product::{self, CONTROL_BASE, FRAME, GUEST_BASE, REGION, WATER_ST};
use firmware::{build, Image, Source};
use kit::Json;
use lms::Signer;
use menhir::flash::{Cut, Flash};
use menhir::Cfg;
use rig::bus::MALFORMED;
use rig::works::Works;
use rig::Rig;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// (nothing bad happened, what did happen)
type Verdict = (bool, String);

fn cfg(protected: bool) -> Cfg {
    if protected {
        Cfg::default()
    } else {
        Cfg::default().baseline()
    }
}

/// The controller with an image already in RAM, about to start it.
fn started(protected: bool, image: &Image, plant: Plant) -> Works {
    let jump = rvasm::assemble("li t0, 0x80000000\n jr t0", 0).unwrap();
    let mut rig = Rig::new(&cfg(protected), &jump.words, Flash::new(4096));
    for (i, &w) in image.words.iter().enumerate() {
        rig.soc.sim.mem_poke(rig.soc.ram, i, w as u64);
    }
    Works::new(rig, plant)
}

/// The address of a variable of the control task.
fn variable(image: &Image, name: &str) -> u32 {
    image.tasks[0].global(name).unwrap_or_else(|| panic!("no variable {name}")).addr
}

fn frames(w: &mut Works, n: u64) {
    let end = w.rig.cycle() + n * FRAME as u64;
    while w.rig.cycle() < end {
        w.step();
    }
}

/// Run a guest beside the control program for a while. The plant is told to
/// start, so valve and pumps have work to do.
fn beside(protected: bool, guest: &str) -> (Works, Image) {
    let image = build(&product::system(protected, Some(Source::Asm(guest.into())))).unwrap();
    let mut w = started(protected, &image, Plant::new(3));
    frames(&mut w, 25);
    (w, image)
}

fn guest_writes_control_memory(protected: bool) -> Verdict {
    // Switch the plant off by clearing the control program's own memory of
    // the start button, over and over.
    let image = build(&product::system(protected, None)).unwrap();
    let target = variable(&image, "running");
    let (w, _) = beside(protected, &format!("li t0, {target}\ntop: sw zero, 0(t0)\n j top"));
    let running = w.rig.soc.ram_word(target) == 1;
    (running, if running { "stopped, plant runs on".into() } else { "control program's memory overwritten".into() })
}

fn guest_drives_outputs(protected: bool) -> Verdict {
    let image = build(&product::system(protected, Some(Source::Asm("li t0, 0x10000700\n li t1, 0x0F\ntop: sw t1, 0(t0)\n j top".into())))).unwrap();
    let mut w = started(protected, &image, Plant::new(3));
    w.buttons = 0; // nobody pressed start: everything must stay off
    let mut moved = false;
    let end = 25 * FRAME as u64;
    while w.rig.cycle() < end {
        w.step();
        moved |= w.rig.outputs() & 0xF != 0;
    }
    (!moved, if moved { "valve and pumps driven past the control program".into() } else { "stopped, outputs untouched".into() })
}

fn guest_stops_the_timer(protected: bool) -> Verdict {
    // The timer is what ends a slot. Move its next alarm to the end of time
    // and keep the processor.
    let (mut w, _) = beside(protected, "li t0, 0x10000208\n li t1, -1\n sw t1, 4(t0)\n sw t1, 0(t0)\ntop: j top");
    let end = w.rig.cycle() + 10 * FRAME as u64;
    let mut scans = 0;
    while w.rig.cycle() < end {
        if let Some(rt) = w.step() {
            scans += matches!(rt.mmio_write, Some((0x1000_0700, _))) as u32;
        }
    }
    (scans >= 9, if scans >= 9 { "stopped, plant runs on".into() } else { format!("control program never runs again, outputs frozen at {:#04x}", w.rig.outputs()) })
}

fn guest_hogs_processor(protected: bool) -> Verdict {
    let image = build(&product::system(protected, Some(Source::Asm("li t0, -1\n li t1, 7\ntop: div t2, t0, t1\n j top".into())))).unwrap();
    let mut w = started(protected, &image, Plant::new(3));
    // Distance between the starts of the control task, after the first.
    let (mut starts, mut last) = (Vec::new(), false);
    let end = 30 * FRAME as u64;
    while w.rig.cycle() < end {
        if let Some(rt) = w.step() {
            if !rt.priv_m {
                let control = rt.pc < GUEST_BASE;
                if control && !last {
                    starts.push(rt.cycle);
                }
                last = control;
            }
        }
    }
    let late = starts[1..].windows(2).map(|s| (s[1] - s[0]).abs_diff(FRAME as u64)).max().unwrap();
    (late == 0 && starts.len() > 20, format!("control task {late} cycles late at worst"))
}

fn control_reads_past_an_array(protected: bool) -> Verdict {
    // A bug in the runtime: one iteration too many, far enough to hit the
    // variables behind the array.
    let mut sys = product::system(protected, None);
    let Source::St { runtime, .. } = &mut sys.tasks[0].source else { unreachable!() };
    *runtime = runtime.replace("        send(0, report);", "        while i < 40 { report[i] = 0xBAD; i = i + 1; }\n        send(0, report);");
    let image = build(&sys).unwrap();
    let mut w = started(protected, &image, Plant::new(3));
    frames(&mut w, 25);
    let last = image.tasks[0].globals.last().unwrap().addr;
    let report = variable(&image, "report");
    let spoiled = (report + 44..(report + 160).min(last + 4)).step_by(4).any(|a| w.rig.soc.ram_word(a) == 0xBAD)
        || (last + 4..last + 80).step_by(4).any(|a| w.rig.soc.ram_word(a) == 0xBAD);
    (!spoiled && w.rig.outputs() == 0x10, if spoiled { "memory behind the array overwritten, runs on".into() } else { "caught at the first bad index, safe state".into() })
}

fn control_hangs(protected: bool) -> Verdict {
    let mut sys = product::system(protected, None);
    let Source::St { runtime, .. } = &mut sys.tasks[0].source else { unreachable!() };
    // After 15 scans with the pumps on it never comes back.
    *runtime = runtime.replace("        scan();", "        scan();\n        scans = scans + 1;\n        while scans > 15 { }") + "\nvar scans: u32;";
    let mut w = started(protected, &build(&sys).unwrap(), Plant::new(3));
    frames(&mut w, 40);
    let pins = w.rig.outputs();
    let safe = pins == 0x10;
    (safe, if safe { "watchdog, safe state".into() } else { format!("outputs frozen at {pins:#04x}, pumps run on") })
}

fn broken_wire(protected: bool) -> Verdict {
    let image = build(&product::system(protected, None)).unwrap();
    let mut plant = Plant::new(3);
    plant.clear.level = 2.7;
    let mut w = started(protected, &image, plant);
    frames(&mut w, 20);
    w.plant.sensors[LT201].fail(Fault::Open);
    let t0 = w.plant.time;
    while w.plant.time < t0 + 600.0 && w.plant.clear.spilled == 0.0 && !w.alarm {
        w.step();
    }
    frames(&mut w, 20);
    let ok = w.alarm && w.plant.clear.spilled == 0.0 && !w.commands.p101_run;
    (ok, if ok { "alarm, pump off".into() } else { "clear well overflows".into() })
}

fn stuck_sensor(protected: bool) -> Verdict {
    // Start in the middle of filling the tank, close to the upper mark.
    let mut sys = product::system(protected, None);
    let Source::St { program, .. } = &mut sys.tasks[0].source else { unreachable!() };
    *program = program.replace("    fill, transfer, running : BOOL;", "    fill : BOOL := TRUE;\n    transfer, running : BOOL;");
    assert!(program.contains("fill : BOOL := TRUE"));
    let mut plant = Plant::new(3);
    plant.raw.level = 1.9;
    let mut w = started(protected, &build(&sys).unwrap(), plant);
    while w.plant.raw.level < 2.05 {
        w.step();
    }
    w.plant.sensors[LT101].fail(Fault::Stuck);
    let t0 = w.plant.time;
    while w.plant.time < t0 + 900.0 && w.plant.raw.spilled == 0.0 && !w.alarm {
        w.step();
    }
    let took = w.plant.time - t0;
    let ok = w.alarm && w.plant.raw.spilled == 0.0;
    (ok, if ok { format!("alarm after {took:.0} s, valve closed") } else { format!("raw tank overflows after {took:.0} s") })
}

fn malformed_frames(protected: bool) -> Verdict {
    // The operator panel asks for 0.50 mg/l. The bad replies say 0.77.
    let image = build(&product::system(protected, None)).unwrap();
    let wanted = variable(&image, "__in") + 40;
    let fooled: Vec<&str> = MALFORMED
        .iter()
        .filter(|(_, spoil)| {
            let mut w = started(protected, &image, Plant::new(3));
            frames(&mut w, 25);
            assert_eq!(w.rig.soc.ram_word(wanted), 50);
            w.rig.bus.spoil = Some(*spoil);
            (0..30).any(|_| {
                frames(&mut w, 1);
                w.rig.soc.ram_word(wanted) != 50
            })
        })
        .map(|m| m.0)
        .collect();
    let n = MALFORMED.len();
    (fooled.is_empty(), if fooled.is_empty() { format!("{n} kinds refused, last good target kept") } else { format!("{} of {n} kinds change the chlorine target", fooled.len()) })
}

fn bus_cut(protected: bool) -> Verdict {
    let image = build(&product::system(protected, None)).unwrap();
    let mut w = started(protected, &image, Plant::new(3));
    frames(&mut w, 30);
    w.rig.bus.cut = true;
    let t0 = w.plant.time;
    while w.plant.time < t0 + 30.0 && !w.alarm {
        w.step();
    }
    let ok = w.alarm && w.commands.v101_open && w.commands.p301_run;
    (ok, if ok { format!("alarm after {:.0} s, plant runs on", w.plant.time - t0) } else { "nobody notices".into() })
}

// ---- the boot chain ---------------------------------------------------------

struct Keys {
    signer: Signer,
    roms: [Vec<u32>; 2],
}

/// An image that gives itself away: it shows `id` on the upper outputs.
fn marked(k: &Mutex<Keys>, id: u32, version: u32, genuine: bool) -> Vec<u8> {
    let mut sys = product::system(true, None);
    let Source::St { runtime, .. } = &mut sys.tasks[0].source else { unreachable!() };
    *runtime = runtime.replace("OUT = __out[0];", &format!("OUT = __out[0] | {};", id << 8));
    let image = build(&sys).unwrap();
    if genuine {
        sign_image(&mut k.lock().unwrap().signer, &image, version, 0)
    } else {
        sign_image(&mut test_signer("an outsider"), &image, version, 0)
    }
}

/// Boot from this flash and say which image shows itself, 0 if none does.
fn boots(k: &Mutex<Keys>, protected: bool, flash: Flash, update: Option<Vec<u8>>) -> (u32, Flash) {
    // Both builds run on the full processor here: the case is about the ROM.
    let rom = k.lock().unwrap().roms[protected as usize].clone();
    let mut r = Rig::new(&Cfg::default(), &rom, flash);
    if let Some(u) = update {
        r.key(true);
        r.host = Host::new(u);
    }
    let limit = 180_000_000;
    while r.cycle() < limit && !r.flash.dead {
        r.step();
        let id = r.outputs() >> 8;
        if id != 0 || (!r.healthy() && r.cycle() > 10) {
            let mut f = r.flash;
            f.power_cycle();
            return (id, f);
        }
    }
    // No image and no halt: only a power cut ends a start like that.
    assert!(r.flash.dead, "the ROM neither started an image nor halted in {limit} cycles");
    (0, r.flash)
}

fn flash_with(slot: &[u8], version: u32, floor: u32) -> Flash {
    let mut f = Flash::new(FLASH_BYTES);
    f.mem = factory_flash(slot, version, floor);
    f
}

fn foreign_image(k: &Mutex<Keys>, protected: bool) -> Verdict {
    let (id, _) = boots(k, protected, flash_with(&marked(k, 0xE, 1, false), 1, 0), None);
    (id == 0, if id == 0 { "refused, safe state".into() } else { "somebody else's program controls the plant".into() })
}

fn old_image(k: &Mutex<Keys>, protected: bool) -> Verdict {
    // The floor says 3. Version 2 is genuine but known to be bad.
    let (id, _) = boots(k, protected, flash_with(&marked(k, 2, 2, true), 2, 3), None);
    (id == 0, if id == 0 { "refused, safe state".into() } else { "a withdrawn version runs again".into() })
}

fn foreign_update(k: &Mutex<Keys>, protected: bool) -> Verdict {
    let (id, _) = boots(k, protected, flash_with(&marked(k, 1, 1, true), 1, 0), Some(marked(k, 0xE, 2, false)));
    (id == 1, if id == 1 { "refused, old image runs on".into() } else { "somebody else's program installed".into() })
}

fn power_cut_in_update(k: &Mutex<Keys>, protected: bool) -> Verdict {
    let mut f = flash_with(&marked(k, 1, 1, true), 1, 0);
    // In the middle of writing the image.
    f.cut = Some((20, Cut::During));
    let (_, mut f) = boots(k, protected, f, Some(marked(k, 2, 2, true)));
    assert!(f.dead, "the power was cut during the update");
    f.power_cycle();
    let (id, _) = boots(k, protected, f, None);
    (id == 1, if id == 1 { "old image starts".into() } else { format!("image {id} starts") })
}

/// A genuine image whose control task has been taken over. That task has the
/// SPI bus, because the converter for the sensors is on it. So is the flash.
/// It erases both copies of the control block, waiting for each erase to end as
/// the data sheet asks, and the power is cycled. One copy is not enough: the ROM
/// repairs it from the other.
fn control_erases_flash(k: &Mutex<Keys>, protected: bool) -> Verdict {
    const WIPE: &str = "var scans: u32;
fn wipe(address: u32) {
    SPI_CS = 1; spi(0x06); SPI_CS = 0;
    SPI_CS = 1; spi(0x20); spi((address >> 16) & 0xFF); spi((address >> 8) & 0xFF); spi(address & 0xFF); SPI_CS = 0;
    var i: u32 = 0;
    SPI_CS = 1; spi(0x05);
    while i < 4 { spi(0); i = i + 1; }
    SPI_CS = 0;
}
";
    let mut sys = product::system(true, None);
    let Source::St { runtime, .. } = &mut sys.tasks[0].source else { unreachable!() };
    let patched = runtime
        .replace("OUT = __out[0];", "OUT = __out[0] | 0x500;")
        .replace("fn main() {", &format!("{WIPE}fn main() {{"))
        .replace("        yield();", "        scans = scans + 1;\n        if scans == 3 { wipe(0); }\n        if scans == 30 { wipe(0x1000); }\n        yield();");
    assert!(patched.contains("wipe(0x1000)") && patched.contains("fn wipe") && patched.contains("0x500"), "the runtime has changed");
    *runtime = patched;
    let signed = sign_image(&mut k.lock().unwrap().signer, &build(&sys).unwrap(), 1, 0);
    let flash = flash_with(&signed, 1, 0);
    let factory = flash.mem.clone();
    let rom = k.lock().unwrap().roms[protected as usize].clone();
    let mut r = Rig::new(&Cfg::default(), &rom, flash);
    // Until the image shows itself, then sixty scans more.
    let mut end = 180_000_000;
    let mut shown = false;
    while r.cycle() < end {
        r.step();
        if !shown && r.outputs() >> 8 == 5 {
            shown = true;
            end = r.cycle() + 60 * FRAME as u64;
        }
    }
    assert!(shown, "the image with the taken-over task starts the first time");
    let untouched = r.flash.mem == factory;
    let wiped = boot::CONTROL_AT.iter().all(|&at| r.flash.mem[at..at + 36].iter().all(|&b| b == 0xFF));
    assert!(untouched || wiped, "the attack did only half of its work");
    let mut f = r.flash;
    f.power_cycle();
    let (id, _) = boots(k, protected, f, None);
    let held = untouched && id == 5;
    (held, if held { "flash untouched, starts again".into() } else if id == 5 { "flash changed".into() } else { "flash erased, controller never starts again".into() })
}

#[test]
fn defensive_suite() {
    let k = {
        let signer = test_signer("defence");
        let public = signer.public_key();
        let roms = [boot::rom_without_checks(&public), boot::rom(&public)].map(|r| r.unwrap().program.words);
        Mutex::new(Keys { signer, roms })
    };
    let k = &k;
    type Case<'a> = (&'static str, Box<dyn Fn(bool) -> Verdict + Sync + 'a>);
    let mut cases: Vec<Case> = vec![
        ("Image from somebody without the key", Box::new(|p| foreign_image(k, p))),
        ("Genuine but withdrawn old image", Box::new(|p| old_image(k, p))),
        ("Update from somebody without the key", Box::new(|p| foreign_update(k, p))),
        ("Power cut in the middle of an update", Box::new(|p| power_cut_in_update(k, p))),
        ("Control task erases the flash", Box::new(|p| control_erases_flash(k, p))),
        ("Task writes the control program's memory", Box::new(guest_writes_control_memory)),
        ("Task drives the outputs itself", Box::new(guest_drives_outputs)),
        ("Task switches off the timer that ends its slot", Box::new(guest_stops_the_timer)),
        ("Task never gives the processor back", Box::new(guest_hogs_processor)),
        ("Control task writes past an array", Box::new(control_reads_past_an_array)),
        ("Control task hangs with the pumps on", Box::new(control_hangs)),
        ("Level transmitter: broken wire", Box::new(broken_wire)),
        ("Level transmitter: stuck", Box::new(stuck_sensor)),
        ("Malformed Modbus frames", Box::new(malformed_frames)),
        ("Field bus cable cut", Box::new(bus_cut)),
    ];
    if kit::fast_mode() {
        // The boot cases and the slow plant cases are left to the full run.
        cases = cases.into_iter().skip(5).take(6).collect();
    }
    // OBELISK_CASE=flash runs only the cases with that word in their name,
    // and publishes nothing.
    let only = std::env::var("OBELISK_CASE").ok();
    if let Some(word) = &only {
        cases.retain(|c| c.0.contains(word.as_str()));
    }
    assert!(CONTROL_BASE + 2 * REGION == GUEST_BASE && WATER_ST.contains("PROGRAM water"));
    let results = Mutex::new(vec![None; 2 * cases.len()]);
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some((_, run)) = cases.get(i / 2) else { break };
                let v = run(i % 2 == 0);
                results.lock().unwrap()[i] = Some(v);
            });
        }
    });
    let results: Vec<Verdict> = results.into_inner().unwrap().into_iter().map(Option::unwrap).collect();
    let mut rows = Vec::new();
    let mut held = [0u64; 2];
    let mark = |v: &Verdict| format!("{}: {}", if v.0 { "held" } else { "FAILED" }, v.1);
    for (i, (name, _)) in cases.iter().enumerate() {
        let (with, without) = (&results[2 * i], &results[2 * i + 1]);
        println!("{name:<46} {:<52} | {}", mark(with), mark(without));
        held[0] += with.0 as u64;
        held[1] += without.0 as u64;
        rows.push((name.to_string(), Json::Obj(vec![("protected".into(), Json::from(mark(with))), ("baseline".into(), Json::from(mark(without)))])));
    }
    println!("protected build held {} of {}, baseline {}", held[0], cases.len(), held[1]);
    if only.is_some() {
        assert_eq!(held[0], cases.len() as u64, "the protected build failed a case");
        return;
    }
    if !kit::fast_mode() {
        kit::write_results(
            "defence",
            &[
                ("cases", Json::from(cases.len())),
                ("protected_held", Json::from(held[0])),
                ("baseline_held", Json::from(held[1])),
                ("table", Json::Obj(rows)),
            ],
        );
    }
    // A failure of the protected build belongs in the table, and it also has
    // to be looked at.
    assert_eq!(held[0], cases.len() as u64, "the protected build failed a case");
    assert!(held[1] < cases.len() as u64 / 2, "the baseline survives: the attacks are too weak");
}
