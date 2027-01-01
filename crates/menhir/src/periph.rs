//! The devices of the SoC. Each one sits in a 256-byte slot of the device
//! window and is reached through a [`Bus`]: an offset, write data and one-cycle
//! read and write strobes that are only ever raised by an instruction that
//! commits. A device therefore never sees a speculative access.

use quarry::dsl::*;
use quarry::Sig;

/// One device's view of the bus.
#[derive(Clone, Copy)]
pub struct Bus {
    /// Byte offset inside the slot.
    pub off: Sig,
    pub wdata: Sig,
    pub we: Sig,
    pub re: Sig,
}

impl Bus {
    /// Write strobe for the register at `off`.
    #[track_caller]
    pub fn wr(&self, off: u64) -> Sig {
        self.we & self.off.eq(off)
    }
    /// Read strobe for the register at `off`.
    #[track_caller]
    pub fn rd(&self, off: u64) -> Sig {
        self.re & self.off.eq(off)
    }
    /// Read data: the value of the register selected by the offset.
    #[track_caller]
    pub fn mux(&self, regs: &[(u64, Sig)]) -> Sig {
        let cases: Vec<(Sig, Sig)> = regs.iter().map(|&(o, v)| (self.off.eq(o), v.zext(32))).collect();
        select(lit(0, 32), &cases)
    }
}

/// Two flip-flops between an outside pin and the logic.
#[track_caller]
pub fn synchronise(name: &str, pin: Sig, idle: u64) -> Sig {
    let w = pin.width();
    let a = reg(&format!("{name}_meta"), w, idle);
    let b = reg(&format!("{name}_sync"), w, idle);
    a.next(pin);
    b.next(*a);
    *b
}

pub struct Sysctl {
    pub rdata: Sig,
    /// Owner tag of every device slot, 4 bits each; slot 0 is always 0.
    pub devtags: Sig,
    pub halted: Sig,
    pub halt_code: Sig,
}

/// SYSCTL: identification, status, device owner tags and the halt latch.
pub fn sysctl(bus: &Bus, safe_active: Sig, key: Sig, wdt_locked: Sig) -> Sysctl {
    scope("sysctl", || {
        let tags = reg("devtag", 28, 0);
        let lock = reg("devlock", 1, 0);
        let halted = reg("halted", 1, 0);
        let code = reg("halt_code", 16, 0);
        // Slot 0 is SYSCTL itself: its tag is not stored and reads as 0, so
        // the device that hands out ownership can never be handed out.
        tags.when(bus.wr(0x08) & !*lock, bus.wdata.bits(31, 4));
        lock.when(bus.wr(0x0C) & bus.wdata.bit(0), 1);
        code.when(bus.wr(0x10) & !*halted, bus.wdata.bits(15, 0));
        halted.when(bus.wr(0x10), 1);
        let devtags = cat(&[*tags, lit(0, 4)]).named("devtags");
        let status = cat(&[wdt_locked, key, safe_active]);
        let rdata = bus.mux(&[
            (0x00, lit(0x0BE1_15C0, 32)),
            (0x04, status),
            (0x08, devtags),
            (0x0C, *lock),
            (0x10, cat(&[*halted, lit(0, 15), *code])),
        ]);
        Sysctl { rdata, devtags, halted: *halted, halt_code: *code }
    })
}

/// TIMER: `mtime` is the cycle counter; `mtimecmp` raises the timer interrupt.
pub fn timer(bus: &Bus, mcycle: Sig) -> (Sig, Sig) {
    scope("timer", || {
        let cmp_lo = reg("mtimecmp_lo", 32, 0xFFFF_FFFF);
        let cmp_hi = reg("mtimecmp_hi", 32, 0xFFFF_FFFF);
        cmp_lo.when(bus.wr(0x08), bus.wdata);
        cmp_hi.when(bus.wr(0x0C), bus.wdata);
        let mtip = mcycle.geu(cat(&[*cmp_hi, *cmp_lo])).named("mtip");
        let rdata = bus.mux(&[
            (0x00, mcycle.bits(31, 0)),
            (0x04, mcycle.bits(63, 32)),
            (0x08, *cmp_lo),
            (0x0C, *cmp_hi),
        ]);
        (rdata, mtip)
    })
}

pub struct Wdt {
    pub rdata: Sig,
    pub expired: Sig,
    pub locked: Sig,
    /// Toggles on every accepted kick; feeds the external hardware watchdog.
    pub heartbeat: Sig,
}

