//! Claim C18, from the plant to the pin: every hop is derived again from the recorded run and checked
//! against something that was found another way.

use kit::Json;
use microscope::live::{Live, Trouble, What};
use microscope::machine::{Machine, OUTPUTS};
use microscope::trace::Lab;
use std::sync::Arc;

const WATER: &str = include_str!("../../../fw/water.st");

/// A plant that has been running for a while.
fn running(protected: bool, frames: u64) -> (Live, Lab) {
    let machine = Arc::new(Machine::new(protected));
    let mut live = Live::new(machine.clone(), 5);
    while !live.booted {
        live.run(1_000_000);
    }
    live.run(frames * 100_000);
    (live, Lab::new(machine))
}

/// The line of water.st that assigns an output, found in the text.
fn assigning_lines(name: &str) -> Vec<u64> {
    WATER.lines().enumerate().filter(|(_, l)| l.trim_start().starts_with(&format!("{name} :="))).map(|(i, _)| i as u64 + 1).collect()
}

#[test]
fn every_output_change_is_followed_to_its_statement() {
    let (mut live, mut lab) = running(true, 1);
    // Close to the marks, so that pumps and valve soon have to move.
    live.works.plant.clear.level = 1.41;
    live.demand(0.9);
    let mut hops = 0;
    let mut kinds = std::collections::BTreeMap::new();
    let mut last = 0;
    let mut events = Vec::new();
    for _ in 0..kit::sized(36, 2) {
        live.run(50 * 100_000);
        let seen = last;
        for e in live.events.clone().into_iter().filter(|e| e.id > seen) {
            if live.frames.back().is_some_and(|f| !f.complete && f.index == e.frame) {
                break; // its frame is still running
            }
            last = e.id;
            if let Some(f) = live.frame_at(e.cycle) {
                events.push((e, f.clone()));
            }
        }
    }
    for (e, frame) in events {
        let What::Output { bit, on } = e.what else { continue };
        // The dosing pump strokes all the time; some of that is enough.
        if kinds.get(OUTPUTS[bit as usize].2).is_some_and(|&n| n >= 60) {
            continue;
        }
        let t = lab.trace(&frame, &e).unwrap_or_else(|x| panic!("event {} ({:?}): {x}", e.id, e.what));
        let get = |k: &str| t.get(k).unwrap_or_else(|| panic!("no {k}")).clone();
        // The statement assigns this very output, and only its line can.
        let (_, _, var) = OUTPUTS[bit as usize];
        let line = get("line").as_i64().unwrap() as u64;
        assert!(assigning_lines(var).contains(&line), "{var} traced to line {line}");
        // The value the statement stored has the new level in this bit, and
        // so has the value that went to the device.
        for k in ["origin", "device"] {
            assert_eq!(get(k).get("value").unwrap().as_i64().unwrap() >> bit & 1, on as i64, "{k}");
        }
        let (origin, device) = (get("origin").get("cycle").unwrap().as_i64().unwrap() as u64, get("device").get("cycle").unwrap().as_i64().unwrap() as u64);
        assert!(origin < device && device + 1 == e.cycle);
        // The pipeline shows the store in the memory stage in that cycle, and
        // the pins change in the next one.
        let p = lab.pipeline(&frame, device, 4, 2);
        let columns = p.get("columns").unwrap().as_arr().unwrap();
        let at = |c: u64| columns.iter().find(|x| x.get("cycle").unwrap().as_i64() == Some(c as i64)).unwrap();
        assert_eq!(at(device).get("stages").unwrap().as_arr().unwrap()[3].get("pc").unwrap(), get("device").get("pc").unwrap());
        let level = |c: u64| at(c).get("out").unwrap().as_i64().unwrap() >> bit & 1;
        assert_eq!((level(device), level(device + 1)), (!on as i64, on as i64));
        // Earlier the same instruction was in execute, decode and fetch.
        for (stage, back) in [(2usize, 1u64), (1, 2)] {
            assert_eq!(at(device - back).get("stages").unwrap().as_arr().unwrap()[stage].get("pc").unwrap(), get("device").get("pc").unwrap());
        }
        // At gate level the flip-flop is about to take the new level.
        let g = lab.gates(&frame, device, &e.what).unwrap();
        let root = &g.get("gates").unwrap().as_arr().unwrap()[0];
        assert_eq!(root.get("value").unwrap().as_bool(), Some(on), "input of the flip-flop");
        // The way over the board starts at this very port. tests/board.rs
        // follows its copper.
        let way = get("copper");
        assert_eq!(way.get("port").unwrap().as_str(), Some(format!("out_pins[{bit}]").as_str()));
        assert_eq!(way.get("nets").unwrap().as_arr().unwrap().len(), way.get("copper").unwrap().as_arr().unwrap().len());
        hops += 1;
        *kinds.entry(var).or_insert(0) += 1;
    }
    println!("{hops} output changes followed: {kinds:?}");
    assert!(hops > 10);
    if !kit::fast_mode() {
        assert!(kinds.len() >= 3, "{kinds:?}");
        kit::write_results("microscope", &[("events_traced", Json::from(hops as u64)), ("events_failed", Json::from(0u64))]);
    }
}

