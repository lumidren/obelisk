//! Questions about a past frame, answered by running it again.
//!
//! A frame is replayed from its checkpoint with everything recorded: each
//! retired instruction, and for each register and memory word where its value
//! came from. The simulation is deterministic, and the digest of the replay
//! is compared with the digest of the live run before anything is shown.

use crate::live::{mix, Event, Frame, What};
use crate::machine::{Machine, Who, OUTPUTS};
use kit::Json;
use menhir::tb::Rt;
use quarry::gate::{Gate, Lit};
use quarry::{GateSim, Netlist};
use rig::works::Works;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// Where a value came from.
#[derive(Clone, Debug)]
pub enum Source {
    Store(Store),
    /// Read from a device.
    Device { cycle: u64, addr: u32, value: u32 },
    /// In memory since before the frame.
    Old { addr: u32, value: u32 },
}

#[derive(Clone, Debug)]
pub struct Store {
    pub cycle: u64,
    pub pc: u32,
    pub insn: u32,
    pub addr: u32,
    pub value: u32,
    /// Indices into `Replay::sources`.
    pub from: Vec<usize>,
}

const UNCHANGED: &str = "the bit did not change in the output image during this scan";

pub struct Replay {
    pub frame: Frame,
    pub records: Vec<Rt>,
    pub sources: Vec<Source>,
    /// Stores to devices, as indices into `sources`.
    pub device_stores: Vec<usize>,
}

/// The second machine, on which frames are run again.
pub struct Lab {
    pub machine: Arc<Machine>,
    works: Works,
    netlist: Arc<Netlist>,
    last: Option<Arc<Replay>>,
}

fn n(v: u64) -> Json {
    Json::from(v)
}
fn hex(v: u32) -> Json {
    Json::from(format!("{v:08x}"))
}

impl Lab {
    pub fn new(machine: Arc<Machine>) -> Lab {
        let works = machine.switch_on(0);
        let netlist = Arc::new(Netlist::lower(&works.rig.soc.design));
        Lab { machine, works, netlist, last: None }
    }

    /// Run a frame again and record it. Fails if the replay is not the run.
    pub fn replay(&mut self, frame: &Frame) -> Result<Arc<Replay>, String> {
        if let Some(r) = &self.last {
            if r.frame.index == frame.index && r.frame.digest == frame.digest {
                return Ok(r.clone());
            }
        }
        self.works.restore(&frame.start);
        let ram: Vec<u64> = frame.start.rig.sim.mems[self.works.rig.soc.ram].clone();
        let mut rp = Replay { frame: frame.clone(), records: Vec::new(), sources: Vec::new(), device_stores: Vec::new() };
        let mut regs: Vec<Vec<usize>> = vec![Vec::new(); 32];
        let mut memory: HashMap<u32, usize> = HashMap::new();
        let mut digest = 0;
        let address = self.port("rt_addr");
        while self.works.rig.cycle() < frame.end {
            let Some(rt) = self.works.step() else { continue };
            digest = mix(digest, rt.cycle ^ (rt.pc as u64) << 32 ^ (rt.rd_data as u64) << 7);
            if !rt.trap {
                let (op, rs1, rs2) = (rt.insn & 0x7F, (rt.insn >> 15 & 31) as usize, (rt.insn >> 20 & 31) as usize);
                let addr = self.works.rig.soc.last_out(address) as u32 & !3;
                if op == 0x23 {
                    let value = rt.mmio_write.map(|w| w.1).or(rt.ram_write.map(|w| w.1)).unwrap_or(0);
                    let mut from = regs[rs2].clone();
                    if rt.insn >> 12 & 3 != 2 {
                        // A byte store keeps the rest of the word.
                        from.extend(memory.get(&addr));
                    }
                    let i = rp.sources.len();
                    rp.sources.push(Source::Store(Store { cycle: rt.cycle, pc: rt.pc, insn: rt.insn, addr, value, from }));
                    if rt.mmio_write.is_some() {
                        rp.device_stores.push(i);
                    } else {
                        memory.insert(addr, i);
                    }
                } else if let Some((rd, value)) = rt.rd {
                    regs[rd as usize] = match op {
                        0x03 => {
                            let i = if rt.mmio_read.is_some() {
                                rp.sources.push(Source::Device { cycle: rt.cycle, addr, value });
                                rp.sources.len() - 1
                            } else {
                                *memory.entry(addr).or_insert_with(|| {
                                    let old = if addr >= 0x8000_0000 { ram[((addr - 0x8000_0000) / 4) as usize] as u32 } else { value };
                                    rp.sources.push(Source::Old { addr, value: old });
                                    rp.sources.len() - 1
                                })
                            };
                            vec![i]
                        }
                        0x13 | 0x67 => regs[rs1].clone(),
                        0x33 => {
                            let mut v = regs[rs1].clone();
                            v.extend(regs[rs2].iter().filter(|x| !regs[rs1].contains(x)));
                            v
                        }
                        _ => Vec::new(),
                    };
                }
            }
            rp.records.push(rt);
        }
        if digest != frame.digest {
            return Err(format!("the replay of frame {} is not the run it should repeat", frame.index));
        }
        let rp = Arc::new(rp);
        self.last = Some(rp.clone());
        Ok(rp)
    }

