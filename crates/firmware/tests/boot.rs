//! The boot ROM: what it starts, what it refuses, and what a power failure
//! does to it. Most tests run on the reference model of the processor, which
//! is fast; the last one runs the whole chain on the pipelined SoC, with the
//! flash and the console on the pins.

use firmware::boot::{self, *};
use iss::{Config, Io, Machine};
use kit::Json;
use lms::Signer;
use menhir::flash::{Cut, Flash};
use std::sync::{Mutex, OnceLock};

/// The devices the ROM uses, at register level.
struct Board {
    flash: Flash,
    selected: bool,
    spi: u8,
    key: bool,
    host: Host,
    halted: Option<u32>,
}

impl Io for Board {
    fn mmio_read(&mut self, addr: u32) -> u32 {
        match addr {
            0x1000_0004 => (self.key as u32) << 1,
            0x1000_0100 => self.host.say().map_or(1 << 31, u32::from),
            0x1000_0500 => self.spi as u32,
            _ => 0,
        }
    }
    fn mmio_write(&mut self, addr: u32, data: u32) {
        match addr {
            0x1000_0010 => self.halted = Some(data & 0xFFFF),
            0x1000_0100 => self.host.hear(data as u8),
            0x1000_0500 if self.selected => self.spi = self.flash.exchange(data as u8),
            0x1000_050C => {
                if self.selected && data & 1 == 0 {
                    self.flash.deselect();
                }
                self.selected = data & 1 == 1;
            }
            _ => {}
        }
    }
    fn mcycle(&mut self) -> u64 {
        0
    }
    fn mip(&mut self) -> u32 {
        0
    }
}

struct Keys {
    signer: Signer,
    public: Vec<u8>,
    rom: Vec<u32>,
}

/// One key and one ROM for all tests: making a key takes a moment.
fn keys() -> &'static Mutex<Keys> {
    static K: OnceLock<Mutex<Keys>> = OnceLock::new();
    K.get_or_init(|| {
        let signer = test_signer("boot tests");
        let public = signer.public_key();
        let rom = boot::rom(&public).unwrap_or_else(|e| panic!("{e}")).program.words;
        Mutex::new(Keys { signer, public, rom })
    })
}

/// A firmware that does nothing but report its version.
fn firmware(version: u32, words: usize) -> Vec<(u32, Vec<u32>)> {
    let code = format!("li a0, {version}\n li t0, 0x10000010\n sw a0, 0(t0)\nstop: j stop");
    let mut w = rvasm::assemble(&code, 0x8000_0000).unwrap().words;
    // Something to hash, in a second segment.
    let filler = (0..words as u32).map(|i| i.wrapping_mul(0x9E37_79B9) ^ version).collect();
    w.push(version);
    vec![(0x8000_0000, w), (0x8000_9000, filler)]
}

fn signed(version: u32, floor: u32) -> Vec<u8> {
    boot::sign(&mut keys().lock().unwrap().signer, &firmware(version, 300), 0x8000_0000, version, floor)
}

#[derive(Debug, PartialEq, Eq, Clone)]
enum Outcome {
    Runs(u32),
    Halts(u32),
    PowerLost,
}

struct Boot {
    flash: Flash,
    outcome: Outcome,
    heard: String,
    instructions: u64,
}

/// Switch the controller on with this flash. `offer` is what the host sends
/// if the key switch is on.
fn power_on(flash: Flash, offer: Option<&[u8]>) -> Boot {
    let rom = keys().lock().unwrap().rom.clone();
    let mut m = Machine::new(Config::default());
    m.load_rom(&rom);
    // RAM is not zero after power-on.
    for (i, w) in m.ram.iter_mut().enumerate() {
        *w = (i as u32).wrapping_mul(0x0101_4567) ^ 0xDEAD_BEEF;
    }
    let mut b = Board {
        flash,
        selected: false,
        spi: 0,
        key: offer.is_some(),
        host: Host::new(offer.unwrap_or(&[]).to_vec()),
        halted: None,
    };
    let mut n = 0u64;
    let mut in_ram = false;
    let outcome = loop {
        n += 1;
        assert!(n < 400_000_000, "the ROM does not finish; host heard {:?}", b.host.heard);
        let r = m.step(&mut b);
        assert!(r.trap.is_none(), "trap {:?} at {:#x}", r.trap, r.pc);
        in_ram |= m.pc >= 0x8000_0000;
        if b.flash.dead {
            break Outcome::PowerLost;
        }
        if let Some(code) = b.halted {
            break if in_ram { Outcome::Runs(code) } else { Outcome::Halts(code) };
        }
    };
    Boot { flash: b.flash, outcome, heard: b.host.heard, instructions: n }
}