/// A replay that differs from the run is refused, not shown.
#[test]
fn a_wrong_replay_is_refused() {
    let (live, mut lab) = running(true, 5);
    let mut frame = live.frames.iter().rev().find(|f| f.complete).unwrap().clone();
    assert!(lab.replay(&frame).is_ok());
    frame.digest ^= 1;
    assert!(lab.replay(&frame).is_err());
}

#[test]
fn trouble_shows_the_layer_that_stops_it() {
    for (trouble, cause) in [(Trouble::WriteMemory, 7), (Trouble::DriveOutputs, 26), (Trouble::StopTimer, 26)] {
        let (mut live, mut lab) = running(true, 5);
        live.cause(trouble);
        live.run(400_000);
        let e = live.events.iter().find(|e| matches!(e.what, What::Fault { .. })).unwrap_or_else(|| panic!("{trouble:?}: no fault")).clone();
        let What::Fault { cause: seen, .. } = e.what else { unreachable!() };
        assert_eq!(seen, cause, "{trouble:?}");
        assert!(!live.halted);
        let frame = live.frame_at(e.cycle).unwrap().clone();
        lab.trace(&frame, &e).unwrap();
        // The check in the gates says no in the cycle of the fault.
        let g = lab.gates(&frame, e.cycle, &e.what).unwrap();
        assert_eq!(g.get("gates").unwrap().as_arr().unwrap()[0].get("value").unwrap().as_bool(), Some(false), "{trouble:?}");
        // Back to normal: no more faults.
        live.cause(Trouble::None);
        live.run(300_000);
        let faults = live.kernel("faults", 1);
        live.run(300_000);
        assert_eq!(live.kernel("faults", 1), faults, "{trouble:?} ends");
        if kit::fast_mode() {
            break;
        }
    }
    // Without protections the same trouble goes through.
    let (mut live, _) = running(false, 5);
    live.cause(Trouble::StopTimer);
    live.run(400_000);
    let frames = live.kernel("frames", 0);
    live.run(500_000);
    assert_eq!(live.kernel("frames", 0), frames, "the kernel never gets the processor back");
    // Malformed replies on the field bus change nothing but the alarm.
    let (mut live, mut lab) = running(true, 30);
    live.cause(Trouble::GarbledBus);
    live.run(20_000_000);
    assert_eq!(live.task_word(0, "target", 0), 1 << 15, "still 0.50 mg/l");
    let e = live.events.iter().find(|e| matches!(e.what, What::Output { bit: 4, on: true })).expect("an alarm").clone();
    let frame = live.frame_at(e.cycle).unwrap().clone();
    lab.trace(&frame, &e).unwrap();
    // And an output that the wrong task wrote is traced to that task.
    let (mut live, mut lab) = running(false, 5);
    live.cause(Trouble::DriveOutputs);
    live.run(400_000);
    let kinds: Vec<String> = live
        .events
        .clone()
        .iter()
        .filter(|e| matches!(e.what, What::Output { .. }))
        .filter_map(|e| live.frame_at(e.cycle).cloned().map(|f| lab.trace(&f, e).unwrap().get("kind").unwrap().as_str().unwrap().to_string()))
        .collect();
    assert!(kinds.iter().any(|k| k == "intruder"), "{kinds:?}");
}

