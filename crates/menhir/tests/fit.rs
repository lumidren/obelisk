//! Does the chip fit the block RAM of the FPGA on the board's module?
//!
//! Counted from the finished design, not from a plan: every memory with a
//! synchronous read goes to block RAM. A block of 36 Kbit is 1024 words of 36
//! bits with two ports. A memory that is never written can use both ports for
//! reading. One that is written needs a port for that, so each further read
//! address at the same time needs a copy. Memories that are read without a
//! clock (registers, FIFOs) cannot be block RAM; they go to logic.
//!
//! Strength: own-check. A synthesis tool may do better or worse.

use kit::Json;
use menhir::Cfg;

/// XC7A100T: 4860 Kbit of block RAM, as the manual of the module says.
const BLOCKS: u32 = 4860 / 36;

#[test]
fn the_chip_fits_the_block_ram_of_the_module() {
    let d = menhir::build(&Cfg::default(), &[0]);
    let (mut blocks, mut bits, mut single) = (0, 0u64, 0);
    for m in &d.mems {
        let clocked = m.rports.iter().filter(|p| p.en.is_some()).count() as u32;
        let free = m.rports.len() as u32 - clocked;
        assert!(clocked == 0 || free == 0, "{}: read both ways", m.name);
        if clocked == 0 {
            println!("{:<6} {:>6} x {:<2} in logic", m.name, m.depth, m.w);
            continue;
        }
        assert!(m.w <= 36, "{}: wider than a block", m.name);
        let one = m.depth.div_ceil(1024);
        let copies = if m.wports.is_empty() { clocked.div_ceil(2) } else { clocked };
        println!("{:<6} {:>6} x {:<2} {clocked} reads, {} writes: {copies} x {one} blocks", m.name, m.depth, m.w, m.wports.len());
        blocks += copies * one;
        single += one;
        bits += m.depth as u64 * m.w as u64;
    }
    println!("{blocks} of {BLOCKS} blocks of 36 Kbit");
    assert!(blocks <= BLOCKS, "needs {blocks} blocks, the module has {BLOCKS}");
    // The first choice, the Cmod A7 with an XC7A35T, has 1800 Kbit.
    assert!(blocks > 1800 / 36);
    if !kit::fast_mode() {
        kit::write_results(
            "fit",
            &[
                ("blocks_used", Json::from(blocks)),
                ("blocks_there", Json::from(BLOCKS)),
                ("percent", Json::from(format!("{:.0}", 100.0 * blocks as f64 / BLOCKS as f64))),
                ("blocks_without_copies", Json::from(single)),
                ("memory_bits", Json::from(bits)),
            ],
        );
    }
}
