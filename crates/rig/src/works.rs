//! The controller connected to the simulated water plant by plain wires:
//! loop currents on the analog converter, buttons on the digital inputs,
//! valve and pumps on the digital outputs.

use crate::{Rig, Saved};
use cistern::{Commands, Plant};
use firmware::product::{FRAME, SCAN_MS};
use menhir::tb::Rt;

pub const START: u32 = 1;
pub const RESET: u32 = 2;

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
    pub fn new(rig: Rig, plant: Plant) -> Works {
        let next = rig.cycle();
        Works { rig, plant, buttons: START, commands: Commands::default(), alarm: false, next }
    }

    /// One clock cycle. The plant advances once per frame length.
    pub fn step(&mut self) -> Option<Rt> {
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
        }
        self.rig.step()
    }

    pub fn save(&self) -> Moment {
        Moment { rig: self.rig.save(), plant: self.plant.clone(), buttons: self.buttons, commands: self.commands, alarm: self.alarm, next: self.next }
    }

    pub fn restore(&mut self, m: &Moment) {
        self.rig.restore(&m.rig);
        self.plant = m.plant.clone();
        (self.buttons, self.commands, self.alarm, self.next) = (m.buttons, m.commands, m.alarm, m.next);
    }

    /// The cycle at which the plant advances next; part of the state of a run.
    pub fn next_plant_step(&self) -> u64 {
        self.next
    }

    pub fn set_next_plant_step(&mut self, cycle: u64) {
        self.next = cycle;
    }
}
