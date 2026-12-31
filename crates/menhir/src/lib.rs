//! `menhir`: the OBELISK processor and system-on-chip, described in `quarry`.
//!
//! [`build`] returns the whole SoC as one design: the pipelined core
//! ([`core`]), ROM, tagged RAM and the devices ([`periph`]). The same design
//! is simulated, lowered to gates, proved on and emitted as Verilog.
//!
//! The protections are build parameters ([`Cfg`]). The baseline used for
//! comparison is this source built with them switched off; nothing can switch
//! them at run time (decision D-008).

pub mod adc;
pub mod core;
pub mod flash;
pub mod periph;
pub mod pins;
pub mod tb;

use periph::Bus;
use quarry::dsl::*;
use quarry::Design;

/// Device slot numbers inside the device window (`0x1000_0000 + slot * 0x100`).
pub mod slot {
    pub const SYSCTL: u64 = 0;
    pub const UART0: u64 = 1;
    pub const TIMER: u64 = 2;
    pub const WDT: u64 = 3;
    pub const GPIO: u64 = 4;
    pub const SPI0: u64 = 5;
    pub const RS485: u64 = 6;
    pub const OUT: u64 = 7;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cfg {
    /// ROM size in words (a power of two).
    pub rom_words: u32,
    /// RAM size in words (a power of two).
    pub ram_words: u32,
    /// Hardware memory tags.
    pub tags: bool,
    /// Physical memory protection.
    pub pmp: bool,
    /// The watchdog and halt latch force the outputs to the safe state.
    pub safe_state: bool,
    /// Clock frequency, used only for the reset value of the baud dividers.
    pub clk_hz: u32,
    /// FIFO depths of the console and RS-485 ports (powers of two).
    pub uart0_fifo: u32,
    pub rs485_fifo: u32,
}

impl Default for Cfg {
    fn default() -> Cfg {
        Cfg {
            rom_words: 16 * 1024,
            ram_words: 32 * 1024,
            tags: true,
            pmp: true,
            safe_state: true,
            clk_hz: 10_000_000,
            uart0_fifo: 16,
            rs485_fifo: 256,
        }
    }
}

impl Cfg {
    /// A small configuration for tests that lower the design to gates.
    pub fn small() -> Cfg {
        Cfg { rom_words: 1024, ram_words: 1024, uart0_fifo: 4, rs485_fifo: 8, ..Cfg::default() }
    }

    /// The comparison baseline: every hardware protection compiled out.
    pub fn baseline(self) -> Cfg {
        Cfg { tags: false, pmp: false, safe_state: false, ..self }
    }
}

/// Build the SoC with `rom` as the boot ROM contents.
#[track_caller]
pub fn build(cfg: &Cfg, rom: &[u32]) -> Design {
    assert!(rom.len() <= cfg.rom_words as usize, "ROM image is larger than the ROM");
    let cfg = *cfg;
    quarry::dsl::build("obelisk", move || {
        let (io, inp) = core::core(&cfg, rom);

        // Outside pins.
        let uart0_rx = input("uart0_rx", 1);
        let rs485_rx = input("rs485_rx", 1);
        let spi_miso = input("spi_miso", 1);
        let gpio_in = input("gpio_in", 16);
        let key_pin = input("key", 1);

        let slot_sel = io.mmio_addr.bits(10, 8);
        let off = io.mmio_addr.bits(7, 0);
        let bus = |s: u64| Bus {
            off,
            wdata: io.mmio_wdata,
            we: io.mmio_we & slot_sel.eq(s),
            re: io.mmio_re & slot_sel.eq(s),
        };

        let baud_div = (cfg.clk_hz / 115_200) as u64 - 1;
        let w = periph::wdt(&bus(slot::WDT));
        let safe_active = wire("safe_active", 1);
        let key = periph::synchronise("key", key_pin, 0);
        let sys = periph::sysctl(&bus(slot::SYSCTL), *safe_active, key, w.locked);
        if cfg.safe_state {
            safe_active.assign(w.expired | sys.halted);
        } else {
            safe_active.assign(lit(0, 1));
        }
        let (timer_rdata, mtip) = periph::timer(&bus(slot::TIMER), io.mcycle);
        let out = periph::out_block(&bus(slot::OUT), *safe_active);
        let (gpio_rdata, leds) = periph::gpio(&bus(slot::GPIO), gpio_in);
        let spi = periph::spi(&bus(slot::SPI0), spi_miso);
        let uart0 = periph::uart("uart0", &bus(slot::UART0), uart0_rx, cfg.uart0_fifo, baud_div);
        let rs485 = periph::uart("rs485", &bus(slot::RS485), rs485_rx, cfg.rs485_fifo, baud_div);

        inp.mmio_rdata.assign(select(
            lit(0, 32),
            &[
                (slot_sel.eq(slot::SYSCTL), sys.rdata),
                (slot_sel.eq(slot::UART0), uart0.rdata),
                (slot_sel.eq(slot::TIMER), timer_rdata),
                (slot_sel.eq(slot::WDT), w.rdata),
                (slot_sel.eq(slot::GPIO), gpio_rdata),
                (slot_sel.eq(slot::SPI0), spi.rdata),
                (slot_sel.eq(slot::RS485), rs485.rdata),
                (slot_sel.eq(slot::OUT), out.rdata),
            ],
        ));
        inp.devtags.assign(sys.devtags);
        inp.mtip.assign(mtip);
        inp.meip.assign(uart0.irq | rs485.irq);

        output("uart0_tx", uart0.tx);
        output("rs485_tx", rs485.tx);
        output("rs485_de", rs485.de);
        output("spi_sclk", spi.sclk);
        output("spi_mosi", spi.mosi);
        output("spi_cs_n", !spi.cs);
        output("out_pins", out.pins);
        output("healthy", !*safe_active);
        output("wdt_heartbeat", w.heartbeat);
        output("leds", leds);
        output("halted", sys.halted);
        output("halt_code", sys.halt_code);
    })
}