fn flash(mem: Vec<u8>) -> Flash {
    let mut f = Flash::new(FLASH_BYTES);
    f.mem = mem;
    f
}

fn factory(version: u32, floor: u32) -> Flash {
    flash(factory_flash(&signed(version, floor), version, floor))
}

fn with_slot1(mut f: Flash, slot: &[u8]) -> Flash {
    f.mem[SLOT_AT[1]..SLOT_AT[1] + slot.len()].copy_from_slice(slot);
    f
}

fn record(pairs: &[(&str, Json)]) {
    if !kit::fast_mode() {
        kit::write_results("plinth", pairs);
    }
}

#[test]
fn a_signed_image_starts() {
    let b = power_on(factory(7, 0), None);
    println!("ROM {} words, {} instructions to boot a small image", keys().lock().unwrap().rom.len(), b.instructions);
    assert_eq!(b.outcome, Outcome::Runs(7));
    assert_eq!(b.heard, "");
    assert_eq!(b.flash.writes, 0, "a normal start writes nothing");
}

/// The ROM's own verifier on the RFC's numbers: the tree of test case 2 has
/// the ROM's parameter set (level 0 signs the 56-byte level 1 public key).
#[test]
fn the_rom_verifier_accepts_the_rfc_signature() {
    let v: std::collections::HashMap<&str, Vec<u8>> = include_str!("../../lms/tests/rfc8554.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| l.split_once(" = ").unwrap())
        .map(|(k, v)| (k, (0..v.len()).step_by(2).map(|i| u8::from_str_radix(&v[i..i + 2], 16).unwrap()).collect()))
        .collect();
    let steps = lms::verify_hss(&v["case2.public"], &v["case2.message"], &v["case2.signature"]).unwrap();
    let (public, message, signature) = &steps[0];
    // Drive the ROM's `verified` with a message that is not an image: replace
    // main, and hash the message instead of a header and a payload.
    let words = |b: &[u8]| b.chunks_exact(4).map(|c| u32::from_be_bytes(c.try_into().unwrap()).to_string()).collect::<Vec<_>>().join(", ");
    let key = format!("var KEY_I: [u32; 4] = [{}];\nvar KEY_ROOT: [u32; 8] = [{}];\nconst CHECKED: bool = true;", words(&public[8..24]), words(&public[24..]));
    let src = ROM_BAS[..ROM_BAS.find("fn main()").unwrap()].to_string();
    let (from, to) = (src.find("    i = 0;\n    while i < 16 { sha_word(swap(header[i]))").unwrap(), src.find("    sha_end();\n    // The digits").unwrap());
    let src = format!(
        "{}    i = 0;\n    while i < 14 {{ sha_word(message[i]); i = i + 1; }}\n{}fn main() -> u32 {{
    var i: u32 = 0;
    while i < 627 {{ sig[i] = given[i]; i = i + 1; }}
    trace(verified() as u32);
    // One bit of the message, then one bit of the signature.
    i = 0;
    while i < 627 {{ sig[i] = given[i]; i = i + 1; }}
    message[3] = message[3] ^ 0x100;
    trace(verified() as u32);
    message[3] = message[3] ^ 0x100;
    i = 0;
    while i < 627 {{ sig[i] = given[i]; i = i + 1; }}
    sig[600] = sig[600] ^ 1;
    trace(verified() as u32);
    return 0;\n}}\nvar message: [u32; 14] = [{}];\nvar given: [u32; 627] = [{}];\n",
        &src[..from],
        &src[to..],
        words(message),
        words(signature)
    );
    let opt = basalt::Options { level: basalt::Level::Machine, ..Default::default() };
    let c = basalt::compile_with(&src, &[SHA_BAS, &key], &opt).unwrap_or_else(|e| panic!("{e}"));
    struct T(Vec<u32>, bool);
    impl Io for T {
        fn mmio_read(&mut self, _: u32) -> u32 {
            0
        }
        fn mmio_write(&mut self, addr: u32, v: u32) {
            match addr {
                0x1000_0014 => self.0.push(v),
                _ => self.1 = true,
            }
        }
        fn mcycle(&mut self) -> u64 {
            0
        }
        fn mip(&mut self) -> u32 {
            0
        }
    }
    let mut m = Machine::new(Config::default());
    m.load_rom(&c.program.words);
    let mut io = T(vec![], false);
    while !io.1 {
        assert!(m.step(&mut io).trap.is_none());
    }
    assert_eq!(io.0, vec![1, 0, 0], "valid, changed message, changed signature");
}

