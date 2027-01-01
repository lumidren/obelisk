//! The live run: step the controller and the plant, notice what happens, and
//! keep a checkpoint at the start of every frame.

use crate::machine::{guest_region, Machine, OUTPUTS};
use cistern::{Fault, AT201, LT101, LT201};
use firmware::product::FRAME;
use rig::bus::{Piece, MALFORMED};
use rig::works::{Moment, Works, PANEL, PANEL_TARGET, RESET, START};
use std::collections::VecDeque;
use std::sync::Arc;

/// Frames that can be looked back at. A checkpoint is about 400 kB.
pub const HISTORY: usize = 240;
/// A frame record begins this many cycles before the control slot.
const LEAD: u64 = 200;
const EVENTS: usize = 400;
/// Frames in which a valve, a pump or the alarm changed, a task was stopped or
/// the outputs went safe are kept this much longer, so that an event in the
/// list can still be followed after the plant has been quiet for a while.
pub const KEPT: usize = 64;

#[derive(Clone)]
pub struct Frame {
    pub index: u64,
    pub start: Arc<Moment>,
    /// First cycle after it.
    pub end: u64,
    /// A hash of everything retired during the frame, to prove a replay right.
    pub digest: u64,
    pub complete: bool,
    /// Something other than a dosing stroke happened in it.
    pub notable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// An output pin changed.
    Output { bit: u32, on: bool },
    /// A task was stopped by the processor.
    Fault { cause: u32, pc: u32, addr: u32 },
    /// The outputs went to the safe state.
    Safe,
}

#[derive(Clone, Debug)]
pub struct Event {
    pub id: u64,
    pub cycle: u64,
    pub frame: u64,
    /// Plant time in seconds.
    pub time: f64,
    pub what: What,
}

pub fn mix(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(23)
}

/// What can be done to the plant and the controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    None,
    BrokenWire,
    StuckLevel,
    LyingChlorine,
    GarbledBus,
    CutBus,
    WriteMemory,
    DriveOutputs,
    StopTimer,
    HogProcessor,
}

pub const TROUBLES: [(Trouble, &str, &str); 10] = [
    (Trouble::None, "none", "Nothing"),
    (Trouble::BrokenWire, "wire", "LT-201: broken wire"),
    (Trouble::StuckLevel, "stuck", "LT-101: stuck"),
    (Trouble::LyingChlorine, "chlorine", "AT-201: reads 0.3 mg/l low"),
    (Trouble::GarbledBus, "garbled", "Field bus: malformed Modbus replies"),
    (Trouble::CutBus, "cut", "Field bus: cable cut"),
    (Trouble::WriteMemory, "memory", "Task writes the control program's memory"),
    (Trouble::DriveOutputs, "outputs", "Task drives the outputs itself"),
    (Trouble::StopTimer, "timer", "Task switches off the timer"),
    (Trouble::HogProcessor, "hog", "Task never gives the processor back"),
];

/// Every kind of malformed reply in turn.
fn any_malformed(reply: &[u8], n: u64) -> Vec<Piece> {
    MALFORMED[n as usize % MALFORMED.len()].1(reply, n)
}

pub struct Live {
    pub machine: Arc<Machine>,
    pub works: Works,
    pub frames: VecDeque<Frame>,
    /// Older frames with something notable in them, oldest first.
    pub kept: VecDeque<Frame>,
    /// How many frames `frames` holds.
    pub history: usize,
    pub events: VecDeque<Event>,
    pub trouble: Trouble,
    /// False until the kernel has started the control program.
    pub booted: bool,
    pub halted: bool,
    next_event: u64,
    frame_count: u64,
    boundary: u64,
    outputs: u32,
    fault_in_frame: bool,
    reset_frames: u32,
}

impl Live {
    pub fn new(machine: Arc<Machine>, seed: u64) -> Live {
        let works = machine.switch_on(seed);
        Live {
            machine,
            works,
            frames: VecDeque::new(),
            kept: VecDeque::new(),
            history: HISTORY,
            events: VecDeque::new(),
            trouble: Trouble::None,
            booted: false,
            halted: false,
            next_event: 1,
            frame_count: 0,
            boundary: 0,
            outputs: 0,
            fault_in_frame: false,
            reset_frames: 0,
        }
    }

