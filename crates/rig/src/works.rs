//! The controller connected to the simulated water plant by plain wires:
//! loop currents on the analog converter, buttons on the digital inputs,
//! valve and pumps on the digital outputs. Two Modbus stations hang on the
//! field bus: the intake, which knows where V-101 stands, and the operator
//! panel, which sets the chlorine target and shows what goes on.

use crate::bus::Bus;
use crate::{Rig, Saved};
use cistern::modbus::Station;
use cistern::{Commands, Plant};
use firmware::product::{FRAME, SCAN_MS};
use menhir::tb::Rt;

pub const START: u32 = 1;
pub const RESET: u32 = 2;

/// Places in [`Bus::stations`], and registers of the panel.
pub const INTAKE: usize = 0;
pub const PANEL: usize = 1;
pub const PANEL_TARGET: usize = 0;
pub const PANEL_DISPLAY: usize = 16;

fn stations() -> Bus {
    let mut panel = Station::new(2, 0, 21);
    panel.holding[PANEL_TARGET] = 50;
    Bus::new(vec![Station::new(1, 2, 0), panel])
}

pub struct Works {
    pub rig: Rig,
    pub plant: Plant,
    pub buttons: u32,
    /// What the outputs told the plant last.
    pub commands: Commands,
    pub alarm: bool,
    next: u64,
}

/// A moment of the whole run.
#[derive(Clone)]
pub struct Moment {
    pub rig: Saved,
    pub plant: Plant,
    buttons: u32,
    commands: Commands,
    alarm: bool,
    next: u64,
}

pub fn commands(outputs: u32) -> Commands {
    Commands {
        v101_open: outputs & 1 != 0,
        p101_run: outputs & 2 != 0,
        p201_run: outputs & 4 != 0,
        p201_rate: 1000,
        p301_run: outputs & 8 != 0,
    }
}

impl Works {
    pub fn new(mut rig: Rig, plant: Plant) -> Works {
        rig.bus = stations();
        let next = rig.cycle();
        Works { rig, plant, buttons: START, commands: Commands::default(), alarm: false, next }
    }

    /// One clock cycle. The plant advances once per frame length.
    pub fn step(&mut self) -> Option<Rt> {
        self.before_edge();
        self.rig.step()
    }

    /// The plant's part of a cycle: what the pins see when the clock edge comes.
    pub fn before_edge(&mut self) {
        if self.rig.cycle() >= self.next {
            self.next += FRAME as u64;
            let out = self.rig.outputs();
            self.commands = commands(out);
            self.alarm = out & 0x10 != 0;
            self.plant.step(&self.commands, SCAN_MS as f64 / 1000.0);
            for (i, s) in self.plant.sensors.iter().enumerate() {
                self.rig.adc.set_microamps(i, s.microamps());
            }
            self.rig.contacts(self.buttons);
            self.rig.bus.stations[INTAKE].input = vec![(1000.0 * self.plant.v101) as u16, 2000];
        }
    }

    pub fn save(&self) -> Moment {
        Moment { rig: self.rig.save(), plant: self.plant.clone(), buttons: self.buttons, commands: self.commands, alarm: self.alarm, next: self.next }
    }

    pub fn restore(&mut self, m: &Moment) {
        self.rig.restore(&m.rig);
        self.plant = m.plant.clone();
        (self.buttons, self.commands, self.alarm, self.next) = (m.buttons, m.commands, m.alarm, m.next);
    }
}
