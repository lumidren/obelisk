//! Random bit flips in a running controller, claim C17.
//!
//! One bit of the memory or of a register is flipped at a random moment.
//! The run is then compared, output by output, with the same run without the
//! flip. What can happen:
//!
//! * nothing: the outputs are the same and nobody noticed;
//! * a task fault: a task was stopped and started again, the outputs are the same;
//! * safe state: the machine stopped with the safe word on the pins;
//! * alarm: the outputs differ, and the controller says that something is wrong;
//! * frozen: the control program stopped scanning, the outputs keep their
//!   last value and nothing says so;
//! * silent corruption: the outputs differ and nothing says so.
//!
//! The last two are the numbers that matter. They are published, not hidden.
//! "Nothing" covers the eight frames that were watched: a flip in a word that
//! is used later has not shown itself yet.
//! Strength: measured. The plant is part of the run, so a wrong valve
//! command also changes what the sensors say afterwards.

use cistern::Plant;
use firmware::{build, product, Image};
use kit::{Json, Rng};
use menhir::flash::Flash;
use menhir::Cfg;
use quarry::Snapshot;
use rig::works::Works;
use rig::Rig;

const FRAME: u64 = product::FRAME as u64;
const FRAMES: u64 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Fate {
    Nothing,
    TaskFault,
    SafeState,
    Alarm,
    Frozen,
    Silent,
}

const FATES: [(Fate, &str); 6] = [
    (Fate::Nothing, "no_effect"),
    (Fate::TaskFault, "task_restarted"),
    (Fate::SafeState, "safe_state"),
    (Fate::Alarm, "alarm"),
    (Fate::Frozen, "frozen_unnoticed"),
    (Fate::Silent, "silent_corruption"),
];

struct Bench {
    image: Image,
    works: Works,
    start: Snapshot,
    plant: Plant,
    next: u64,
    golden: Vec<u32>,
    /// Scans in the undisturbed run.
    scans: u64,
    faults_at: u32,
}

impl Bench {
    fn new(protected: bool) -> Bench {
        let image = build(&product::system(protected, None)).unwrap();
        let cfg = if protected { Cfg::default() } else { Cfg::default().baseline() };
        let jump = rvasm::assemble("li t0, 0x80000000\n jr t0", 0).unwrap();
        let mut rig = Rig::new(&cfg, &jump.words, Flash::new(4096));
        for (i, &w) in image.words.iter().enumerate() {
            rig.soc.sim.mem_poke(rig.soc.ram, i, w as u64);
        }
        let mut works = Works::new(rig, Plant::new(8));
        // Until everything has started and the plant is busy.
        while works.rig.cycle() < 25 * FRAME {
            works.step();
        }
        // The converter and the lines must be idle, so that the simulator's
        // state is all there is to restore.
        while works.rig.cycle() % FRAME != 50_000 {
            works.step();
        }
        let faults_at = image.kernel.global("faults").unwrap().addr;
        let mut b = Bench { start: works.rig.soc.sim.snapshot(), plant: works.plant.clone(), next: works.next_plant_step(), image, works, golden: vec![], scans: 0, faults_at };
        (b.golden, _, _, b.scans) = b.run(None);
        b
    }

    /// Restore, run, and flip one bit on the way. Returns the outputs at each
    /// change, whether the machine stopped safely, whether a task was
    /// restarted, and the number of scans.
    fn run(&mut self, flip: Option<&Flip>) -> (Vec<u32>, bool, bool, u64) {
        self.works.rig.soc.sim.restore(&self.start);
        self.works.plant = self.plant.clone();
        self.works.set_next_plant_step(self.next);
        let begin = self.start.cycle;
        let at = flip.map_or(u64::MAX, |f| begin + f.after);
        let mut seen = Vec::new();
        let mut unhealthy = false;
        let mut scans = 0;
        while self.works.rig.cycle() < begin + FRAMES * FRAME {
            if self.works.rig.cycle() == at {
                let sim = &mut self.works.rig.soc.sim;
                match flip.unwrap().place {
                    Place::Memory(mem, word, bit) => {
                        let v = sim.mem_peek(mem, word) ^ 1 << bit;
                        sim.mem_poke(mem, word, v);
                    }
                    Place::Register(r, bit) => {
                        let v = sim.reg_peek(r) ^ 1 << bit;
                        sim.reg_poke(r, v);
                    }
                }
            }
            if let Some(rt) = self.works.step() {
                scans += matches!(rt.mmio_write, Some((0x1000_0700, _))) as u64;
            }
            let out = self.works.rig.outputs();
            // The state of the pins once per frame, after the scan.
            if self.works.rig.cycle() % FRAME == 40_000 {
                seen.push(out);
            }
            unhealthy |= !self.works.rig.healthy();
        }
        let restarted = self.works.rig.soc.ram_word(self.faults_at + 4) != 0;
        (seen, unhealthy, restarted, scans)
    }

