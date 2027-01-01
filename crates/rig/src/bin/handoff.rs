//! Writes what an FPGA engineer needs: the whole chip as Verilog with its boot
//! ROM, a flash chip's contents with the signed firmware, and a recording of
//! every pin to compare another simulator, or real hardware, against.
//!
//! ```text
//! handoff <folder> [cycles]
//! ```
//!
//! The recording is the controller running the water plant from power-on. A
//! line is written when a pin changes: the cycle, the input pins and the
//! output pins during that cycle, all in hex. `fpga/obelisk_top.v` has the
//! same pins.

use cistern::Plant;
use firmware::boot::{factory_flash, rom, sign_image, test_signer, FLASH_BYTES};
use firmware::{build, product};
use menhir::flash::Flash;
use menhir::Cfg;
use quarry::verilog;
use rig::works::{Works, START};
use rig::Rig;
use std::fmt::Write;
use std::path::Path;

/// Pins in the order of the recording, highest bit first, with their widths
/// on the board. The chip has more digital inputs and outputs than the board.
const INPUTS: [(&str, u32); 5] = [("key", 1), ("gpio_in", 4), ("rs485_rx", 1), ("spi_miso", 1), ("uart0_rx", 1)];
const OUTPUTS: [(&str, u32); 9] =
    [("out_pins", 6), ("wdt_heartbeat", 1), ("healthy", 1), ("rs485_de", 1), ("rs485_tx", 1), ("spi_cs_n", 2), ("spi_mosi", 1), ("spi_sclk", 1), ("uart0_tx", 1)];

/// Long enough to check the signature, start the kernel and open the valve,
/// which happens after 21 million cycles.
const CYCLES: u64 = 22_000_000;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cycles = args.get(1).map_or(Some(CYCLES), |s| s.parse::<u64>().ok());
    let (Some(dir), Some(cycles)) = (args.first(), cycles) else {
        eprintln!("usage: handoff <folder> [cycles]");
        std::process::exit(2);
    };
    let dir = Path::new(dir);
    std::fs::create_dir_all(dir).expect("the folder can be made");
    let write = |name: &str, bytes: &[u8]| {
        std::fs::write(dir.join(name), bytes).unwrap_or_else(|e| panic!("cannot write {name}: {e}"));
        println!("wrote {} ({} bytes)", dir.join(name).display(), bytes.len());
    };

    // TEST KEY: the ROM trusts a key that anybody can read in this repository.
    let mut signer = test_signer("handoff");
    let rom = rom(&signer.public_key()).expect("the boot ROM compiles");
    let image = build(&product::system(true, None)).unwrap_or_else(|e| panic!("{e}"));
    let contents = factory_flash(&sign_image(&mut signer, &image, 1, 0), 1, 0);

    let cfg = Cfg::default();
    let chip = verilog::emit(&menhir::build(&cfg, &rom.program.words));
    write("obelisk.v", chip.text.as_bytes());
    for (name, text) in &chip.files {
        write(name, text.as_bytes());
    }
    write("flash.bin", &contents);

    let mut flash = Flash::new(FLASH_BYTES);
    flash.mem = contents;
    let mut w = Works::new(Rig::new(&cfg, &rom.program.words, flash), Plant::new(1));
    w.buttons = START;
    let design = w.rig.soc.design.clone();
    let inputs = INPUTS.map(|(n, bits)| (design.input(n).unwrap_or_else(|| panic!("no input {n}")), bits));
    let outputs = OUTPUTS.map(|(n, bits)| (design.outputs.iter().position(|p| p.name == n).unwrap_or_else(|| panic!("no output {n}")), bits));
    let mut text = String::new();
    let mut last = None;
    for cycle in 0..cycles {
        w.before_edge();
        let pack = |v: u64, (x, bits): (u64, u32)| v << bits | x & ((1 << bits) - 1);
        let i = inputs.iter().map(|&(p, b)| (w.rig.soc.sim.input(p), b)).fold(0, pack);
        w.rig.step();
        let o = outputs.iter().map(|&(p, b)| (w.rig.soc.last_out(p), b)).fold(0, pack);
        if last != Some((i, o)) {
            writeln!(text, "{cycle:x} {i:x} {o:x}").unwrap();
            last = Some((i, o));
        }
    }
    // The end, so that a reader knows how long the last state lasted.
    let (i, o) = last.unwrap_or_default();
    writeln!(text, "{cycles:x} {i:x} {o:x}").unwrap();
    write("pins.txt", text.as_bytes());
    println!("{cycles} cycles, {} changes; the outputs ended as {:06b}", text.lines().count() - 1, w.rig.outputs() & 0x3F);
    if cycles >= CYCLES {
        assert!(w.commands.v101_open, "the valve never opened in the recording");
    }
}