pub const WDT_KEY: u64 = 0x5AFE_C0DE;

/// WDT: a down counter. `expired` is sticky until reset. Once locked, the
/// period and the enable bit cannot change (claim C5).
pub fn wdt(bus: &Bus) -> Wdt {
    scope("wdt", || {
        let period = reg("period", 32, 0xFFFF_FFFF);
        let count = reg("count", 32, 0xFFFF_FFFF);
        let enable = reg("enable", 1, 0);
        let lock = reg("lock", 1, 0);
        let expired = reg("expired", 1, 0);
        let hb = reg("heartbeat", 1, 0);
        let kick = (bus.wr(0x00) & bus.wdata.eq(WDT_KEY) & !*expired).named("kick");
        let set_period = (bus.wr(0x04) & !*lock).named("set_period");
        let running = (*enable & !*expired).named("running");
        let timeout = (running & count.is_zero() & !kick).named("timeout");
        // The count stops at zero; it never wraps to a large value.
        count.when(running & count.any(), *count - 1);
        count.when(set_period, bus.wdata);
        count.when(kick, *period);
        period.when(set_period, bus.wdata);
        enable.when(bus.wr(0x08) & !*lock, bus.wdata.bit(0));
        lock.when(bus.wr(0x08) & bus.wdata.bit(1), 1);
        expired.when(timeout, 1);
        hb.when(kick, !*hb);
        let rdata = bus.mux(&[
            (0x04, *period),
            (0x08, cat(&[*lock, *enable])),
            (0x0C, cat(&[*hb, *lock, *enable, *expired])),
            (0x10, *count),
        ]);
        Wdt { rdata, expired: *expired, locked: *lock, heartbeat: *hb }
    })
}

pub struct OutBlock {
    pub rdata: Sig,
    pub pins: Sig,
}

/// OUT: the digital outputs. While `safe_active` is high the pins show the
/// safe-state word instead of the output word (claim C4).
pub fn out_block(bus: &Bus, safe_active: Sig) -> OutBlock {
    scope("out", || {
        let data = reg("data", 16, 0);
        let safe = reg("safe", 16, 0);
        let lock = reg("lock", 1, 0);
        data.when(bus.wr(0x00), bus.wdata.bits(15, 0));
        safe.when(bus.wr(0x04) & !*lock, bus.wdata.bits(15, 0));
        lock.when(bus.wr(0x08) & bus.wdata.bit(0), 1);
        let pins = mux(safe_active, *safe, *data).named("pins");
        let rdata = bus.mux(&[(0x00, *data), (0x04, *safe), (0x08, *lock), (0x0C, pins)]);
        OutBlock { rdata, pins }
    })
}

/// GPIO: sixteen synchronised inputs and eight LEDs.
pub fn gpio(bus: &Bus, pins_in: Sig) -> (Sig, Sig) {
    scope("gpio", || {
        let inputs = synchronise("in", pins_in, 0);
        let led = reg("led", 8, 0);
        led.when(bus.wr(0x04), bus.wdata.bits(7, 0));
        (bus.mux(&[(0x00, inputs), (0x04, *led)]), *led)
    })
}

pub struct Spi {
    pub rdata: Sig,
    pub sclk: Sig,
    pub mosi: Sig,
    /// Chip selects as written (1 = selected); the pins are active low.
    pub cs: Sig,
}

/// SPI0: a byte-at-a-time master, mode 0, most significant bit first.
pub fn spi(bus: &Bus, miso: Sig) -> Spi {
    scope("spi", || {
        let div = reg("div", 8, 0);
        let cs = reg("cs", 2, 0);
        let shift = reg("shift", 8, 0);
        let sampled = reg("sampled", 1, 0);
        let busy = reg("busy", 1, 0);
        let phase = reg("phase", 4, 0);
        let divcnt = reg("divcnt", 8, 0);
        let start = (bus.wr(0x00) & !*busy).named("start");
        let tick = (*busy & divcnt.is_zero()).named("tick");
        let rising = tick & !phase.bit(0);
        let falling = tick & phase.bit(0);
        divcnt.when(*busy, *divcnt - 1);
        divcnt.when(tick, *div);
        sampled.when(rising, miso);
        shift.when(falling, cat(&[shift.bits(6, 0), *sampled]));
        phase.when(tick, *phase + 1);
        busy.when(tick & phase.eq(15), 0);
        shift.when(start, bus.wdata.bits(7, 0));
        phase.when(start, 0);
        divcnt.when(start, *div);
        busy.when(start, 1);
        div.when(bus.wr(0x08), bus.wdata.bits(7, 0));
        cs.when(bus.wr(0x0C), bus.wdata.bits(1, 0));
        // A chip select that has been locked stays off until the next reset.
        // The boot ROM locks the flash before it starts the image, so the
        // task that owns this bus for the converter cannot reach the flash.
        let lock = reg("lock", 2, 0);
        lock.when(bus.wr(0x10), *lock | bus.wdata.bits(1, 0));
        let rdata = bus.mux(&[(0x00, *shift), (0x04, *busy), (0x08, *div), (0x0C, *cs), (0x10, *lock)]);
        Spi { rdata, sclk: (*busy & phase.bit(0)).named("sclk"), mosi: shift.bit(7).named("mosi"), cs: (*cs & !*lock).named("select") }
    })
}

