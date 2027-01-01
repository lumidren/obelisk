//! The control program and the plant in a closed loop.
//!
//! `fw/water.st` runs on the reference model of the processor; its process
//! image is connected straight to the plant's loop currents and contacts. No
//! kernel and no field bus yet: this is about the control logic and what it
//! does when a sensor lies.

use basalt::{compile_st, Options};
use cistern::*;
use iss::{Config, Io, Machine};
use kit::Json;
use std::sync::Mutex;

const WATER: &str = include_str!("../../../fw/water.st");

#[derive(Default)]
struct Trace(Vec<u32>);

impl Io for Trace {
    fn mmio_read(&mut self, _: u32) -> u32 {
        0
    }
    fn mmio_write(&mut self, addr: u32, v: u32) {
        assert_eq!(addr, 0x1000_0014, "the control program halted with {v:#x}");
        self.0.push(v);
    }
    fn mcycle(&mut self) -> u64 {
        0
    }
    fn mip(&mut self) -> u32 {
        0
    }
}

struct Loop {
    plant: Plant,
    m: Machine,
    io: Trace,
    input: usize,
    output: usize,
    /// Bit 0 start, bit 1 reset.
    buttons: u32,
    cmd: Commands,
    alarm: bool,
    trouble: u32,
}

impl Loop {
    fn new(seed: u64) -> Loop {
        Loop::with(WATER, seed)
    }

    fn with(program: &str, seed: u64) -> Loop {
        let c = compile_st(program, 100, u32::MAX, &Options::default()).unwrap_or_else(|e| panic!("water.st: {e}"));
        let mut m = Machine::new(Config::default());
        m.load_rom(&c.program.words);
        let mut io = Trace::default();
        while m.pc != c.program.addr("f_main") {
            m.step(&mut io);
        }
        let at = |n: &str| ((c.global(n).unwrap().addr - 0x8000_0000) / 4) as usize;
        Loop {
            plant: Plant::new(seed),
            input: at("__in"),
            output: at("__out"),
            m,
            io,
            buttons: 1,
            cmd: Commands::default(),
            alarm: false,
            trouble: 0,
        }
    }

    /// One scan, then a tenth of a second of plant time.
    fn scan(&mut self) {
        self.m.ram[self.input] = self.buttons;
        for (i, s) in self.plant.sensors.iter().enumerate() {
            self.m.ram[self.input + 1 + i] = s.microamps() as u32;
        }
        // What the communication task would bring: both stations answer.
        self.m.ram[self.input + 8] = 3;
        self.m.ram[self.input + 9] = (1000.0 * self.plant.v101) as u32;
        self.m.ram[self.input + 10] = 50;
        self.io.0.clear();
        while self.io.0.len() < 2 {
            let r = self.m.step(&mut self.io);
            assert!(r.trap.is_none(), "{:?}", r.trap);
        }
        let out = &self.m.ram[self.output..self.output + 3];
        self.cmd = Commands {
            p201_rate: 1000,
            v101_open: out[0] & 1 != 0,
            p101_run: out[0] & 2 != 0,
            p201_run: out[0] & 4 != 0,
            p301_run: out[0] & 8 != 0,
        };
        self.alarm = out[0] & 16 != 0;
        self.trouble = out[2];
        self.plant.step(&self.cmd, 0.1);
    }

    fn run(&mut self, seconds: u64, mut each: impl FnMut(&Loop)) {
        for _ in 0..10 * seconds {
            self.scan();
            // The town wakes up, cooks, sleeps.
            let day = self.plant.time / 7200.0 * std::f64::consts::TAU;
            self.plant.demand = 0.45 + 0.35 * day.sin();
            each(self);
        }
    }
}