/// A valve or pump event can still be followed after the rolling history has
/// moved on, because its frame is kept.
#[test]
fn an_old_event_is_still_followed() {
    let (mut live, mut lab) = running(true, 1);
    live.history = 4;
    live.works.plant.clear.level = 1.41;
    live.demand(0.9);
    let seen = live.events.back().map_or(0, |e| e.id);
    let moved = |live: &Live| live.events.iter().find(|e| e.id > seen && matches!(e.what, What::Output { bit, .. } if bit != 2)).cloned();
    let mut e = None;
    for _ in 0..200 {
        live.run(100_000);
        e = moved(&live);
        if e.is_some() {
            break;
        }
    }
    let e = e.expect("a pump or the valve moves");
    // Long after: the frame has left the rolling history.
    live.run(20 * 100_000);
    assert!(live.frames.front().unwrap().start.rig.sim.cycle > e.cycle, "the history has moved on");
    let frame = live.frame_at(e.cycle).expect("the frame of the event is kept").clone();
    lab.trace(&frame, &e).unwrap();
    // A frame with nothing in it is not kept.
    assert!(live.kept.iter().all(|f| f.notable));
    assert!(live.kept.len() < 20);
}

/// The page pauses at the end of a frame. An event in that last frame can be
/// followed although no frame comes after it, and a change made while the run
/// stands still does not spoil the record.
#[test]
fn an_event_in_the_last_frame_before_a_pause_is_followed() {
    let (mut live, mut lab) = running(true, 1);
    live.works.plant.clear.level = 1.41;
    live.demand(0.9);
    let to_the_end_of_the_frame = |live: &mut Live| {
        let end = live.frames.back().unwrap().end;
        live.run(end - live.works.rig.cycle());
    };
    to_the_end_of_the_frame(&mut live);
    for _ in 0..200 {
        let seen = live.events.back().map_or(0, |e| e.id);
        live.run(1);
        to_the_end_of_the_frame(&mut live);
        let Some(e) = live.events.back().filter(|e| e.id > seen && matches!(e.what, What::Output { .. })).cloned() else { continue };
        let frame = live.frame_at(e.cycle).expect("the last frame counts as complete").clone();
        lab.trace(&frame, &e).unwrap();
        live.demand(0.2);
        lab.trace(&live.frame_at(e.cycle).unwrap().clone(), &e).unwrap();
        live.run(250_000);
        let after = live.frame_at(e.cycle + 100_000).unwrap().clone();
        lab.replay(&after).expect("the frame after the pause repeats itself");
        return;
    }
    panic!("nothing moved");
}

/// One valve command of a fixed run, written down whole: the statement, the
/// instruction, the cycles, the gates and the pin. The journey picture in the
/// README is drawn from this file and from nothing else.
#[test]
fn the_first_valve_command_is_written_down() {
    const SEED: u64 = 5;
    let machine = Arc::new(Machine::new(true));
    let mut live = Live::new(machine.clone(), SEED);
    let mut lab = Lab::new(machine);
    let mut plant = None;
    let mut found = None;
    for _ in 0..400 {
        live.run(100_000);
        let Some(e) = live.events.iter().find(|e| matches!(e.what, What::Output { bit: 0, on: true })).cloned() else { continue };
        // The plant as it stands within one frame of the command.
        let p = &live.works.plant;
        plant.get_or_insert_with(|| (p.time, p.raw.level, p.clear.level, p.demand));
        if let Some(f) = live.frame_at(e.cycle) {
            found = Some((e, f.clone()));
            break;
        }
    }
    let (e, frame) = found.expect("V-101 is told to open soon after the start");
    let (time, raw, clear, demand) = plant.unwrap();
    let trace = lab.trace(&frame, &e).unwrap();
    assert_eq!(trace.get("kind").unwrap().as_str(), Some("output"));
    let device = trace.get("device").unwrap().get("cycle").unwrap().as_i64().unwrap() as u64;
    let pipeline = lab.pipeline(&frame, device, 4, 3);
    let gates = lab.gates(&frame, device, &e.what).unwrap();
    // The same command traced again gives the same record.
    assert_eq!(lab.trace(&frame, &e).unwrap().pretty(), trace.pretty());
    if !kit::fast_mode() {
        let round = |v: f64| Json::from((v * 1e3).round() / 1e3);
        let plant = Json::obj(vec![("time", round(time)), ("raw", round(raw)), ("clear", round(clear)), ("demand", round(demand))]);
        kit::write_results("journey", &[("seed", Json::from(SEED)), ("plant", plant), ("trace", trace), ("pipeline", pipeline), ("gates", gates)]);
    }
}