/// A count of silent bits that means more than 1.5 characters of silence.
pub const TORN_BITS: u64 = 18;

pub struct Uart {
    pub rdata: Sig,
    pub tx: Sig,
    /// High while a frame is being sent: the RS-485 driver enable.
    pub de: Sig,
    pub irq: Sig,
}

/// A UART with transmit and receive FIFOs.
///
/// The FIFOs are as deep as the longest frame the port must carry, so a task
/// can hand over or collect a whole frame inside its own time slot and the
/// port never needs an interrupt that could disturb another task.
///
/// CTRL: bit 0 parity on, bit 1 odd, bit 2 interrupt on data, bit 3 interrupt
/// on a frame gap, bit 4 mark torn frames, bits 15:8 the frame gap in bits.
/// A torn frame has a silence inside it that is longer than 1.5 characters
/// but too short to end it. Modbus RTU wants such a frame thrown away, and
/// only the receiver sees the silence. A character that arrives behind a frame
/// which software has not collected yet is marked too, so that two halves
/// never look like one frame.
pub fn uart(name: &str, bus: &Bus, rx_pin: Sig, depth: u32, reset_div: u64) -> Uart {
    scope(name, || {
        let aw = depth.trailing_zeros();
        let div = reg("div", 16, reset_div);
        let ctrl = reg("ctrl", 16, 38 << 8);
        div.when(bus.wr(0x08), bus.wdata.bits(15, 0));
        ctrl.when(bus.wr(0x0C), bus.wdata.bits(15, 0));
        let parity_en = ctrl.bit(0);
        let parity_odd = ctrl.bit(1);
        let nbits = mux(parity_en, lit(11, 4), lit(10, 4));

        // ---- transmit ----
        let (tx, tx_full, tx_idle) = scope("tx", || {
            let fifo = mem("fifo", depth, 8);
            let wp = reg("wp", aw, 0);
            let rp = reg("rp", aw, 0);
            let cnt = reg("cnt", aw + 1, 0);
            let busy = reg("busy", 1, 0);
            let shift = reg("shift", 11, 0x7FF);
            let left = reg("left", 4, 0);
            let divcnt = reg("divcnt", 16, 0);
            let full = cnt.eq(depth).named("full");
            let empty = cnt.is_zero().named("empty");
            let push = (bus.wr(0x00) & !full).named("push");
            let pop = (!*busy & !empty).named("pop");
            fifo.write(push, *wp, bus.wdata.bits(7, 0));
            wp.when(push, *wp + 1);
            rp.when(pop, *rp + 1);
            cnt.when(push & !pop, *cnt + 1);
            cnt.when(pop & !push, *cnt - 1);
            let byte = fifo.read(*rp);
            let parity = byte.parity() ^ parity_odd;
            // Sent least significant bit first: start, data, [parity], stop.
            let frame = cat(&[lit(1, 1), mux(parity_en, parity, lit(1, 1)), byte, lit(0, 1)]);
            let tick = (*busy & divcnt.is_zero()).named("tick");
            divcnt.when(*busy, *divcnt - 1);
            divcnt.when(tick, *div);
            shift.when(tick, cat(&[lit(1, 1), shift.bits(10, 1)]));
            left.when(tick, *left - 1);
            busy.when(tick & left.eq(1), 0);
            shift.when(pop, frame);
            left.when(pop, nbits);
            divcnt.when(pop, *div);
            busy.when(pop, 1);
            let line = mux(*busy, shift.bit(0), lit(1, 1)).named("line");
            (line, full, (empty & !*busy).named("idle"))
        });

        // ---- receive ----
        let (rx_word, rx_empty, rx_full, rx_cnt, overrun, gap) = scope("rx", || {
            let line = synchronise("line", rx_pin, 1);
            let fifo = mem("fifo", depth, 9);
            let wp = reg("wp", aw, 0);
            let rp = reg("rp", aw, 0);
            let cnt = reg("cnt", aw + 1, 0);
            let busy = reg("busy", 1, 0);
            let idx = reg("idx", 4, 0);
            let data = reg("data", 8, 0);
            let par = reg("par", 1, 0);
            let divcnt = reg("divcnt", 16, 0);
            let overrun = reg("overrun", 1, 0);
            let full = cnt.eq(depth).named("full");
            let empty = cnt.is_zero().named("empty");
            let begin = (!*busy & !line).named("begin");
            let tick = (*busy & divcnt.is_zero()).named("sample");
            let last = idx.eq(nbits - 1);
            let false_start = tick & idx.is_zero() & line;
            divcnt.when(*busy, *divcnt - 1);
            divcnt.when(tick, *div);
            // The first sample lands in the middle of the start bit.
            divcnt.when(begin, cat(&[lit(0, 1), div.bits(15, 1)]));
            idx.when(tick, *idx + 1);
            idx.when(begin, 0);
            busy.when(begin, 1);
            busy.when(tick & last, 0);
            busy.when(false_start, 0);
            let is_data = idx.geu(1) & idx.leu(8);
            data.when(tick & is_data, cat(&[line, data.bits(7, 1)]));
            par.when(tick & idx.eq(9), line);
            let done = (tick & last & !idx.is_zero()).named("done");
            // 1.5 characters of 11 bits are 16.5 bits; the count starts half a
            // bit early, in the middle of the stop bit, and rounds down.
            let torn = reg("torn", 1, 0);
            let parity_bad = parity_en & (data.parity() ^ *par ^ parity_odd);
            let bad = (!line | parity_bad | *torn).named("bad");
            let push = (done & !full).named("push");
            let pop = (bus.rd(0x00) & !empty).named("pop");
            fifo.write(push, *wp, cat(&[bad, *data]));
            wp.when(push, *wp + 1);
            rp.when(pop, *rp + 1);
            cnt.when(push & !pop, *cnt + 1);
            cnt.when(pop & !push, *cnt - 1);
            overrun.when(done & full, 1);
            overrun.when(bus.wr(0x10) & bus.wdata.bit(4), 0);

            // Frame gap: the line has been idle for `threshold` bit times
            // since the last byte.
            let gap = reg("gap", 1, 0);
            let armed = reg("armed", 1, 0);
            let gap_div = reg("gap_div", 16, 0);
            let gap_cnt = reg("gap_cnt", 8, 0);
            let quiet = !*busy & line;
            let gap_tick = quiet & gap_div.is_zero();
            gap_div.when(quiet, *gap_div - 1);
            gap_div.when(gap_tick | !quiet, *div);
            gap_cnt.when(gap_tick & !gap_cnt.eq(255), *gap_cnt + 1);
            gap_cnt.when(!quiet, 0);
            let reached = (*armed & gap_cnt.eq(ctrl.bits(15, 8))).named("gap_reached");
            torn.when(begin, ctrl.bit(4) & ((*armed & gap_cnt.geu(TORN_BITS)) | *gap));
            armed.when(reached, 0);
            armed.when(done, 1);
            gap.when(bus.wr(0x10) & bus.wdata.bit(5), 0);
            gap.when(reached, 1);
            (fifo.read(*rp), empty, full, *cnt, *overrun, *gap)
        });

        let status = cat(&[
            lit(0, 31 - 16 - aw),
            rx_cnt,
            lit(0, 10),
            gap,
            overrun,
            rx_full,
            rx_empty,
            tx_idle,
            tx_full,
        ]);
        let rx_read = cat(&[rx_empty, lit(0, 22), mux(rx_empty, lit(0, 9), rx_word)]);
        let rdata = bus.mux(&[(0x00, rx_read), (0x04, status), (0x08, *div), (0x0C, *ctrl)]);
        let irq = ((ctrl.bit(2) & !rx_empty) | (ctrl.bit(3) & gap)).named("irq");
        Uart { rdata, tx, de: !tx_idle, irq }
    })
}