    fn fate(&mut self, flip: &Flip) -> Fate {
        let (seen, unhealthy, restarted, scans) = self.run(Some(flip));
        if unhealthy {
            Fate::SafeState
        } else if scans + 1 < self.scans {
            Fate::Frozen
        } else if seen == self.golden {
            if restarted {
                Fate::TaskFault
            } else {
                Fate::Nothing
            }
        } else if seen.last().is_some_and(|o| o & 0x10 != 0) {
            Fate::Alarm
        } else {
            Fate::Silent
        }
    }
}

enum Place {
    Memory(usize, usize, u32),
    Register(usize, u32),
}

struct Flip {
    after: u64,
    place: Place,
}

/// A random bit: of the words that hold code or data in use, or of any
/// register of the chip, weighted by width.
fn random_flip(b: &Bench, r: &mut Rng, registers: bool) -> Flip {
    let after = r.below((FRAMES - 4) * FRAME);
    let d = &b.works.rig.soc.design;
    let place = if registers {
        let total: u64 = d.regs.iter().map(|x| x.w as u64).sum();
        let mut n = r.below(total);
        let i = d.regs.iter().position(|x| {
            let here = n < x.w as u64;
            if !here {
                n -= x.w as u64;
            }
            here
        });
        Place::Register(i.unwrap(), n as u32)
    } else {
        let ram = b.works.rig.soc.ram;
        // Code of the kernel and the tasks, and the globals of each.
        let mut ranges: Vec<(u32, u32)> = b.image.segments.iter().map(|(a, w)| (*a, w.len() as u32)).collect();
        for c in b.image.tasks.iter().chain([&b.image.kernel]) {
            let (first, last) = (c.globals.first().unwrap(), c.globals.last().unwrap());
            ranges.push((first.addr, (last.addr + last.ty.size().max(4) - first.addr) / 4));
        }
        let total: u64 = ranges.iter().map(|x| x.1 as u64).sum();
        let mut n = r.below(total);
        let word = ranges
            .iter()
            .find_map(|&(a, len)| {
                if n < len as u64 {
                    return Some((a - 0x8000_0000) / 4 + n as u32);
                }
                n -= len as u64;
                None
            })
            .unwrap();
        Place::Memory(ram, word as usize, r.below(d.mems[ram].w as u64) as u32)
    };
    Flip { after, place }
}

/// Counts per fate, for `n` flips.
fn campaign(protected: bool, registers: bool, n: u64) -> [u64; 6] {
    let parts: Vec<[u64; 6]> = std::thread::scope(|scope| {
        let lanes: Vec<_> = (0..4)
            .map(|lane| {
                scope.spawn(move || {
                    let mut b = Bench::new(protected);
                    let mut count = [0u64; 6];
                    for seed in (lane..n).step_by(4) {
                        let mut r = Rng::new(0xF11F ^ seed << 8 ^ registers as u64);
                        let flip = random_flip(&b, &mut r, registers);
                        let fate = b.fate(&flip);
                        count[FATES.iter().position(|f| f.0 == fate).unwrap()] += 1;
                    }
                    count
                })
            })
            .collect();
        lanes.into_iter().map(|l| l.join().unwrap()).collect()
    });
    parts.iter().fold([0; 6], |a, b| std::array::from_fn(|i| a[i] + b[i]))
}

#[test]
fn random_bit_flips() {
    let n = kit::sized(600, 24);
    let mut results = vec![("flips_each", Json::from(n))];
    let mut named = Vec::new();
    println!("{:<22} {}", "", FATES.map(|f| format!("{:>18}", f.1)).concat());
    for (build, protected) in [("protected", true), ("baseline", false)] {
        for (what, registers) in [("memory", false), ("registers", true)] {
            let c = campaign(protected, registers, n);
            println!("{build:<10} {what:<11} {}", c.map(|v| format!("{v:>18}")).concat());
            for (i, (_, fate)) in FATES.iter().enumerate() {
                named.push((format!("{build}_{what}_{fate}"), c[i]));
            }
        }
    }
    let get = |k: &str| named.iter().find(|x| x.0 == k).unwrap().1;
    assert!(get("protected_memory_no_effect") > n / 3);
    if !kit::fast_mode() {
        results.extend(named.iter().map(|(k, v)| (k.as_str(), Json::from(*v))));
        kit::write_results("bitflips", &results);
        assert!(get("protected_memory_safe_state") + get("protected_registers_safe_state") > 0);
    }
}

/// Without a flip, a restored run repeats itself exactly.
#[test]
fn a_restored_run_is_the_same_run() {
    let mut b = Bench::new(true);
    let first = b.golden.clone();
    assert_eq!(b.run(None).0, first);
    let scans = b.scans;
    assert_eq!(b.run(None), (first, false, false, scans));
}
