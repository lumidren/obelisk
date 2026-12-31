//! From power-on to the control loop, on the pipeline, through the pins.

use firmware::boot::{factory_flash, rom, sign_image, test_signer, Host, FLASH_BYTES};
use firmware::{build, device, Channel, Source, System, Task};
use kit::Json;
use menhir::flash::Flash;
use menhir::Cfg;
use rig::Rig;

const FRAME: u32 = 100_000;

/// A control task that shows `id` and a counter on the outputs.
fn system(id: u32) -> System {
    let control = format!(
        "reg OUT: u32 @ 0x10000700;\nvar n: u32;\nvar m: [u32; 2];
fn main() {{ while true {{ n = n + 1; OUT = ({id} << 12) | (n & 0xFFF); m[0] = n; send(0, m); yield(); }} }}"
    );
    let task = |name, src: String, base, devices| Task { name, source: Source::Basalt(src), base, code_size: 0x4000, data_size: 0x4000, devices };
    System {
        tasks: vec![
            task("control", control, 0x8000_8000, vec![device::OUT]),
            task("guest", "var m: [u32; 2]; fn main() { while true { receive(0, m); } }".into(), 0x8001_0000, vec![device::UART0]),
        ],
        control: 0,
        frame: FRAME,
        margin: 4_000,
        slots: vec![(0, 0), (1, 40_000)],
        channels: vec![Channel { from: 0, to: 1, words: 2 }],
        safe_word: 0,
        bounds_checks: true,
        tags: true,
        pmp: true,
    }
}

/// Run until the control loop has made `scans` outputs. Returns the cycle of
/// each output and the value of the last.
fn until_running(r: &mut Rig, scans: usize, limit: u64) -> (Vec<u64>, u32) {
    let mut at = Vec::new();
    let mut last = 0;
    while at.len() < scans {
        assert!(r.cycle() < limit, "not running after {limit} cycles; console said {:?}", r.host.heard);
        let Some(rt) = r.step() else { continue };
        if let Some((addr, v)) = rt.mmio_write {
            assert_ne!(addr, 0x1000_0010, "halted with {v:#x} at {:#x}", rt.pc);
            if addr == 0x1000_0700 {
                at.push(rt.cycle);
                last = v;
            }
        }
    }
    (at, last)
}

#[test]
fn power_on_update_restart() {
    let mut signer = test_signer("chain test");
    let rom = rom(&signer.public_key()).unwrap();
    let old = sign_image(&mut signer, &build(&system(1)).unwrap(), 1, 0);
    let new = sign_image(&mut signer, &build(&system(2)).unwrap(), 2, 0);
    let mut flash = Flash::new(FLASH_BYTES);
    flash.mem = factory_flash(&old, 1, 0);

    // A normal start.
    let mut r = Rig::new(&Cfg::default(), &rom.program.words, flash);
    let (at, last) = until_running(&mut r, 5, 60_000_000);
    println!("{} byte image, first output after {} cycles", old.len(), at[0]);
    assert_eq!(last >> 12, 1);
    // The first scan also runs the start-up code of the task.
    assert!(at[1..].windows(2).all(|w| w[1] - w[0] == FRAME as u64), "outputs exactly one frame apart: {at:?}");
    r.step();
    assert_eq!(r.outputs(), last, "on the pins one cycle after the write");
    assert!(r.healthy());
    if kit::fast_mode() {
        return;
    }
    kit::write_results("rig", &[("image_bytes", Json::from(old.len())), ("boot_cycles", Json::from(at[0]))]);

    // Switch off, turn the key, switch on: the update goes over the console
    // and the new version runs.
    r.flash.power_cycle();
    let mut r = Rig::new(&Cfg::default(), &rom.program.words, r.flash);
    r.key(true);
    r.host = Host::new(new);
    let (_, last) = until_running(&mut r, 2, 200_000_000);
    assert!(r.host.accepted(), "{}", r.host.heard);
    assert_eq!(last >> 12, 2, "the new version runs");

    // And it is still there after another start without the key.
    r.flash.power_cycle();
    let mut r = Rig::new(&Cfg::default(), &rom.program.words, r.flash);
    let (_, last) = until_running(&mut r, 2, 60_000_000);
    assert_eq!(last >> 12, 2);
}