    fn event(&mut self, cycle: u64, what: What) {
        let e = Event { id: self.next_event, cycle, frame: self.frame_count, time: self.works.plant.time, what };
        self.next_event += 1;
        // The dosing pump strokes all the time; its frames are not kept.
        if !matches!(what, What::Output { bit: 2, .. }) {
            if let Some(f) = self.frames.back_mut() {
                f.notable = true;
            }
        }
        self.events.push_back(e);
        if self.events.len() > EVENTS {
            self.events.pop_front();
        }
    }

    /// Run for a number of cycles.
    pub fn run(&mut self, cycles: u64) {
        let end = self.works.rig.cycle() + cycles;
        while self.works.rig.cycle() < end {
            if self.booted && self.works.rig.cycle() == self.boundary {
                self.open_frame(self.boundary + FRAME as u64);
            }
            let rt = self.works.step();
            let cycle = self.works.rig.cycle() - 1;
            if let Some(rt) = &rt {
                if self.booted {
                    if let Some(f) = self.frames.back_mut() {
                        f.digest = mix(f.digest, rt.cycle ^ (rt.pc as u64) << 32 ^ (rt.rd_data as u64) << 7);
                    }
                    if rt.trap && !rt.irq && !rt.priv_m && rt.cause != 8 && !self.fault_in_frame {
                        self.fault_in_frame = true;
                        self.event(rt.cycle, What::Fault { cause: rt.cause, pc: rt.pc, addr: rt.tval });
                    }
                } else if !rt.priv_m {
                    // The first instruction of a task: the kernel is up.
                    self.booted = true;
                    // The first frame starts late, so it is a little shorter.
                    self.open_frame(rt.cycle + FRAME as u64 - LEAD);
                }
            }
            let out = self.works.rig.outputs();
            if out != self.outputs {
                let changed = (out ^ self.outputs) & 0x1F;
                self.outputs = out;
                for (bit, _, _) in OUTPUTS {
                    if changed >> bit & 1 != 0 {
                        self.event(cycle, What::Output { bit, on: out >> bit & 1 != 0 });
                    }
                }
            }
            if !self.halted && cycle > 10 && !self.works.rig.healthy() {
                self.halted = true;
                self.event(cycle, What::Safe);
            }
        }
        // A frame that ends exactly here is complete even if no other follows:
        // a pause stops the run at this point.
        if self.booted && self.works.rig.cycle() == self.boundary {
            if let Some(f) = self.frames.back_mut() {
                f.complete = true;
            }
        }
    }

    fn open_frame(&mut self, end: u64) {
        self.boundary = end;
        self.fault_in_frame = false;
        if self.reset_frames > 0 {
            self.reset_frames -= 1;
            if self.reset_frames == 0 {
                self.works.buttons = START;
            }
        }
        if let Some(f) = self.frames.back_mut() {
            f.complete = true;
        }
        self.frame_count += 1;
        self.frames.push_back(Frame { index: self.frame_count, start: Arc::new(self.works.save()), end: self.boundary, digest: 0, complete: false, notable: false });
        while self.frames.len() > self.history {
            let old = self.frames.pop_front().unwrap();
            if old.notable {
                self.kept.push_back(old);
                if self.kept.len() > KEPT {
                    self.kept.pop_front();
                }
            }
        }
    }

    /// The complete frame that contains a cycle, if it is still remembered.
    pub fn frame_at(&self, cycle: u64) -> Option<&Frame> {
        self.frames.iter().rev().chain(self.kept.iter().rev()).find(|f| f.start.rig.sim.cycle <= cycle && f.complete && cycle < f.end)
    }

    /// Something from outside changed the run, so the open frame can no longer
    /// be replayed from its checkpoint. Start it again from here.
    fn checkpoint(&mut self) {
        if let Some(f) = self.frames.back_mut().filter(|f| !f.complete) {
            f.start = Arc::new(self.works.save());
            f.digest = 0;
        }
    }

