//! The copper hop of claim C18, checked against files that were made another
//! way: the KiCad board, which the board's own generator writes separately and
//! KiCad itself has opened, the constraint file, and the schematic of the
//! module. The copper of every net on the way is walked here from pad to pad.

use kit::Json;
use microscope::board::{way, LAYOUT};
use microscope::machine::OUTPUTS;
use std::collections::HashMap;

const KICAD: &str = include_str!("../../../board/kicad/obelisk-1.kicad_pcb");
const PINS: &str = include_str!("../../../board/obelisk-1.xdc");
const MODULE: &str = include_str!("../../../board/tools/module_pins.py");

type Point = (f64, f64);

/// The pads, segments and vias of the KiCad file, in its coordinates.
#[derive(Default)]
struct Kicad {
    /// (part, pin) -> (net, centre, half width, half height, through hole)
    pads: HashMap<(String, String), (String, Point, f64, f64, bool)>,
    /// net -> (layer, from, to)
    segments: HashMap<String, Vec<(String, Point, Point)>>,
    vias: HashMap<String, Vec<Point>>,
}

fn after<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    line.split_once(key).map(|x| x.1)
}

fn numbers(s: &str) -> Vec<f64> {
    s.split(')').next().unwrap().split_whitespace().filter_map(|n| n.parse().ok()).collect()
}

fn quoted(s: &str) -> String {
    s.split('"').nth(1).unwrap().to_string()
}

fn read_kicad() -> Kicad {
    let mut k = Kicad::default();
    let mut names = HashMap::new();
    let (mut at, mut turn, mut part) = ((0.0, 0.0), 0.0f64, String::new());
    for line in KICAD.lines().map(str::trim) {
        if line.starts_with("(net ") {
            names.insert(numbers(&line[5..])[0] as u32, quoted(line));
        } else if line.starts_with("(footprint ") {
            let n = numbers(after(line, "(at ").unwrap());
            at = (n[0], n[1]);
            turn = n.get(2).copied().unwrap_or(0.0).to_radians();
        } else if line.starts_with("(fp_text reference ") {
            part = quoted(line);
        } else if line.starts_with("(pad ") {
            let Some(net) = after(line, "(net ") else { continue };
            let p = numbers(after(line, "(at ").unwrap());
            let s = numbers(after(line, "(size ").unwrap());
            // KiCad turns counter-clockwise with y pointing down.
            let centre = (at.0 + p[0] * turn.cos() + p[1] * turn.sin(), at.1 - p[0] * turn.sin() + p[1] * turn.cos());
            let sideways = (turn.sin().abs() > 0.5) as usize;
            k.pads.insert((part.clone(), quoted(line)), (quoted(net), centre, s[sideways] / 2.0, s[1 - sideways] / 2.0, line.contains("thru_hole")));
        } else if line.starts_with("(segment ") {
            let (a, b) = (numbers(after(line, "(start ").unwrap()), numbers(after(line, "(end ").unwrap()));
            let net = &names[&(numbers(after(line, "(net ").unwrap())[0] as u32)];
            k.segments.entry(net.clone()).or_default().push((quoted(after(line, "(layer ").unwrap()), (a[0], a[1]), (b[0], b[1])));
        } else if line.starts_with("(via ") {
            let a = numbers(after(line, "(at ").unwrap());
            let net = &names[&(numbers(after(line, "(net ").unwrap())[0] as u32)];
            k.vias.entry(net.clone()).or_default().push((a[0], a[1]));
        }
    }
    k
}

/// Is there copper of this net all the way from one pad to the other?
fn joined(k: &Kicad, net: &str, from: &(String, String), to: &(String, String)) -> bool {
    let near = |a: Point, b: Point| (a.0 - b.0).abs() < 0.011 && (a.1 - b.1).abs() < 0.011;
    let on_pad = |p: Point, layer: &str, pad: &(String, String)| {
        let (n, c, w, h, through) = &k.pads[pad];
        n == net && (*through || layer == "F.Cu") && (p.0 - c.0).abs() <= w + 0.01 && (p.1 - c.1).abs() <= h + 0.01
    };
    let empty = Vec::new();
    let segments = k.segments.get(net).unwrap_or(&empty);
    let no_vias = Vec::new();
    let vias = k.vias.get(net).unwrap_or(&no_vias);
    let pads: Vec<&(String, String)> = k.pads.iter().filter(|(_, v)| v.0 == net).map(|(id, _)| id).collect();
    // A point in the middle of a segment counts: tracks may meet in a T.
    let on = |p: Point, a: Point, b: Point| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        near(p, (a.0 + t * dx, a.1 + t * dy))
    };
    let mut reached = vec![false; segments.len()];
    let mut pads_reached = vec![from];
    loop {
        let before = (reached.iter().filter(|r| **r).count(), pads_reached.len());
        for i in 0..segments.len() {
            let (layer, a, b) = &segments[i];
            if reached[i] {
                for pad in &pads {
                    if !pads_reached.contains(pad) && (on_pad(*a, layer, pad) || on_pad(*b, layer, pad)) {
                        pads_reached.push(pad);
                    }
                }
                continue;
            }
            reached[i] = pads_reached.iter().any(|p| on_pad(*a, layer, p) || on_pad(*b, layer, p))
                || segments.iter().zip(&reached).any(|((other, c, d), r)| {
                    *r && if other == layer {
                        on(*a, *c, *d) || on(*b, *c, *d) || on(*c, *a, *b) || on(*d, *a, *b)
                    } else {
                        vias.iter().any(|v| on(*v, *a, *b) && on(*v, *c, *d))
                    }
                });
        }
        if before == (reached.iter().filter(|r| **r).count(), pads_reached.len()) {
            return pads_reached.contains(&to);
        }
    }
}

