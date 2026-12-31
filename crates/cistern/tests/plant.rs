//! The physics on its own: balances, curves, travel times, sensors.

use cistern::*;
use kit::Rng;

fn run(p: &mut Plant, c: Commands, seconds: f64) {
    for _ in 0..(seconds * 10.0) as u64 {
        p.step(&c, 0.1);
    }
}

/// Whatever is commanded, no water and no chlorine appears or disappears.
#[test]
fn nothing_is_created_or_lost() {
    for seed in 0..20 {
        let mut r = Rng::new(seed);
        let mut p = Plant::new(seed);
        let mut c = Commands::default();
        for _ in 0..200_000 {
            if r.chance(1, 300) {
                c = Commands {
                    v101_open: r.chance(1, 2),
                    p101_run: r.chance(1, 2),
                    p201_run: r.chance(1, 2),
                    p201_rate: r.below(1200) as i32,
                    p301_run: r.chance(1, 2),
                };
                p.demand = r.below(100) as f64 / 100.0;
            }
            p.step(&c, 0.1);
            assert!((0.0..=3.0 + 1e-9).contains(&p.raw.level) && (0.0..=3.0 + 1e-9).contains(&p.clear.level));
        }
        assert!(p.water_error().abs() < 1e-8, "seed {seed}: {} m3", p.water_error());
        assert!(p.chlorine_error().abs() < 1e-8, "seed {seed}: {} g", p.chlorine_error());
    }
}

#[test]
fn pumps_work_where_their_curve_meets_the_pipe() {
    for (lift, loss) in [(0.0, 5.0e4), (3.0, 5.0e4), (8.9, 1.0e5)] {
        let q = TRANSFER.flow(lift, loss);
        let (pump, pipe) = (TRANSFER.h0 - TRANSFER.k * q * q, lift + loss * q * q);
        assert!(q > 0.0 && (pump - pipe).abs() < 1e-9);
    }
    assert_eq!(TRANSFER.flow(9.5, 5.0e4), 0.0, "too high to lift, and nothing runs back");
}

#[test]
fn a_full_tank_spills_and_an_empty_one_runs_the_pump_dry() {
    let mut p = Plant::new(1);
    run(&mut p, Commands { v101_open: true, ..Default::default() }, 1200.0);
    assert!(p.raw.level > 2.999 && p.raw.spilled > 0.1);
    assert_eq!(p.dry, 0.0);
    run(&mut p, Commands { p101_run: true, ..Default::default() }, 2400.0);
    assert!(p.raw.level < 0.001 && p.dry > 60.0);
    assert!(p.clear.spilled > 0.0);
}

#[test]
fn valves_travel_and_sensors_lag() {
    let mut p = Plant::new(2);
    let open = Commands { v101_open: true, ..Default::default() };
    run(&mut p, open, 4.0);
    assert!((p.v101 - 0.5).abs() < 0.02);
    run(&mut p, open, 4.2);
    assert_eq!(p.v101, 1.0);
    // The loop current follows the level: 1 of 3 metres is 9.33 mA.
    let p = Plant::new(3);
    let i = p.sensors[LT101].microamps();
    assert!((i - 9333).abs() < 60, "{i}");
}

#[test]
fn faults_show_as_what_they_are() {
    let mut p = Plant::new(4);
    p.sensors[LT101].fail(Fault::Open);
    p.sensors[LT201].fail(Fault::Short);
    p.sensors[AT201].fail(Fault::Stuck);
    let held = p.sensors[AT201].microamps();
    run(&mut p, Commands { v101_open: true, p201_run: true, p201_rate: 1000, ..Default::default() }, 60.0);
    assert_eq!(p.sensors[LT101].microamps(), 0);
    assert_eq!(p.sensors[LT201].microamps(), 23_000);
    assert_eq!(p.sensors[AT201].microamps(), held);
}
