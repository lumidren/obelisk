//! Waveform recording with source locations.
//!
//! A [`Wave`] holds, for a chosen set of signals, one value per recorded
//! cycle. Every signal keeps its full hierarchical name, its width and the
//! `file:line:col` of the Rust line that created it. The microscope reads
//! these records to answer "what was this signal in that cycle, and where in
//! the source does it come from".
//!
//! Output formats: VCD for any external waveform viewer, and JSON for the
//! microscope and for tests.

use crate::gate::GateSim;
use crate::ir::*;
use crate::sim::Sim;
use kit::Json;
use std::fmt::Write;

#[derive(Clone, Debug)]
pub struct Probe {
    pub node: NodeId,
    pub name: String,
    pub width: u32,
    /// `file:line:col` of the line that created the signal.
    pub src: String,
    /// What kind of node it is: `reg`, `input`, `add`, ...
    pub kind: &'static str,
}

#[derive(Clone, Debug)]
pub struct Wave {
    pub design: String,
    pub probes: Vec<Probe>,
    /// Cycle number of each recorded row.
    pub cycles: Vec<u64>,
    /// `cols[probe][row]`
    pub cols: Vec<Vec<u64>>,
}

impl Wave {
    /// Record the given nodes.
    pub fn new(d: &Design, nodes: &[NodeId]) -> Wave {
        let probes: Vec<Probe> = nodes
            .iter()
            .map(|&id| Probe {
                node: id,
                name: d.name_of(id),
                width: d.nodes[id as usize].w as u32,
                src: d.loc_of(id),
                kind: d.nodes[id as usize].op.mnemonic(),
            })
            .collect();
        Wave { design: d.name.clone(), cols: vec![Vec::new(); probes.len()], probes, cycles: Vec::new() }
    }

    /// Record every named signal of the design.
    pub fn all_named(d: &Design) -> Wave {
        Wave::new(d, &d.named_nodes())
    }

    /// Record signals by full name. Panics on an unknown name.
    pub fn of(d: &Design, names: &[&str]) -> Wave {
        let ids: Vec<NodeId> = names
            .iter()
            .map(|n| d.find(n).unwrap_or_else(|| panic!("no signal named '{n}'")).id())
            .collect();
        Wave::new(d, &ids)
    }

    /// Record the current cycle of a fast simulation. Call before `tick`.
    pub fn sample(&mut self, sim: &mut Sim) {
        let cycle = sim.cycle();
        let vals = sim.values();
        for (i, p) in self.probes.iter().enumerate() {
            self.cols[i].push(vals[p.node as usize]);
        }
        self.cycles.push(cycle);
    }

    /// Record the current cycle of one lane of a gate-level simulation.
    pub fn sample_gate(&mut self, sim: &mut GateSim, lane: usize) {
        for (i, p) in self.probes.iter().enumerate() {
            let v = sim.node(p.node, lane);
            self.cols[i].push(v);
        }
        self.cycles.push(sim.cycle());
    }

    pub fn len(&self) -> usize {
        self.cycles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cycles.is_empty()
    }

    pub fn probe(&self, name: &str) -> Option<usize> {
        self.probes.iter().position(|p| p.name == name)
    }

    /// Value of a signal at a recorded cycle number.
    pub fn at(&self, name: &str, cycle: u64) -> Option<u64> {
        let p = self.probe(name)?;
        let row = self.cycles.iter().position(|&c| c == cycle)?;
        Some(self.cols[p][row])
    }

    /// The cycles at which a signal changed, with the new value. The first
    /// recorded row always counts as a change.
    pub fn changes(&self, probe: usize) -> Vec<(u64, u64)> {
        let mut out = Vec::new();
        let mut last = None;
        for (row, &v) in self.cols[probe].iter().enumerate() {
            if last != Some(v) {
                out.push((self.cycles[row], v));
                last = Some(v);
            }
        }
        out
    }

    /// Value Change Dump, one time unit per clock cycle.
    pub fn to_vcd(&self) -> String {
        let mut t = String::new();
        writeln!(t, "$comment OBELISK quarry waveform of design {} $end", self.design).unwrap();
        writeln!(t, "$timescale 1 ns $end").unwrap();
        let ident = |i: usize| -> String {
            let mut n = i;
            let mut s = String::new();
            loop {
                s.push((33 + (n % 94)) as u8 as char);
                n /= 94;
                if n == 0 {
                    break;
                }
            }
            s
        };
        // Emit nested scopes from the dotted names.
        let mut order: Vec<usize> = (0..self.probes.len()).collect();
        order.sort_by(|&a, &b| {
            let pa: Vec<&str> = self.probes[a].name.split('.').collect();
            let pb: Vec<&str> = self.probes[b].name.split('.').collect();
            pa[..pa.len() - 1].cmp(&pb[..pb.len() - 1]).then(a.cmp(&b))
        });
        let mut open: Vec<String> = Vec::new();
        writeln!(t, "$scope module {} $end", self.design).unwrap();
        for &i in &order {
            let p = &self.probes[i];
            let parts: Vec<&str> = p.name.split('.').collect();
            let (path, leaf) = parts.split_at(parts.len() - 1);
            let mut common = 0;
            while common < open.len() && common < path.len() && open[common] == path[common] {
                common += 1;
            }
            while open.len() > common {
                writeln!(t, "$upscope $end").unwrap();
                open.pop();
            }
            for seg in &path[common..] {
                writeln!(t, "$scope module {seg} $end").unwrap();
                open.push(seg.to_string());
            }
            writeln!(t, "$var wire {} {} {} $end", p.width, ident(i), leaf[0]).unwrap();
        }
        for _ in 0..=open.len() {
            writeln!(t, "$upscope $end").unwrap();
        }
        writeln!(t, "$enddefinitions $end").unwrap();
        let mut last: Vec<Option<u64>> = vec![None; self.probes.len()];
        for row in 0..self.cycles.len() {
            let mut any = false;
            for (i, p) in self.probes.iter().enumerate() {
                let v = self.cols[i][row];
                if last[i] == Some(v) {
                    continue;
                }
                if !any {
                    writeln!(t, "#{}", self.cycles[row]).unwrap();
                    any = true;
                }
                if p.width == 1 {
                    writeln!(t, "{}{}", v & 1, ident(i)).unwrap();
                } else {
                    writeln!(t, "b{:b} {}", v, ident(i)).unwrap();
                }
                last[i] = Some(v);
            }
        }
        if let Some(&c) = self.cycles.last() {
            writeln!(t, "#{}", c + 1).unwrap();
        }
        t
    }

    /// JSON form: every signal with name, width, kind, source location and
    /// its values as hexadecimal strings.
    pub fn to_json(&self) -> Json {
        let signals: Vec<Json> = self
            .probes
            .iter()
            .enumerate()
            .map(|(i, p)| {
                Json::obj(vec![
                    ("name", p.name.clone().into()),
                    ("width", p.width.into()),
                    ("kind", p.kind.into()),
                    ("src", p.src.clone().into()),
                    (
                        "values",
                        Json::Arr(self.cols[i].iter().map(|v| Json::Str(format!("{v:x}"))).collect()),
                    ),
                ])
            })
            .collect();
        Json::obj(vec![
            ("design", self.design.clone().into()),
            ("cycles", Json::Arr(self.cycles.iter().map(|&c| Json::Int(c as i64)).collect())),
            ("signals", Json::Arr(signals)),
        ])
    }
}
