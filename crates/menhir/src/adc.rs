//! An eight-channel, 12-bit analog converter on SPI: the MCP3208.
//!
//! One conversion is three bytes. The first asks (`0x60 | channel << 2`,
//! single-ended), the next two carry the value, left aligned. Source:
//! `drivers/iio/adc/mcp320x.c`, Linux 6.12. The datasheet itself is checked
//! when the board is designed.

/// Loop current at full scale: the 3.000 V reference of the board across its
/// 137 ohm resistors. `fw/control.bas` counts with the same number.
pub const FULL_SCALE_UA: i64 = 21_898;

#[derive(Clone, Debug, Default)]
pub struct Adc {
    /// The value of each channel, 0 to 4095.
    pub value: [u16; 8],
    received: usize,
    answer: u16,
    sclk: bool,
    shift_in: u8,
    shift_out: u8,
    bits: u32,
}

impl Adc {
    /// Put a loop current, in microamperes, on a channel.
    pub fn set_microamps(&mut self, channel: usize, ua: i32) {
        self.value[channel] = (ua as i64 * 4096 / FULL_SCALE_UA).clamp(0, 4095) as u16;
    }

    /// One clock cycle on the wires, SPI mode 0. Returns the level of MISO.
    pub fn pins(&mut self, sclk: bool, mosi: bool, cs_n: bool) -> bool {
        if cs_n {
            (self.received, self.bits, self.shift_out) = (0, 0, 0xFF);
            self.sclk = sclk;
            return true;
        }
        if sclk && !self.sclk {
            self.shift_in = self.shift_in << 1 | mosi as u8;
            self.bits += 1;
        } else if !sclk && self.sclk {
            self.shift_out <<= 1;
            if self.bits == 8 {
                self.bits = 0;
                self.shift_out = match self.received {
                    0 if self.shift_in & 0xE3 == 0x60 => {
                        self.answer = self.value[(self.shift_in >> 2) as usize & 7];
                        (self.answer >> 4) as u8
                    }
                    0 => {
                        self.answer = 0;
                        0
                    }
                    1 => (self.answer << 4) as u8,
                    _ => 0,
                };
                self.received += 1;
            }
        }
        self.sclk = sclk;
        self.shift_out & 0x80 != 0
    }
}
