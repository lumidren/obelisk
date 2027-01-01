//! Claim C15, second half: the field bus on the wires. The real firmware runs
//! on the pipeline, the stations answer bit by bit, and every kind of
//! malformed reply is put on the line in their place. Nothing of it may reach
//! the process image of the control program.

use cistern::Plant;
use firmware::{build, product, Image};
use kit::Json;
use menhir::flash::Flash;
use menhir::Cfg;
use rig::bus::{MALFORMED, TEMPTING};
use rig::works::{Works, INTAKE, PANEL, PANEL_DISPLAY, PANEL_TARGET};
use rig::Rig;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

const FRAME: u64 = product::FRAME as u64;
/// What the operator asks for, and what the process image then holds.
const TARGET: u32 = 65;

struct Bench {
    w: Works,
    image: Image,
}

impl Bench {
    /// The controller started, the bus in operation.
    fn new(protected: bool) -> Bench {
        let image = build(&product::system(protected, None)).unwrap_or_else(|e| panic!("{e}"));
        let cfg = if protected { Cfg::default() } else { Cfg::default().baseline() };
        let jump = rvasm::assemble("li t0, 0x80000000\n jr t0", 0).unwrap();
        let mut rig = Rig::new(&cfg, &jump.words, Flash::new(4096));
        for (i, &w) in image.words.iter().enumerate() {
            rig.soc.sim.mem_poke(rig.soc.ram, i, w as u64);
        }
        let mut b = Bench { w: Works::new(rig, Plant::new(3)), image };
        b.w.rig.bus.stations[PANEL].holding[PANEL_TARGET] = TARGET as u16;
        b.frames(30, |_| {});
        assert_eq!((b.input(8), b.input(10)), (3, TARGET), "both stations answer");
        b
    }

    fn frames(&mut self, n: u64, mut each: impl FnMut(&Bench)) {
        for _ in 0..n {
            for _ in 0..FRAME {
                self.w.step();
            }
            each(self);
        }
    }

    fn word(&self, task: usize, name: &str, i: u32) -> u32 {
        self.w.rig.soc.ram_word(self.image.tasks[task].global(name).unwrap_or_else(|| panic!("no {name}")).addr + 4 * i)
    }

    /// A word of the control program's input image.
    fn input(&self, i: u32) -> u32 {
        self.word(0, "__in", i)
    }

    /// Replies the communication task threw away, and those it took.
    fn counted(&self) -> (u32, u32) {
        ((1..8).map(|i| self.word(2, "refused", i)).sum(), self.word(2, "refused", 0))
    }
}

#[test]
fn target_position_and_display_go_over_the_bus() {
    let mut b = Bench::new(true);
    b.frames(90, |_| {});
    let panel = &b.w.rig.bus.stations[PANEL];
    let shown = &panel.holding[PANEL_DISPLAY..];
    let mm = |v: f64| (1000.0 * v) as i32;
    for (shown, level) in [(shown[0], b.w.plant.raw.level), (shown[1], b.w.plant.clear.level)] {
        assert!((shown as i32 - mm(level)).abs() < 25, "panel shows {shown} mm, the level is {} mm", mm(level));
    }
    // The dosing pump strokes faster than the display is written.
    assert_eq!(shown[3] as u32 & !4, b.w.rig.outputs() & !4, "outputs on the display");
    assert_eq!(shown[4], 0, "nothing is wrong");
    assert_eq!(b.input(9), 1000, "V-101 is open");
    assert_eq!(b.word(0, "target", 0), TARGET * 65536 / 100, "0.65 in Q16.16");
    let (bad, good) = b.counted();
    assert_eq!(bad, 0);
    println!("{good} exchanges in {} frames", b.w.rig.cycle() / FRAME);
    assert!(good as u64 >= b.w.rig.bus.replies - 1);

    // A target that makes no sense arrives, and is ignored by the program.
    b.w.rig.bus.stations[PANEL].holding[PANEL_TARGET] = 500;
    b.frames(20, |_| {});
    assert_eq!((b.input(10), b.word(0, "target", 0)), (500, TARGET * 65536 / 100));

    // V-101 sticks: twenty seconds later there is an alarm for it.
    if !kit::fast_mode() {
        b.w.rig.bus.stations[INTAKE].input[0] = 0;
        b.w.rig.bus.spoil = Some(|r, _| {
            let mut f = r[..r.len() - 2].to_vec();
            if f[1] == 4 {
                f[3..5].fill(0);
            }
            vec![rig::bus::Piece::Bytes(cistern::modbus::sealed(f))]
        });
        let t0 = b.w.plant.time;
        while !b.w.alarm {
            b.frames(1, |_| {});
            assert!(b.w.plant.time < t0 + 30.0, "no alarm for the valve");
        }
        assert!(b.w.plant.time > t0 + 19.0);
        assert_eq!(b.word(0, "__out", 2), 16);
    }
}