#[test]
fn an_undisturbed_plant_stays_in_its_marks() {
    let hours = kit::sized(12, 1);
    let mut l = Loop::new(11);
    let (mut lo, mut hi) = ([9.0f64; 3], [0.0f64; 3]);
    let mut moves = 0;
    let mut last = false;
    l.run(hours * 3600, |l| {
        if l.plant.time > 1800.0 {
            for (i, v) in [l.plant.raw.level, l.plant.clear.level, l.plant.clear.concentration()].into_iter().enumerate() {
                lo[i] = lo[i].min(v);
                hi[i] = hi[i].max(v);
            }
        }
        moves += (l.cmd.v101_open != last) as u32;
        last = l.cmd.v101_open;
        assert!(!l.alarm, "false alarm {} at {:.0} s", l.trouble, l.plant.time);
    });
    println!("{hours} h: raw {:.2}..{:.2} m, clear {:.2}..{:.2} m, chlorine {:.2}..{:.2} mg/l, V-101 moved {moves} times", lo[0], hi[0], lo[1], hi[1], lo[2], hi[2]);
    assert_eq!((l.plant.raw.spilled, l.plant.clear.spilled, l.plant.dry), (0.0, 0.0, 0.0));
    assert!(lo[0] > 0.35 && hi[0] < 2.4 && lo[1] > 0.9 && hi[1] < 2.5, "levels {lo:?} {hi:?}");
    assert!(lo[2] > 0.3 && hi[2] < 0.7, "chlorine {} to {}", lo[2], hi[2]);
    assert!(l.plant.delivered() > hours as f64 * 2.0);
}

/// The same program with every transmitter believed: the comparison.
fn trusting() -> String {
    let mut s = WATER.to_string();
    for v in ["raw_bad", "clear_bad", "flow_bad", "cl_bad"] {
        let set = format!("THEN {v} := TRUE;");
        assert!(s.contains(&set));
        s = s.replace(&set, &format!("THEN {v} := FALSE;"));
    }
    s
}

struct Outcome {
    /// Seconds from the fault to the alarm.
    alarm: Option<f64>,
    spilled: f64,
    dry: f64,
    worst_chlorine: f64,
}

/// Some normal work, then the fault, then ninety more minutes.
fn with_fault(program: &str, seed: u64, sensor: usize, fault: Fault) -> Outcome {
    let mut l = Loop::with(program, seed);
    l.run(1200 + 500 * seed, |_| {});
    assert!(!l.alarm);
    let t0 = l.plant.time;
    l.plant.sensors[sensor].fail(fault);
    let mut o = Outcome { alarm: None, spilled: 0.0, dry: 0.0, worst_chlorine: 0.0 };
    l.run(5400, |l| {
        if l.alarm && o.alarm.is_none() {
            o.alarm = Some(l.plant.time - t0);
        }
        o.worst_chlorine = o.worst_chlorine.max(l.plant.clear.concentration());
    });
    (o.spilled, o.dry) = (l.plant.raw.spilled + l.plant.clear.spilled, l.plant.dry);
    o
}

