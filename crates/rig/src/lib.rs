//! The controller on the bench.
//!
//! [`Rig`] wires the simulated SoC to models of what sits around it: the SPI
//! flash, the analog converter, the contacts and the host on the console.
//! All of them see wires, one clock cycle at a time. [`works`] adds the plant.

pub mod works;

use firmware::boot::Host;
use menhir::adc::Adc;
use menhir::flash::Flash;
use menhir::pins::{LineRx, LineTx, Parity};
use menhir::tb::{Rt, Soc};
use menhir::Cfg;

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
}

pub struct Rig {
    pub soc: Soc,
    pub flash: Flash,
    pub adc: Adc,
    pub host: Host,
    pins: Pins,
    from_soc: LineRx,
    to_soc: LineTx,
    heard: usize,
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
        };
        Rig {
            soc,
            flash,
            adc: Adc::default(),
            host: Host::default(),
            pins,
            from_soc: LineRx::new(CONSOLE_BIT, Parity::None),
            to_soc: LineTx::new(CONSOLE_BIT, Parity::None),
            heard: 0,
        }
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
        while self.heard < self.from_soc.chars.len() {
            self.host.hear(self.from_soc.chars[self.heard].byte);
            self.heard += 1;
        }
        if self.to_soc.idle() {
            if let Some(c) = self.host.say() {
                self.to_soc.send(&[c]);
            }
        }
        let level = self.to_soc.level();
        self.soc.sim.set_input(self.pins.uart_rx, level as u64);
        rt
    }
}
