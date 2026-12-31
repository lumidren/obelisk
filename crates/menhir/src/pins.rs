//! Pin-level models of what is wired to the SoC: a serial receiver and
//! transmitter, and an SPI slave. They see and drive single wires, one clock
//! cycle at a time, and know nothing about the inside of the design. The
//! device tests use them, and so does the plant simulation.

use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parity {
    None,
    Even,
    Odd,
}

/// One received character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RxChar {
    pub byte: u8,
    /// Framing or parity error.
    pub error: bool,
    /// Cycle count (calls to `sample`) at which the stop bit was sampled.
    pub at: u64,
}

/// Watches a serial line and decodes characters from it.
#[derive(Clone, Debug)]
pub struct LineRx {
    bit_cycles: u32,
    parity: Parity,
    busy: bool,
    count: u32,
    bit: u32,
    shift: u16,
    now: u64,
    pub chars: Vec<RxChar>,
}

impl LineRx {
    pub fn new(bit_cycles: u32, parity: Parity) -> LineRx {
        LineRx { bit_cycles, parity, busy: false, count: 0, bit: 0, shift: 0, now: 0, chars: Vec::new() }
    }

    fn frame_bits(&self) -> u32 {
        if self.parity == Parity::None {
            10
        } else {
            11
        }
    }

    /// Feed the line level of one clock cycle.
    pub fn sample(&mut self, level: bool) {
        self.now += 1;
        if !self.busy {
            if !level {
                self.busy = true;
                self.count = self.bit_cycles / 2;
                self.bit = 0;
                self.shift = 0;
            }
            return;
        }
        if self.count > 0 {
            self.count -= 1;
            return;
        }
        self.count = self.bit_cycles - 1;
        if self.bit == 0 && level {
            self.busy = false; // a glitch, not a start bit
            return;
        }
        self.shift |= (level as u16) << self.bit;
        self.bit += 1;
        if self.bit == self.frame_bits() {
            self.busy = false;
            let byte = (self.shift >> 1) as u8;
            let stop = self.shift >> (self.frame_bits() - 1) & 1 == 1;
            let parity_ok = match self.parity {
                Parity::None => true,
                p => {
                    let ones = byte.count_ones() + (self.shift >> 9 & 1) as u32;
                    (ones % 2 == 0) == (p == Parity::Even)
                }
            };
            self.chars.push(RxChar { byte, error: !stop || !parity_ok, at: self.now });
        }
    }

    pub fn bytes(&self) -> Vec<u8> {
        self.chars.iter().map(|c| c.byte).collect()
    }

    /// True while a character is being received.
    pub fn busy(&self) -> bool {
        self.busy
    }
}

/// Drives a serial line with queued characters.
#[derive(Clone, Debug)]
pub struct LineTx {
    bit_cycles: u32,
    parity: Parity,
    /// (byte, send a wrong parity bit)
    queue: VecDeque<(u8, bool)>,
    frame: u16,
    bits_left: u32,
    count: u32,
    /// Idle cycles to insert before the next character.
    pause: u64,
}

impl LineTx {
    pub fn new(bit_cycles: u32, parity: Parity) -> LineTx {
        LineTx { bit_cycles, parity, queue: VecDeque::new(), frame: 0, bits_left: 0, count: 0, pause: 0 }
    }

    pub fn send(&mut self, bytes: &[u8]) {
        self.queue.extend(bytes.iter().map(|&b| (b, false)));
    }

    /// Queue one character with a deliberately wrong parity bit.
    pub fn send_bad_parity(&mut self, byte: u8) {
        self.queue.push_back((byte, true));
    }

    /// Keep the line idle for `cycles` before the next character.
    pub fn pause(&mut self, cycles: u64) {
        self.pause += cycles;
    }

    pub fn idle(&self) -> bool {
        self.bits_left == 0 && self.queue.is_empty()
    }