/// Claim C16, for the control program on its own: a level transmitter that
/// breaks, sticks or jumps is noticed and the plant comes to no harm. What
/// is not noticed is published too.
///
/// Each fault has the time in seconds within which the alarm must come, or
/// `MISSED` if the program is known not to notice it. A wire fault has to
/// last half a second. The balance of a tank is drawn up every minute, so a
/// jump shows within one minute, and a drift of 6 cm a minute in the first
/// whole minute. A stuck transmitter shows once the true level has moved by
/// 5 cm in a minute, which depends on what the pumps are doing.
#[test]
fn lying_sensors() {
    let seeds = kit::sized(2, 1);
    const MISSED: f64 = f64::INFINITY;
    let faults: &[(&str, usize, Fault, f64)] = &[
        ("LT-101 wire broken", LT101, Fault::Open, 1.0),
        ("LT-101 short circuit", LT101, Fault::Short, 1.0),
        ("LT-101 stuck", LT101, Fault::Stuck, 600.0),
        ("LT-101 reads 0.5 m low", LT101, Fault::Offset(-0.5), 61.0),
        ("LT-101 reads 0.5 m high", LT101, Fault::Offset(0.5), 61.0),
        ("LT-101 drifts down 1 mm/s", LT101, Fault::Drift(-0.001), 121.0),
        ("LT-101 drifts down 0.1 mm/s", LT101, Fault::Drift(-0.0001), MISSED),
        ("LT-201 wire broken", LT201, Fault::Open, 1.0),
        ("LT-201 short circuit", LT201, Fault::Short, 1.0),
        ("LT-201 stuck", LT201, Fault::Stuck, 300.0),
        ("LT-201 reads 0.5 m low", LT201, Fault::Offset(-0.5), 61.0),
        ("LT-201 reads 0.5 m high", LT201, Fault::Offset(0.5), 61.0),
        ("LT-201 drifts down 1 mm/s", LT201, Fault::Drift(-0.001), 121.0),
        ("LT-201 drifts down 0.1 mm/s", LT201, Fault::Drift(-0.0001), MISSED),
        ("FT-101 stuck", FT101, Fault::Stuck, 1200.0),
        ("FT-100 wire broken", FT100, Fault::Open, 1.0),
        ("AT-201 wire broken", AT201, Fault::Open, 1.0),
        ("AT-201 stuck", AT201, Fault::Stuck, MISSED),
        ("AT-201 reads 0.3 mg/l low", AT201, Fault::Offset(-0.3), MISSED),
    ];
    // The short run takes a sample.
    let faults: Vec<_> = faults.iter().step_by(kit::sized(1, 5) as usize).collect();
    let trusting = trusting();
    let rows = Mutex::new(vec![None; faults.len()]);
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(&&(_, sensor, fault, _)) = faults.get(i) else { break };
                let runs = |p: &str| (0..seeds).map(|s| with_fault(p, s, sensor, fault)).collect::<Vec<_>>();
                let (with, without) = (runs(WATER), runs(&trusting));
                let worst = |v: &[Outcome], f: fn(&Outcome) -> f64| v.iter().map(f).fold(0.0, f64::max);
                let all = with.iter().all(|o| o.alarm.is_some());
                let latest = worst(&with, |o| o.alarm.unwrap_or(0.0));
                let harm = |v: &[Outcome]| [worst(v, |o| o.spilled), worst(v, |o| o.dry), worst(v, |o| o.worst_chlorine)];
                rows.lock().unwrap()[i] = Some((all, latest, harm(&with), harm(&without)));
            });
        }
    });
    let mut out = Vec::new();
    println!("{:<30} {:>9}  {:>26}  {:>26}", "", "alarm", "checked: spill dry chlorine", "trusting: spill dry chlorine");
    let mut wrong = Vec::new();
    for ((name, _, _, limit), row) in faults.iter().zip(rows.into_inner().unwrap()) {
        let (noticed, latest, with, without) = row.unwrap();
        let alarm = if noticed { format!("{latest:.0} s") } else { "missed".into() };
        println!("{name:<30} {alarm:>9}  {:>7.2} m3 {:>5.0} s {:.2}  {:>9.2} m3 {:>5.0} s {:.2}", with[0], with[1], with[2], without[0], without[1], without[2]);
        match (noticed, *limit == MISSED) {
            (true, false) if latest > *limit => wrong.push(format!("{name}: alarm after {latest:.1} s, allowed {limit} s")),
            (false, false) => wrong.push(format!("{name}: no alarm")),
            (true, true) => wrong.push(format!("{name}: is listed as missed but was noticed")),
            _ => {}
        }
        if with[0] > 0.0 || with[1] > 0.0 {
            wrong.push(format!("{name}: {:.2} m3 spilled, a pump dry for {:.0} s", with[0], with[1]));
        }
        let harm = |h: [f64; 3]| {
            Json::Obj(vec![
                ("spilled_m3".into(), Json::from(format!("{:.2}", h[0]))),
                ("dry_seconds".into(), Json::from(format!("{:.0}", h[1]))),
                ("worst_chlorine_mg_per_l".into(), Json::from(format!("{:.2}", h[2]))),
            ])
        };
        out.push((name.to_string(), Json::Obj(vec![("alarm".into(), Json::from(alarm)), ("checked".into(), harm(with)), ("trusting".into(), harm(without))])));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    if !kit::fast_mode() {
        let missed = out.iter().filter(|(_, r)| r.get("alarm").and_then(Json::as_str) == Some("missed")).count();
        kit::write_results("sensors", &[("tested", Json::from(out.len())), ("missed", Json::from(missed)), ("faults", Json::Obj(out))]);
    }
}
