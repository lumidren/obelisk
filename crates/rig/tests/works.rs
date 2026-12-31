//! The water plant run by the real firmware: signed image, boot ROM, kernel,
//! Structured Text, on the pipeline, through the pins.

use cistern::{Fault, Plant, LT201};
use firmware::boot::{factory_flash, rom, sign_image, test_signer, FLASH_BYTES};
use firmware::{build, product};
use menhir::flash::Flash;
use menhir::Cfg;
use rig::works::Works;
use rig::Rig;

#[test]
fn the_plant_runs() {
    let mut signer = test_signer("works");
    let rom = rom(&signer.public_key()).unwrap();
    let image = build(&product::system(true, None)).unwrap_or_else(|e| panic!("{e}"));
    for (n, t) in ["control", "diag"].iter().zip(&image.tasks) {
        println!("{n}: {} words", t.words);
    }
    let mut flash = Flash::new(FLASH_BYTES);
    flash.mem = factory_flash(&sign_image(&mut signer, &image, 1, 0), 1, 0);
    let mut w = Works::new(Rig::new(&Cfg::default(), &rom.program.words, flash), Plant::new(5));
    let minutes = kit::sized(3, 1);
    let mut started = None;
    let mut seen = 0u32;
    while w.plant.time < 60.0 * minutes as f64 {
        if let Some(rt) = w.step() {
            assert!(!matches!(rt.mmio_write, Some((0x1000_0010, _))), "halted at {:#x} with {:#x}", rt.pc, rt.mmio_write.unwrap().1);
        }
        let c = w.commands;
        seen |= c.v101_open as u32 | (c.p101_run as u32) << 1 | (c.p201_run as u32) << 2 | (c.p301_run as u32) << 3;
        if started.is_none() && c.p301_run {
            started = Some(w.rig.cycle());
        }
    }
    println!("pumps start at cycle {:?}; after {minutes} min raw {:.2} m, clear {:.2} m, chlorine {:.2} mg/l", started, w.plant.raw.level, w.plant.clear.level, w.plant.clear.concentration());
    assert!(w.rig.healthy() && !w.alarm);
    assert_eq!(w.plant.raw.spilled + w.plant.clear.spilled + w.plant.dry, 0.0);
    assert!(started.is_some());
    if kit::fast_mode() {
        return;
    }
    assert_eq!(seen, 15, "every output was used");

    // A transmitter wire breaks: the outputs that depend on it stop within
    // a second of plant time and the console says which.
    w.plant.sensors[LT201].fail(Fault::Open);
    let t0 = w.plant.time;
    while !w.alarm {
        w.step();
        assert!(w.plant.time < t0 + 5.0, "no alarm");
    }
    println!("alarm {:.1} s after the wire broke", w.plant.time - t0);
    assert!(!w.commands.p101_run && !w.commands.p301_run);
    while w.plant.time < t0 + 5.0 {
        w.step();
    }
    assert!(w.rig.host.heard.contains("t2f0"), "{:?}", w.rig.host.heard);
}