    fn port(&self, name: &str) -> usize {
        self.works.rig.soc.design.outputs.iter().position(|p| p.name == name).unwrap()
    }

    /// The value of a control program variable at a cycle of a replayed frame.
    fn value_at(&self, r: &Replay, addr: u32, cycle: u64) -> u32 {
        let stored = r.sources.iter().rev().find_map(|s| match s {
            Source::Store(s) if s.addr == addr && s.cycle <= cycle && s.addr >= 0x8000_0000 => Some(s.value),
            _ => None,
        });
        stored.unwrap_or_else(|| r.frame.start.rig.sim.mems[self.works.rig.soc.ram][((addr - 0x8000_0000) / 4) as usize] as u32)
    }

    fn variable_json(&self, addr: u32, value: u32) -> Json {
        let v = self.machine.variable(addr);
        Json::obj(vec![
            ("name", Json::from(v.as_ref().map_or(format!("{addr:#010x}"), |v| v.name.clone()))),
            ("kind", Json::from(v.map_or("WORD".to_string(), |v| v.kind))),
            ("value", n(value as u64)),
        ])
    }

    /// The variables named on a line, with their values at a cycle.
    fn line_variables(&self, r: &Replay, line: u32, cycle: u64) -> Json {
        let text = self.machine.source.lines().nth(line as usize - 1).unwrap_or("");
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for word in text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.')) {
            let name = word.to_lowercase();
            if name.is_empty() || !seen.insert(name.clone()) {
                continue;
            }
            if let Some(a) = self.machine.address(&name.replace('.', "__")) {
                out.push(self.variable_json(a, self.value_at(r, a, cycle)));
            } else if let Some((bit, _, _)) = OUTPUTS.iter().find(|o| o.2 == name) {
                let word = self.value_at(r, self.machine.address("__out").unwrap(), cycle);
                out.push(Json::obj(vec![("name", Json::from(name)), ("kind", Json::from("BOOL")), ("value", n((word >> bit & 1) as u64))]));
            }
        }
        Json::Arr(out)
    }

    fn store_json(&self, s: &Store) -> Json {
        let mut o = vec![
            ("cycle", n(s.cycle)),
            ("pc", hex(s.pc)),
            ("text", Json::from(self.machine.text(s.pc, s.insn))),
            ("value", n(s.value as u64)),
            ("address", hex(s.addr)),
        ];
        if let Some(l) = self.machine.st_line(s.pc) {
            o.push(("line", n(l as u64)));
        }
        Json::obj(o)
    }

    /// The store to the output device that made the pins change.
    fn device_store(&self, r: &Replay, event: &Event) -> Result<Store, String> {
        r.device_stores
            .iter()
            .filter_map(|&i| if let Source::Store(s) = &r.sources[i] { Some(s) } else { None })
            .find(|s| s.addr == 0x1000_0700 && s.cycle + 1 == event.cycle)
            .cloned()
            .ok_or("no store to the outputs one cycle before the pin changed".into())
    }

    /// Follow a store to the outputs back to the statement that decided a bit.
    pub fn origin(&self, r: &Replay, device: &Store, bit: u32) -> Result<Store, String> {
        // The output image is written once per output statement. Walk back
        // along the values of that word until the bit changes.
        let image = self.machine.address("__out").unwrap();
        let mut at = device.from.first().copied().ok_or("the stored value has no source")?;
        loop {
            let Source::Store(s) = &r.sources[at] else {
                return Err(UNCHANGED.into());
            };
            if s.addr != image {
                return Err(format!("the value came from {:#x}, not from the output image", s.addr));
            }
            let before = s.from.iter().find(|&&i| match &r.sources[i] {
                Source::Store(p) => p.addr == image,
                Source::Old { addr, .. } => *addr == image,
                _ => false,
            });
            let Some(&before) = before else { return Err("an output statement did not read the image first".into()) };
            let old = match &r.sources[before] {
                Source::Store(p) => p.value,
                Source::Old { value, .. } => *value,
                Source::Device { .. } => unreachable!(),
            };
            if (old ^ s.value) >> bit & 1 != 0 {
                return Ok(s.clone());
            }
            at = before;
        }
    }

    /// The device reads and older values that the data of a store rests on.
    fn roots(&self, r: &Replay, s: &Store) -> Json {
        let mut todo = s.from.clone();
        let (mut seen, mut out) = (HashSet::new(), Vec::new());
        while let Some(i) = todo.pop() {
            if !seen.insert(i) || out.len() >= 12 {
                continue;
            }
            match &r.sources[i] {
                Source::Store(p) => todo.extend(&p.from),
                Source::Device { cycle, addr, value } => out.push(Json::obj(vec![("device", hex(*addr)), ("cycle", n(*cycle)), ("value", n(*value as u64))])),
                Source::Old { addr, value } => out.push(self.variable_json(*addr, *value)),
            }
        }
        Json::Arr(out)
    }

    /// Everything about an event, hop by hop.
    pub fn trace(&mut self, frame: &Frame, event: &Event) -> Result<Json, String> {
        let r = self.replay(frame)?;
        let mut o = vec![
            ("id", n(event.id)),
            ("cycle", n(event.cycle)),
            ("time", Json::from(event.time)),
            ("replay", Json::from(format!("{:016x}", r.frame.digest))),
            ("instructions", n(r.records.len() as u64)),
        ];
        let focus;
        match event.what {
            What::Output { bit, on } => {
                let device = self.device_store(&r, event)?;
                o.push(("bit", n(bit as u64)));
                o.push(("on", Json::from(on)));
                o.push(("name", Json::from(OUTPUTS[bit as usize].1)));
                o.push(("copper", crate::board::way(bit).ok_or("this output has no way through the board")?));
                let origin = self.origin(&r, &device, bit);
                let intruder = self.machine.who(device.pc) == Who::Guest;
                if intruder || matches!(&origin, Err(e) if e == UNCHANGED) {
                    // Only possible without protections: the wrong task wrote
                    // it, or the control program wrote its own value back.
                    o.push(("kind", Json::from(if intruder { "intruder" } else { "restored" })));
                    o.push(("device", self.store_json(&device)));
                    o.push(("focus", n(device.cycle)));
                    o.push(("frame", self.frame_json(&r)));
                    return Ok(Json::obj(o));
                }
                let origin = origin?;
                let line = self.machine.st_line(origin.pc).ok_or("the originating store has no source line")?;
                o.push(("kind", Json::from("output")));
                o.push(("line", n(line as u64)));
                o.push(("variables", self.line_variables(&r, line, origin.cycle)));
                o.push(("roots", self.roots(&r, &origin)));
                o.push(("origin", self.store_json(&origin)));
                o.push(("device", self.store_json(&device)));
                focus = device.cycle;
            }
            What::Fault { cause, pc, addr } => {
                o.push(("kind", Json::from("fault")));
                o.push(("cause", n(cause as u64)));
                o.push(("pc", hex(pc)));
                o.push(("address", hex(addr)));
                let word = r.records.iter().find(|x| x.cycle == event.cycle).map_or(0, |x| x.insn);
                o.push(("text", Json::from(self.machine.text(pc, word))));
                focus = event.cycle;
            }
            What::Safe => {
                o.push(("kind", Json::from("safe")));
                focus = event.cycle.saturating_sub(1);
            }
        }
        o.push(("focus", n(focus)));
        o.push(("frame", self.frame_json(&r)));
        Ok(Json::obj(o))
    }

    /// Who ran when during the frame, and which lines of the control program.
    fn frame_json(&self, r: &Replay) -> Json {
        let start = r.frame.start.rig.sim.cycle;
        let mut spans: Vec<(Who, u64, u64)> = Vec::new();
        let mut lines = BTreeSet::new();
        for rt in &r.records {
            let who = if rt.priv_m { Who::Kernel } else { self.machine.who(rt.pc) };
            if let Some(l) = self.machine.st_line(rt.pc) {
                lines.insert(l);
            }
            match spans.last_mut() {
                Some(s) if s.0 == who => s.2 = rt.cycle + 1,
                _ => spans.push((who, rt.cycle, rt.cycle + 1)),
            }
        }
        // A task that calls the kernel all the time makes thousands of spans.
        while spans.len() > 400 {
            let mut merged: Vec<(Who, u64, u64)> = Vec::new();
            for pair in spans.chunks(3) {
                let longest = pair.iter().max_by_key(|s| s.2 - s.1).unwrap();
                merged.push((longest.0, pair[0].1, pair.last().unwrap().2));
            }
            spans = merged;
        }
        Json::obj(vec![
            ("index", n(r.frame.index)),
            ("start", n(start)),
            ("length", n(r.frame.end - start)),
            ("spans", Json::Arr(spans.iter().map(|s| Json::Arr(vec![Json::from(s.0.name()), n(s.1), n(s.2)])).collect())),
            ("lines", Json::Arr(lines.iter().map(|&l| n(l as u64)).collect())),
        ])
    }

    /// Run a frame again up to a cycle.
    fn go_to(&mut self, frame: &Frame, cycle: u64) {
        self.works.restore(&frame.start);
        while self.works.rig.cycle() < cycle {
            self.works.step();
        }
    }

    /// What sits in each pipeline stage around a cycle. Read from the
    /// registers of the design, cycle by cycle.
    pub fn pipeline(&mut self, frame: &Frame, cycle: u64, before: u64, after: u64) -> Json {
        let first = cycle.saturating_sub(before).max(frame.start.rig.sim.cycle);
        self.go_to(frame, first);
        let mut columns = Vec::new();
        for _ in first..=cycle + after {
            let c = self.works.rig.cycle();
            let sim = &mut self.works.rig.soc.sim;
            let mut p = |name: &str| sim.peek_name(name) as u32;
            let (fetch, d, dv, x, xv, m, mv) = (p("pc_f"), p("pc_d"), p("valid_d"), p("ex.pc"), p("e_valid"), p("mem.pc"), p("m_valid"));
            let (xi, mi) = (p("ex.insn"), p("m_insn"));
            let di = p("decode.insn");
            let (stall, flush, redirect) = (p("stall_id"), p("flush_m"), p("redirect_e"));
            let (we, rd, data) = (p("w_we"), p("w_rd"), p("w_data"));
            let (trap, commit) = (p("mem.trap"), p("mem.commit"));
            let (pmp, tag) = if self.machine.protected { (p("mem.pmp_ok"), p("mem.tag_ok")) } else { (1, 1) };
            let stage = |valid: bool, pc: u32, word: Option<u32>| {
                if !valid {
                    return Json::Null;
                }
                let mut o = vec![("pc", hex(pc))];
                if let Some(w) = word {
                    o.push(("text", Json::from(self.machine.text(pc, w))));
                }
                if let Some(l) = self.machine.st_line(pc) {
                    o.push(("line", n(l as u64)));
                }
                Json::obj(o)
            };
            columns.push(Json::obj(vec![
                ("cycle", n(c)),
                ("stages", Json::Arr(vec![stage(true, fetch, None), stage(dv != 0, d, Some(di)), stage(xv != 0, x, Some(xi)), stage(mv != 0, m, Some(mi))])),
                ("write", if we != 0 { Json::Arr(vec![Json::from(rvasm::reg_name(rd)), n(data as u64)]) } else { Json::Null }),
                ("stall", Json::from(stall != 0)),
                ("flush", Json::from(flush != 0)),
                ("redirect", Json::from(redirect != 0)),
                ("trap", Json::from(trap != 0)),
                ("commit", Json::from(commit != 0)),
                ("pmp", Json::from(pmp != 0)),
                ("tag", Json::from(tag != 0)),
                ("out", n(sim_out(sim) as u64)),
            ]));
            self.works.step();
        }
        Json::obj(vec![("cycle", n(cycle)), ("columns", Json::Arr(columns))])
    }

    /// The gates in front of one flip-flop or signal, with their values
    /// during a cycle. `what` is an output bit, or the check that failed.
    pub fn gates(&mut self, frame: &Frame, cycle: u64, what: &What) -> Result<Json, String> {
        self.go_to(frame, cycle);
        let snap = self.works.rig.soc.sim.snapshot();
        let d = self.works.rig.soc.design.clone();
        let nl = self.netlist.clone();
        let (root, title) = match *what {
            What::Output { bit, .. } => {
                let reg = d.regs.iter().position(|r| d.name_of(r.q) == "out.data").ok_or("no register out.data")?;
                let f = nl.dffs.iter().find(|f| f.reg == reg as u32 && f.bit as u32 == bit).ok_or("no flip-flop for this bit")?;
                (f.d, format!("out.data[{bit}]"))
            }
            What::Fault { cause, .. } => {
                let name = if matches!(cause, 1 | 5 | 7) { "mem.pmp_ok" } else if (24..=26).contains(&cause) { "mem.tag_ok" } else { "mem.exc" };
                let s = d.find(name).ok_or(format!("no signal {name}"))?;
                (nl.node_bits[s.id() as usize][0], name.to_string())
            }
            What::Safe => {
                let s = d.find("safe_active").ok_or("no signal safe_active")?;
                (nl.node_bits[s.id() as usize][0], "safe_active".into())
            }
        };
        let mut sim = GateSim::new(nl.clone(), 1);
        sim.load(&d, &snap);
        // Names of gates that carry a named signal.
        let mut names: HashMap<Lit, String> = HashMap::new();
        for id in d.named_nodes() {
            let bits = &nl.node_bits[id as usize];
            for (i, &g) in bits.iter().enumerate() {
                let name = if bits.len() == 1 { d.name_of(id) } else { format!("{}[{i}]", d.name_of(id)) };
                // The shortest name of several is the clearest.
                let e = names.entry(g).or_insert_with(|| name.clone());
                if name.len() < e.len() {
                    *e = name;
                }
            }
        }
        // Nearest gates first. A named signal is a good place to stop once
        // the picture is big enough.
        let mut depth: HashMap<Lit, u32> = HashMap::from([(root, 0)]);
        let mut order = vec![root];
        let mut i = 0;
        while i < order.len() {
            let g = order[i];
            i += 1;
            let dg = depth[&g];
            if dg >= 7 || (dg >= 3 && names.contains_key(&g)) {
                continue;
            }
            let (f, k) = nl.gates[g as usize].fanin();
            for &x in &f[..k] {
                if order.len() < 48 && !depth.contains_key(&x) {
                    depth.insert(x, dg + 1);
                    order.push(x);
                }
            }
        }
        let list = order
            .iter()
            .map(|&g| {
                let gate = nl.gates[g as usize];
                let (f, k) = gate.fanin();
                let origin = nl.origin[g as usize];
                Json::obj(vec![
                    ("id", n(g as u64)),
                    ("kind", Json::from(gate.kind())),
                    ("depth", n(depth[&g] as u64)),
                    ("value", Json::from(sim.bit(g, 0))),
                    ("name", names.get(&g).map_or(Json::Null, |s| Json::from(s.clone()))),
                    ("source", if matches!(gate, Gate::Const(_)) { Json::Null } else { Json::from(d.loc_of(origin)) }),
                    ("from", Json::Arr(f[..k].iter().filter(|x| depth.contains_key(x)).map(|&x| n(x as u64)).collect())),
                    ("cut", Json::from(k > 0 && f[..k].iter().any(|x| !depth.contains_key(x)))),
                ])
            })
            .collect();
        Ok(Json::obj(vec![
            ("title", Json::from(title)),
            ("cycle", n(cycle)),
            ("cone", n(nl.cone(root).len() as u64)),
            ("gates", Json::Arr(list)),
        ]))
    }
}

fn sim_out(sim: &mut quarry::Sim) -> u32 {
    sim.out("out_pins") as u32
}