#[test]
fn a_changed_image_is_refused() {
    let good = signed(7, 0);
    let mut tried = 0;
    // One bit anywhere in the header, the signature or the payload.
    let step = if kit::fast_mode() { 131 } else { 11 };
    let mut places: Vec<usize> = (0..64).chain((64..64 + 2508).step_by(step)).chain((PAYLOAD_AT..good.len()).step_by(step)).collect();
    places.push(good.len() - 1);
    let bad = std::thread::scope(|scope| {
        let work: Vec<_> = places
            .chunks(places.len().div_ceil(4))
            .map(|part| {
                let good = &good;
                scope.spawn(move || {
                    let mut bad = Vec::new();
                    for &at in part {
                        let mut slot = good.clone();
                        slot[at] ^= 1 << (at % 8);
                        let b = power_on(flash(factory_flash(&slot, 7, 0)), None);
                        // Slot 1 is blank: reason 1. Slot 0: header or signature.
                        if !matches!(b.outcome, Outcome::Halts(0x5011 | 0x5021 | 0x5031)) {
                            bad.push((at, b.outcome));
                        }
                    }
                    bad
                })
            })
            .collect();
        work.into_iter().flat_map(|w| w.join().unwrap()).collect::<Vec<_>>()
    });
    assert!(bad.is_empty(), "started or misreported: {bad:?}");
    tried += places.len();
    // The space between signature and payload is not part of the image.
    let mut slot = good.clone();
    slot[PAYLOAD_AT - 1] ^= 1;
    assert_eq!(power_on(flash(factory_flash(&slot, 7, 0)), None).outcome, Outcome::Runs(7));
    record(&[("changed_images_refused", Json::from(tried))]);
}

#[test]
fn an_image_signed_by_somebody_else_is_refused() {
    let mut other = test_signer("somebody else");
    let slot = boot::sign(&mut other, &firmware(7, 300), 0x8000_0000, 7, 0);
    assert_eq!(power_on(flash(factory_flash(&slot, 7, 0)), None).outcome, Outcome::Halts(0x5031));
    let mut unsigned = signed(7, 0);
    unsigned[64..64 + 2508].fill(0);
    assert_eq!(power_on(flash(factory_flash(&unsigned, 7, 0)), None).outcome, Outcome::Halts(0x5031));
    // The public key is what makes the difference.
    assert_ne!(other.public_key(), keys().lock().unwrap().public);
}

/// Headers that lie about addresses and lengths, with a genuine signature:
/// the checks must hold on their own.
#[test]
fn a_signed_header_that_does_not_fit_is_refused() {
    let base = firmware(7, 8);
    let cases: Vec<(&str, usize, u32)> = vec![
        ("entry in ROM", 3, 0x100),
        ("entry in the ROM's RAM", 3, 0x8001_E000),
        ("entry not aligned", 3, 0x8000_0002),
        ("no segments", 4, 0),
        ("five segments", 4, 5),
        ("length does not add up", 5, 4),
        ("segment in the ROM's RAM", 6, 0x8001_DFF8),
        ("segment over a device", 6, 0x1000_0000),
        ("segment not aligned", 6, 0x8000_0001),
        ("segment length wraps", 7, 0xFFFF_FFFC),
        ("magic", 0, 0),
    ];
    for (what, word, value) in cases {
        let (mut header, payload) = pack(&base, 0x8000_0000, 7, 0);
        header[4 * word..4 * word + 4].copy_from_slice(&value.to_le_bytes());
        let sig = keys().lock().unwrap().signer.sign(&[&header[..], &payload].concat()).unwrap();
        let slot = assemble_slot(&header, &sig, &payload);
        assert_eq!(power_on(flash(factory_flash(&slot, 7, 0)), None).outcome, Outcome::Halts(0x5011), "{what}");
    }
}