#[test]
fn every_output_is_followed_through_the_copper_to_its_terminal() {
    let k = read_kicad();
    let layout = Json::parse(LAYOUT).unwrap();
    let text = |j: &Json, key: &str| j.get(key).unwrap_or_else(|| panic!("no {key}")).as_str().unwrap().to_string();
    let (mut nets_walked, mut length) = (0u64, 0.0);
    for (bit, name, _) in OUTPUTS {
        let w = way(bit).unwrap_or_else(|| panic!("{name} has no way through the board"));
        // Chip port to FPGA ball: the constraint file says the same.
        let (ball, header, pin) = (text(&w, "ball"), text(&w, "header"), w.get("pin").unwrap().as_i64().unwrap());
        let line = PINS.lines().find(|l| l.contains(&format!("{{out_pins[{bit}]}}"))).expect("a constraint for the port");
        assert_eq!(line.split_whitespace().nth(4), Some(ball.as_str()), "{name}");
        // Ball to module pin: the schematic of the module says the same.
        let table = MODULE.split(&format!("{header} = {{")).nth(1).unwrap().split('}').next().unwrap();
        assert!(table.contains(&format!(" {pin}: '{ball}'")), "{name}: ball {ball} is not on {header} pin {pin}");
        // Net by net: the pads carry that net in the KiCad file, and copper joins them.
        let nets: Vec<String> = w.get("nets").unwrap().as_arr().unwrap().iter().map(|n| n.as_str().unwrap().to_string()).collect();
        let through = w.get("through").unwrap().as_arr().unwrap();
        assert_eq!(nets.len(), through.len() + 1);
        let mut from = (text(&w, "part"), pin.to_string());
        for (i, net) in nets.iter().enumerate() {
            let to = match through.get(i) {
                Some(t) => (text(t, "part"), text(t, "in")),
                None => (text(w.get("terminal").unwrap(), "part"), text(w.get("terminal").unwrap(), "pin")),
            };
            for pad in [&from, &to] {
                assert_eq!(&k.pads[pad].0, net, "{name}: pad {pad:?}");
            }
            assert!(joined(&k, net, &from, &to), "{name}: no copper of {net} from {from:?} to {to:?}");
            // What the page draws is what the KiCad file holds.
            let drawn = layout.get("tracks").unwrap().as_arr().unwrap().iter().filter(|t| t.as_arr().unwrap()[2].as_str() == Some(net)).map(|t| t.as_arr().unwrap()[3].as_arr().unwrap().len() - 1).sum::<usize>();
            assert_eq!(drawn, k.segments.get(net).map_or(0, Vec::len), "{net}");
            nets_walked += 1;
            if let Some(t) = through.get(i) {
                from = (text(t, "part"), text(t, "out"));
            }
        }
        length += w.get("copper").unwrap().as_arr().unwrap().iter().map(|c| c.get("mm").unwrap().as_f64().unwrap()).sum::<f64>();
        println!("{name}: {ball}, {header}.{pin}, {}", nets.join(" > "));
    }
    // Teeth: a pad of another net is not reached, and a missing track is seen.
    let mut cut = k;
    let w = way(0).unwrap();
    let net = w.get("nets").unwrap().as_arr().unwrap()[0].as_str().unwrap().to_string();
    let (from, to) = ((text(&w, "part"), w.get("pin").unwrap().as_i64().unwrap().to_string()), (text(&w.get("through").unwrap().as_arr().unwrap()[0], "part"), "1".to_string()));
    assert!(joined(&cut, &net, &from, &to));
    let n = cut.segments[&net].len();
    let mut tried = 0;
    for i in 0..n {
        let (_, a, b) = &cut.segments[&net][i];
        if (b.0 - a.0).hypot(b.1 - a.1) < 1.5 {
            continue; // may lie inside a pad, where it joins nothing new
        }
        tried += 1;
        let gone = cut.segments.get_mut(&net).unwrap().remove(i);
        assert!(!joined(&cut, &net, &from, &to), "nothing notices that segment {i} of {net} is gone");
        cut.segments.get_mut(&net).unwrap().insert(i, gone);
    }
    assert!(tried >= 3);
    if !kit::fast_mode() {
        kit::write_results("copper", &[("outputs", Json::from(OUTPUTS.len())), ("nets_walked", Json::from(nets_walked)), ("nets_broken", Json::from(0u64)), ("copper_mm", Json::from(format!("{length:.0}")))]);
    }
}
