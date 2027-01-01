//! The controller on the bench.
//!
//! [`Rig`] wires the simulated SoC to models of what sits around it: the SPI
//! flash, the analog converter, the contacts and the host on the console.
//! All of them see wires, one clock cycle at a time. [`works`] adds the plant.

pub mod bus;
pub mod works;

use bus::Bus;

use firmware::boot::Host;
use menhir::adc::Adc;
use menhir::flash::Flash;
use menhir::pins::{LineRx, LineTx, Parity};
use menhir::tb::{Rt, Soc};
use menhir::Cfg;
use quarry::Snapshot;

/// Clock cycles per bit on the console: 115200 baud at 10 MHz, as the UART
/// comes out of reset.
pub const CONSOLE_BIT: u32 = 86;

struct Pins {
    uart_tx: usize,
    sclk: usize,
    mosi: usize,
    cs_n: usize,
    out: usize,
    healthy: usize,
    // Inputs.
    uart_rx: usize,
    miso: usize,
    key: usize,
    gpio: usize,
    rs485_tx: usize,
    rs485_de: usize,
    rs485_rx: usize,
}

pub struct Rig {
    pub soc: Soc,
    pub flash: Flash,
    pub adc: Adc,
    pub host: Host,
    pub bus: Bus,
    pins: Pins,
    from_soc: LineRx,
    to_soc: LineTx,
}

/// Everything about a [`Rig`] that a later cycle can depend on, except the
/// flash: it must be idle, and its contents must not change afterwards.
#[derive(Clone)]
pub struct Saved {
    pub sim: Snapshot,
    adc: Adc,
    host: Host,
    bus: Bus,
    from_soc: LineRx,
    to_soc: LineTx,
}

impl Rig {
    /// A controller with this boot ROM and flash, just switched on.
    pub fn new(cfg: &Cfg, rom: &[u32], flash: Flash) -> Rig {
        let soc = flint::soc(cfg, rom);
        let out = |n: &str| soc.design.outputs.iter().position(|p| p.name == n).unwrap_or_else(|| panic!("no output {n}"));
        let inp = |n: &str| soc.design.input(n).unwrap_or_else(|| panic!("no input {n}"));
        let pins = Pins {
            uart_tx: out("uart0_tx"),
            sclk: out("spi_sclk"),
            mosi: out("spi_mosi"),
            cs_n: out("spi_cs_n"),
            out: out("out_pins"),
            healthy: out("healthy"),
            uart_rx: inp("uart0_rx"),
            miso: inp("spi_miso"),
            key: inp("key"),
            gpio: inp("gpio_in"),
            rs485_tx: out("rs485_tx"),
            rs485_de: out("rs485_de"),
            rs485_rx: inp("rs485_rx"),
        };
        Rig {
            soc,
            flash,
            adc: Adc::default(),
            host: Host::default(),
            bus: Bus::new(Vec::new()),
            pins,
            from_soc: LineRx::new(CONSOLE_BIT, Parity::None),
            to_soc: LineTx::new(CONSOLE_BIT, Parity::None),
        }
    }

    pub fn save(&self) -> Saved {
        Saved {
            sim: self.soc.sim.snapshot(),
            adc: self.adc.clone(),
            host: self.host.clone(),
            bus: self.bus.clone(),
            from_soc: self.from_soc.clone(),
            to_soc: self.to_soc.clone(),
        }
    }

    pub fn restore(&mut self, s: &Saved) {
        self.soc.sim.restore(&s.sim);
        self.adc = s.adc.clone();
        self.host = s.host.clone();
        self.bus = s.bus.clone();
        self.from_soc = s.from_soc.clone();
        self.to_soc = s.to_soc.clone();
    }

    /// The key switch that allows updates.
    pub fn key(&mut self, on: bool) {
        self.soc.sim.set_input(self.pins.key, on as u64);
    }

    /// The sixteen digital inputs.
    pub fn contacts(&mut self, v: u32) {
        self.soc.sim.set_input(self.pins.gpio, v as u64);
    }

    pub fn cycle(&self) -> u64 {
        self.soc.sim.cycle()
    }

    /// The digital outputs during the last cycle.
    pub fn outputs(&self) -> u32 {
        self.soc.last_out(self.pins.out) as u32
    }

    pub fn healthy(&self) -> bool {
        self.soc.last_out(self.pins.healthy) != 0
    }

    /// One clock cycle.
    pub fn step(&mut self) -> Option<Rt> {
        let rt = self.soc.step();
        let o = |i: usize| self.soc.last_out(i);
        let (tx, sclk, mosi, cs) = (o(self.pins.uart_tx), o(self.pins.sclk), o(self.pins.mosi), o(self.pins.cs_n));
        let miso = self.flash.pins(sclk != 0, mosi != 0, cs & 1 != 0);
        let analog = self.adc.pins(sclk != 0, mosi != 0, cs & 2 != 0);
        // Both chips leave the line alone while they are not selected.
        self.soc.sim.set_input(self.pins.miso, (miso && analog) as u64);
        self.from_soc.sample(tx != 0);
        for c in self.from_soc.chars.drain(..) {
            self.host.hear(c.byte);
        }
        if self.to_soc.idle() {
            if let Some(c) = self.host.say() {
                self.to_soc.send(&[c]);
            }
        }
        let level = self.to_soc.level();
        self.soc.sim.set_input(self.pins.uart_rx, level as u64);
        let (tx, drive) = (self.soc.last_out(self.pins.rs485_tx), self.soc.last_out(self.pins.rs485_de));
        let level = self.bus.step(tx != 0, drive != 0);
        self.soc.sim.set_input(self.pins.rs485_rx, level as u64);
        rt
    }
}