/// Claim C11.
#[test]
fn an_old_image_is_refused() {
    let old = signed(4, 0);
    // Below the floor: refused at boot even though the signature is genuine.
    let mut f = flash(factory_flash(&old, 4, 5));
    assert_eq!(power_on(f.clone(), None).outcome, Outcome::Halts(0x5021));
    // Every refusal that is asserted here is counted.
    let mut refused = 1u64;
    // It is not a way back either: slot 1 is tried, slot 0 stays refused.
    f = with_slot1(f, &signed(6, 0));
    assert_eq!(power_on(f, None).outcome, Outcome::Runs(6));
    refused += 1;

    // As an update: not newer than what runs, so refused, and nothing changes.
    for (version, expect) in [(4, "E2"), (6, "E2"), (7, "E2"), (8, "K")] {
        let b = power_on(factory(7, 5), Some(&signed(version, 0)));
        assert!(b.heard.ends_with(expect), "version {version}: {}", b.heard);
        assert_eq!(b.outcome, Outcome::Runs(version.max(7)), "version {version}");
        refused += (expect == "E2") as u64;
    }
    // An update that raises the floor closes the way back for good.
    let b = power_on(factory(7, 0), Some(&signed(8, 8)));
    assert_eq!(b.outcome, Outcome::Runs(8));
    let mut f = b.flash;
    f.mem[SLOT_AT[1] + PAYLOAD_AT] ^= 1;
    assert_eq!(power_on(f, None).outcome, Outcome::Halts(0x5023), "slot 0 too old, slot 1 damaged");
    record(&[("old_images_refused", Json::from(refused))]);
    // Without raising it, the old image is still there as a fallback.
    let mut f = power_on(factory(7, 0), Some(&signed(8, 7))).flash;
    f.mem[SLOT_AT[1] + PAYLOAD_AT] ^= 1;
    assert_eq!(power_on(f, None).outcome, Outcome::Runs(7));
}

#[test]
fn a_bad_update_changes_nothing() {
    let good = signed(8, 0);
    let mut changed = good.clone();
    changed[PAYLOAD_AT + 100] ^= 4;
    for (what, offer, answer) in [
        ("changed image", changed, "E3"),
        ("too short", good[..100].to_vec(), "E4"),
        ("cut off", good[..good.len() - 40].to_vec(), "E3"),
        ("too long", vec![0; 0x2_0001], "E4"),
        ("noise", (0..5000u32).map(|i| (i * i >> 3) as u8).collect(), "E1"),
    ] {
        let b = power_on(factory(7, 0), Some(&offer));
        assert!(b.heard.ends_with(answer), "{what}: {}", b.heard);
        assert_eq!(b.outcome, Outcome::Runs(7), "{what}");
        assert_eq!(power_on(b.flash, None).outcome, Outcome::Runs(7), "{what}, next start");
    }
    // The key is on but nobody is there.
    let b = power_on(factory(7, 0), Some(&[]));
    assert_eq!(b.outcome, Outcome::Runs(7));
}

#[test]
fn an_update_never_overwrites_the_last_image_that_works() {
    // Version 8 is active in slot 1 but damaged; version 7 in slot 0 runs.
    let mut f = power_on(factory(7, 0), Some(&signed(8, 0))).flash;
    f.mem[SLOT_AT[1] + PAYLOAD_AT] ^= 1;
    assert_eq!(power_on(f.clone(), None).outcome, Outcome::Runs(7));
    let before = f.mem[SLOT_AT[0]..SLOT_AT[0] + 0x2000].to_vec();
    let b = power_on(f, Some(&signed(9, 0)));
    assert_eq!(b.outcome, Outcome::Runs(9));
    assert_eq!(b.flash.mem[SLOT_AT[0]..SLOT_AT[0] + 0x2000], before[..], "slot 0 was not touched");
}