    pub fn press_reset(&mut self) {
        self.works.buttons = START | RESET;
        self.reset_frames = 3;
        self.checkpoint();
    }

    pub fn demand(&mut self, share: f64) {
        self.works.plant.demand = share.clamp(0.0, 1.0);
        self.checkpoint();
    }

    /// What the operator asks for on the panel, in hundredths of a mg/l.
    pub fn panel(&mut self, target: u16) {
        self.works.rig.bus.stations[PANEL].holding[PANEL_TARGET] = target.min(200);
        self.checkpoint();
    }

    /// A word of a task's global variable.
    pub fn task_word(&self, task: usize, name: &str, i: u32) -> u32 {
        self.machine.image.tasks[task].global(name).map_or(0, |g| self.works.rig.soc.ram_word(g.addr + 4 * i))
    }

    /// Cause one kind of trouble; the one before ends.
    pub fn cause(&mut self, t: Trouble) {
        for s in &mut self.works.plant.sensors {
            s.fail(Fault::None);
        }
        self.trouble = t;
        let bus = &mut self.works.rig.bus;
        bus.cut = t == Trouble::CutBus;
        bus.spoil = (t == Trouble::GarbledBus).then_some(any_malformed);
        let sensors = &mut self.works.plant.sensors;
        match t {
            Trouble::BrokenWire => sensors[LT201].fail(Fault::Open),
            Trouble::StuckLevel => sensors[LT101].fail(Fault::Stuck),
            Trouble::LyingChlorine => sensors[AT201].fail(Fault::Offset(-0.3)),
            _ => {}
        }
        let running = self.machine.address("running").expect("water.st has 'running'");
        let code = match t {
            Trouble::WriteMemory => format!("li t0, {running}\ntop: sw zero, 0(t0)\n j top"),
            Trouble::DriveOutputs => "li t0, 0x10000700\n li t1, 0x0F\ntop: sw t1, 0(t0)\n j top".into(),
            Trouble::StopTimer => "li t0, 0x10000208\n li t1, -1\n sw t1, 4(t0)\n sw t1, 0(t0)\ntop: j top".into(),
            Trouble::HogProcessor => "li t0, -1\n li t1, 7\ntop: div t2, t0, t1\n j top".into(),
            _ => String::new(),
        };
        self.replace_guest(&code);
        self.checkpoint();
    }

    /// Put other machine code in the place of the diagnostics task, as an
    /// attacker inside that task could. Empty text brings the original back.
    /// Every free word jumps to the start, so the task gets there from
    /// wherever it was interrupted.
    fn replace_guest(&mut self, code: &str) {
        let region = guest_region();
        let words = if code.is_empty() {
            self.machine.image.tasks[1].program.words.clone()
        } else {
            rvasm::assemble(code, region.start).expect("the trouble assembles").words
        };
        let sim = &mut self.works.rig.soc.sim;
        let ram = self.works.rig.soc.ram;
        // The task keeps its owner tag; the comparison build has none.
        let tag = if self.machine.protected { 2u64 << 32 } else { 0 };
        for (i, a) in region.clone().step_by(4).enumerate() {
            let w = words.get(i).copied().unwrap_or_else(|| rvasm::enc::jal(0, region.start as i32 - a as i32));
            sim.mem_poke(ram, ((a - 0x8000_0000) / 4) as usize, tag | w as u64);
        }
        // Send the task there now: its saved context gets the entry address.
        let ctx = (self.machine.kernel_address("ctx") + 128 - 0x8000_0000) / 4;
        let v = sim.mem_peek(ram, ctx as usize);
        sim.mem_poke(ram, ctx as usize, v & !0xFFFF_FFFF | region.start as u64);
    }

    /// What the control program says is wrong: its `trouble` word.
    pub fn kernel_trouble(&self) -> u32 {
        self.machine.address("__out").map_or(0, |a| self.works.rig.soc.ram_word(a + 8))
    }

    /// Kernel counters for the page.
    pub fn kernel(&self, name: &str, i: u32) -> u32 {
        self.works.rig.soc.ram_word(self.machine.kernel_address(name) + 4 * i)
    }
}