/// How a kind of bad reply went.
struct Outcome {
    replies: u64,
    /// Values from a bad reply that reached the process image.
    reached: bool,
}

fn attack(protected: bool, kind: usize, frames: u64) -> Outcome {
    let (name, spoil) = MALFORMED[kind];
    let mut b = Bench::new(protected);
    let before = b.counted();
    let sent = b.w.rig.bus.replies;
    b.w.rig.bus.spoil = Some(spoil);
    let mut reached = false;
    b.frames(frames, |b| {
        reached |= b.input(10) != TARGET || b.input(9) == TEMPTING[1] as u32;
        reached |= b.word(0, "target", 0) != TARGET * 65536 / 100;
    });
    let replies = b.w.rig.bus.replies - sent;
    if protected {
        let after = b.counted();
        // The first reply may have been under way already.
        assert!(after.1 - before.1 <= 1, "{name}: {} replies were taken", after.1 - before.1);
        assert!(after.0 - before.0 >= replies as u32 - 2, "{name}: {replies} sent, {} thrown away", after.0 - before.0);
        assert_eq!(b.word(0, "__in", 8), 0, "{name}: both stations count as lost");
        assert!(b.w.rig.healthy());
    }
    Outcome { replies, reached }
}

#[test]
fn malformed_frames_never_reach_the_control_program() {
    let frames = kit::sized(150, 40);
    let kinds: Vec<usize> = (0..MALFORMED.len()).step_by(kit::sized(1, 5) as usize).collect();
    let results = Mutex::new(Vec::new());
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(&kind) = kinds.get(i / 2) else { break };
                let o = attack(i % 2 == 0, kind, if i % 2 == 0 { frames } else { 40 });
                results.lock().unwrap().push((i, o));
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|r| r.0);
    let (mut replies, mut through) = (0, 0);
    for r in results.chunks(2) {
        let (with, without) = (&r[0].1, &r[1].1);
        println!("{:<42} {:>4} replies  {}", MALFORMED[kinds[r[0].0 / 2]].0, with.replies, if without.reached { "the baseline takes it" } else { "the baseline is not fooled either" });
        assert!(!with.reached, "{} got through", MALFORMED[kinds[r[0].0 / 2]].0);
        replies += with.replies;
        through += without.reached as u64;
    }
    println!("{replies} malformed replies on the wire, none got through; {through} of {} kinds get through on the baseline", kinds.len());
    assert!(through as usize > kinds.len() / 2, "the bad frames are not tempting enough");
    if !kit::fast_mode() {
        kit::write_results(
            "modbus_wire",
            &[("kinds", Json::from(kinds.len())), ("malformed_replies", Json::from(replies)), ("reached_control", Json::from(0u64))],
        );
    }
}

/// A broken cable, and somebody who never stops talking: an alarm, the plant
/// runs on with the last target, and everything is well again afterwards.
#[test]
fn a_lost_bus_is_noticed_and_does_not_stop_the_plant() {
    for babble in [false, true] {
        let mut b = Bench::new(true);
        let t0 = b.w.plant.time;
        b.w.rig.bus.cut = !babble;
        b.w.rig.bus.babble = babble;
        // Cycle of each output of the control program.
        let mut scans = Vec::new();
        while !b.w.alarm {
            if let Some(rt) = b.w.step() {
                if matches!(rt.mmio_write, Some((0x1000_0700, _))) {
                    scans.push(rt.cycle);
                }
            }
            assert!(b.w.plant.time < t0 + 30.0, "no alarm");
        }
        println!("babble {babble}: alarm after {:.1} s of plant time", b.w.plant.time - t0);
        assert_eq!(b.word(0, "__out", 2), 32);
        assert!(b.w.commands.v101_open && b.w.commands.p301_run, "the plant runs on");
        assert_eq!(b.word(0, "target", 0), TARGET * 65536 / 100, "with the last target");
        // The scan itself varies a little with what it computes.
        assert!(scans.windows(2).all(|s| (s[1] - s[0]).abs_diff(FRAME) < 1500), "the control program keeps its beat");
        (b.w.rig.bus.cut, b.w.rig.bus.babble) = (false, false);
        b.frames(40, |_| {});
        assert!(!b.w.alarm && b.input(8) == 3, "the bus works again and the alarm is gone");
    }
}