/// Claim C12: cut the power at every write of an update, before, during and
/// after it. The controller always starts, with the old image or the new
/// one, and the update can be repeated.
#[test]
fn power_may_fail_at_any_write() {
    let new = signed(8, 0);
    let start = factory(7, 0);
    // Also from a flash that has been through updates, so that both control
    // blocks and both slots are in use.
    let used = power_on(power_on(factory(5, 0), Some(&signed(6, 0))).flash, Some(&signed(7, 0))).flash;
    let rounds = kit::sized(5, 1);
    let mut cases = Vec::new();
    for (name, f) in [("fresh", &start), ("used", &used)] {
        let whole = power_on(f.clone(), Some(&new));
        assert_eq!(whole.outcome, Outcome::Runs(8));
        let writes = whole.flash.writes - f.writes;
        for n in 0..writes {
            cases.push((name, f, n, Cut::Before, 0));
            cases.push((name, f, n, Cut::After, 0));
            for round in 0..rounds {
                cases.push((name, f, n, Cut::During, round));
            }
        }
    }
    if kit::fast_mode() {
        cases = cases.into_iter().step_by(4).collect();
    }
    let results: Vec<(u32, bool)> = std::thread::scope(|scope| {
        let work: Vec<_> = (0..4)
            .map(|lane| {
                let (cases, new) = (&cases, &new);
                scope.spawn(move || {
                    let mut out = Vec::new();
                    for (name, f, n, how, round) in cases.iter().skip(lane).step_by(4) {
                        let mut f = (*f).clone();
                        // A different partial write each round.
                        for _ in 0..*round {
                            f.shake();
                        }
                        f.cut = Some((f.writes + n, *how));
                        let mut b = power_on(f, Some(new));
                        assert_eq!(b.outcome, Outcome::PowerLost);
                        b.flash.power_cycle();
                        let what = format!("{name} flash, write {n}, {how:?}, round {round}");
                        let again = power_on(b.flash.clone(), None);
                        let Outcome::Runs(v) = again.outcome else { panic!("{what}: {:?}", again.outcome) };
                        assert!(v == 7 || v == 8, "{what}: version {v}");
                        // Repeat the update, or find it already done.
                        let last = power_on(again.flash, Some(new));
                        assert_eq!(last.outcome, Outcome::Runs(8), "{what}: repeated update, {}", last.heard);
                        out.push((v, last.heard.ends_with('K')));
                    }
                    out
                })
            })
            .collect();
        work.into_iter().flat_map(|w| w.join().unwrap()).collect()
    });
    let new_runs = results.iter().filter(|r| r.0 == 8).count();
    println!("{} power cuts: {} start the old image, {new_runs} the new one", results.len(), results.len() - new_runs);
    assert!(new_runs >= 1, "a cut after the last write leaves the new image");
    record(&[
        ("power_cuts", Json::from(results.len())),
        ("power_cuts_old_image", Json::from(results.len() - new_runs)),
        ("power_cuts_new_image", Json::from(new_runs)),
        ("power_cuts_no_image", Json::from(0u64)),
    ]);
}

/// The controller is reset, without losing power, while the flash is still
/// erasing. The next update must not be spoiled by that.
#[test]
fn a_reset_may_catch_the_flash_busy() {
    let new = signed(8, 0);
    let mut f = factory(7, 0);
    f.cut = Some((0, Cut::During));
    f.busy_reads = 40;
    let mut b = power_on(f, Some(&new));
    // The chip stays powered: it is busy, and its erase completes.
    b.flash.dead = false;
    b.flash.cut = None;
    b.flash.mem[SLOT_AT[1]..SLOT_AT[1] + 4096].fill(0xFF);
    // Whatever is programmed before the next erase lands on this byte. It is
    // part of the magic number, so it must not be lost.
    assert_ne!(new[0], 0);
    b.flash.mem[SLOT_AT[1]] = 0;
    let b = power_on(b.flash, Some(&new));
    assert_eq!(b.outcome, Outcome::Runs(8), "{}", b.heard);
}