    /// The line level for the next clock cycle.
    pub fn level(&mut self) -> bool {
        if self.bits_left == 0 {
            if self.pause > 0 {
                self.pause -= 1;
                return true;
            }
            let Some((byte, bad)) = self.queue.pop_front() else { return true };
            let mut frame = (byte as u16) << 1; // start bit is 0
            let mut n = 9;
            if self.parity != Parity::None {
                let even = byte.count_ones() % 2 == 1;
                let bit = (even == (self.parity == Parity::Even)) ^ bad;
                frame |= (bit as u16) << n;
                n += 1;
            }
            frame |= 1 << n; // stop bit
            self.frame = frame;
            self.bits_left = n + 1;
            self.count = self.bit_cycles;
        }
        let level = self.frame & 1 == 1;
        self.count -= 1;
        if self.count == 0 {
            self.frame >>= 1;
            self.bits_left -= 1;
            self.count = self.bit_cycles;
        }
        level
    }
}

/// An SPI slave, mode 0, most significant bit first. `respond` is called
/// with each received byte and returns the byte to send during the next one.
pub struct SpiSlave {
    last_sclk: bool,
    selected: bool,
    shift_in: u8,
    shift_out: u8,
    nbits: u32,
    pub received: Vec<u8>,
    respond: Box<dyn FnMut(u8) -> u8>,
    first: u8,
}

impl SpiSlave {
    /// `first` is what the slave sends during the first byte after being selected.
    pub fn new(first: u8, respond: impl FnMut(u8) -> u8 + 'static) -> SpiSlave {
        SpiSlave {
            last_sclk: false,
            selected: false,
            shift_in: 0,
            shift_out: first,
            nbits: 0,
            received: Vec::new(),
            respond: Box::new(respond),
            first,
        }
    }

    /// One clock cycle. Returns the level the slave puts on MISO.
    pub fn step(&mut self, sclk: bool, mosi: bool, cs_n: bool) -> bool {
        if cs_n {
            self.selected = false;
            self.last_sclk = sclk;
            return true; // released; the pull-up wins
        }
        if !self.selected {
            self.selected = true;
            self.nbits = 0;
            self.shift_out = self.first;
        }
        if sclk && !self.last_sclk {
            self.shift_in = self.shift_in << 1 | mosi as u8;
            self.nbits += 1;
        } else if !sclk && self.last_sclk {
            self.shift_out <<= 1;
            if self.nbits == 8 {
                self.nbits = 0;
                self.received.push(self.shift_in);
                self.shift_out = (self.respond)(self.shift_in);
            }
        }
        self.last_sclk = sclk;
        self.shift_out & 0x80 != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transmitter_and_receiver_agree() {
        for parity in [Parity::None, Parity::Even, Parity::Odd] {
            for bit_cycles in [4u32, 7, 16, 87] {
                let mut tx = LineTx::new(bit_cycles, parity);
                let mut rx = LineRx::new(bit_cycles, parity);
                let msg: Vec<u8> = (0..=255u8).step_by(17).chain([0x00, 0xFF, 0x55, 0xAA]).collect();
                tx.send(&msg);
                for _ in 0..(msg.len() as u32 + 2) * 12 * bit_cycles {
                    let level = tx.level();
                    rx.sample(level);
                }
                assert_eq!(rx.bytes(), msg, "{parity:?} at {bit_cycles} cycles per bit");
                assert!(rx.chars.iter().all(|c| !c.error));
            }
        }
    }

    #[test]
    fn wrong_parity_is_flagged() {
        let mut tx = LineTx::new(8, Parity::Even);
        let mut rx = LineRx::new(8, Parity::Even);
        tx.send(&[0x12]);
        tx.send_bad_parity(0x34);
        tx.send(&[0x56]);
        for _ in 0..600 {
            let level = tx.level();
            rx.sample(level);
        }
        let errors: Vec<bool> = rx.chars.iter().map(|c| c.error).collect();
        assert_eq!(rx.bytes(), vec![0x12, 0x34, 0x56]);
        assert_eq!(errors, vec![false, true, false]);
    }
}