#[test]
fn damaged_control_blocks() {
    let f = power_on(factory(7, 0), Some(&signed(8, 0))).flash;
    for at in CONTROL_AT {
        let mut f = f.clone();
        f.mem[at + 5] ^= 0x20;
        let b = power_on(f, None);
        assert_eq!(b.outcome, Outcome::Runs(8), "copy at {at:#x}");
        // The start repaired it, and the next one has nothing left to do.
        assert_eq!(b.flash.mem[..36], b.flash.mem[0x1000..0x1000 + 36]);
        let again = power_on(b.flash.clone(), None);
        assert_eq!((again.outcome, again.flash.writes), (Outcome::Runs(8), b.flash.writes));
    }
    let mut both = f;
    both.mem[8] ^= 1;
    both.mem[0x1000 + 8] ^= 1;
    assert_eq!(power_on(both, None).outcome, Outcome::Halts(0x50FF));
    assert_eq!(power_on(Flash::new(FLASH_BYTES), None).outcome, Outcome::Halts(0x50FF), "blank flash");
}

/// Claim C11. Version 7 is still in slot 0. Version 8 raised the floor to 8
/// and is made unusable, so that the ROM has every reason to start 7. One
/// flipped bit in either control block must not let it.
fn no_way_back(f: &Flash, step: usize) -> (usize, Vec<String>) {
    let (mut tried, mut bad) = (0, Vec::new());
    for copy in CONTROL_AT {
        for at in (0..36).step_by(step) {
            let mut f = f.clone();
            f.mem[copy + at] ^= 1 << (at % 8);
            f.mem[SLOT_AT[1] + PAYLOAD_AT] ^= 1;
            let b = power_on(f, None);
            tried += 1;
            if b.outcome != Outcome::Halts(0x5023) {
                bad.push(format!("bit at {:#x}: {:?}", copy + at, b.outcome));
            }
        }
    }
    (tried, bad)
}

#[test]
fn a_raised_floor_survives_damage_to_either_copy() {
    let done = power_on(factory(7, 0), Some(&signed(8, 8)));
    assert!(done.heard.ends_with('K'));
    let (tried, bad) = no_way_back(&done.flash, kit::sized(1, 5) as usize);
    assert!(bad.is_empty(), "{bad:?}");
    record(&[("floor_damaged_copies", Json::from(tried))]);
}

/// The same after the power was cut at any write of the update, and cut a
/// second time at any write with which the next start finishes it. As soon as
/// version 8 has run once, the floor holds.
#[test]
fn a_raised_floor_survives_power_cuts() {
    let new = signed(8, 8);
    let start = factory(7, 0);
    let writes = power_on(start.clone(), Some(&new)).flash.writes;
    let hows = [Cut::Before, Cut::During, Cut::After];
    let (mut cuts, mut finished) = (0, 0);
    // The last page of the image, then the control blocks: two erases and two
    // programs.
    for n in writes - 5..writes {
        for how in hows {
            let mut f = start.clone();
            f.cut = Some((n, how));
            let mut b = power_on(f, Some(&new));
            assert_eq!(b.outcome, Outcome::PowerLost);
            b.flash.power_cycle();
            let repaired = power_on(b.flash.clone(), None);
            let repairs = repaired.flash.writes - b.flash.writes;
            let mut ends = vec![(format!("write {n} {how:?}"), repaired)];
            for m in 0..repairs {
                for again in hows {
                    let mut f = b.flash.clone();
                    f.cut = Some((f.writes + m, again));
                    let mut c = power_on(f, None);
                    assert_eq!(c.outcome, Outcome::PowerLost);
                    c.flash.power_cycle();
                    ends.push((format!("write {n} {how:?}, then repair write {m} {again:?}"), power_on(c.flash, None)));
                }
            }
            for (what, end) in ends {
                cuts += 1;
                match end.outcome {
                    // The update had not taken effect: the old floor is right.
                    Outcome::Runs(7) => assert_eq!(end.flash.mem[12], 0, "{what}"),
                    Outcome::Runs(8) => {
                        finished += 1;
                        let (_, bad) = no_way_back(&end.flash, 17);
                        assert!(bad.is_empty(), "{what}: {bad:?}");
                    }
                    other => panic!("{what}: {other:?}"),
                }
            }
        }
    }
    println!("{cuts} power cuts around the control blocks, {finished} with the new floor in force");
    assert!(finished > 0 && finished < cuts);
    record(&[("floor_power_cuts", Json::from(cuts as u64))]);
}
