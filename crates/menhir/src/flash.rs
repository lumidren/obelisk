//! An SPI NOR flash chip, down to what happens when the power fails.
//!
//! Commands: read (03), write enable (06), page program (02), 4 KiB erase
//! (20), read status (05). Source for the numbers: `include/linux/mtd/
//! spi-nor.h`, Linux 6.12. Programming only clears bits, erasing sets a whole
//! sector to FF, and both need a write enable first. The chip that goes on
//! the board, and its datasheet, are chosen in milestone 7.
//!
//! The chip can be used byte by byte ([`Flash::exchange`]) or wire by wire
//! ([`Flash::pins`]).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut {
    /// Power fails before anything changes.
    Before,
    /// Some of it happened: part of the bytes, and random bits in one more.
    During,
    /// It completed, and power fails right after.
    After,
}

#[derive(Clone)]
pub struct Flash {
    pub mem: Vec<u8>,
    /// Status reads that report busy after each write.
    pub busy_reads: u32,
    /// Page programs and erases so far.
    pub writes: u64,
    /// Cut the power at this write (counted from 0).
    pub cut: Option<(u64, Cut)>,
    /// The power is gone. Nothing changes any more.
    pub dead: bool,
    busy: u32,
    enabled: bool,
    received: Vec<u8>,
    out: u8,
    /// Next address a read command delivers.
    read_at: usize,
    seed: u64,
    // Wire level.
    sclk: bool,
    shift_in: u8,
    shift_out: u8,
    bits: u32,
}

impl Flash {
    pub fn new(bytes: usize) -> Flash {
        Flash {
            mem: vec![0xFF; bytes],
            busy_reads: 2,
            writes: 0,
            cut: None,
            dead: false,
            busy: 0,
            enabled: false,
            received: Vec::new(),
            out: 0xFF,
            read_at: 0,
            seed: 0x1234_5678_9ABC_DEF1,
            sclk: false,
            shift_in: 0,
            shift_out: 0xFF,
            bits: 0,
        }
    }

    fn random(&mut self) -> u64 {
        // xorshift64
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.seed
    }

    /// Switch the chip off and on: the contents stay, everything else goes.
    pub fn power_cycle(&mut self) {
        (self.busy, self.enabled, self.dead, self.cut) = (0, false, false, None);
        self.received.clear();
        self.out = 0xFF;
        self.bits = 0;
    }

    /// Make the next partial write a different one.
    pub fn shake(&mut self) {
        self.random();
    }

    fn address(&self) -> usize {
        (self.received[1] as usize) << 16 | (self.received[2] as usize) << 8 | self.received[3] as usize
    }

    /// One byte in each direction while the chip is selected.
    pub fn exchange(&mut self, input: u8) -> u8 {
        let r = self.out;
        self.accept(input);
        r
    }

    /// Take a complete byte and work out what the chip sends during the next.
    fn accept(&mut self, input: u8) {
        self.out = 0xFF;
        let n = self.received.len();
        // A long read needs no record of what was clocked in.
        if n < 4 + 256 {
            self.received.push(input);
        }
        match self.received[0] {
            0x05 => {
                self.out = (self.busy > 0) as u8 | (self.enabled as u8) << 1;
                self.busy = self.busy.saturating_sub(1);
            }
            0x03 if n >= 3 => {
                if n == 3 {
                    self.read_at = self.address();
                }
                let at = self.read_at;
                self.out = self.mem.get(at).copied().unwrap_or(0xFF);
                self.read_at += 1;
            }
            _ => {}
        }
    }

    /// Chip select goes high: a write command takes effect now.
    pub fn deselect(&mut self) {
        let command = std::mem::take(&mut self.received);
        self.out = 0xFF;
        self.bits = 0;
        if self.dead || command.is_empty() {
            return;
        }
        match command[0] {
            0x06 => self.enabled = true,
            0x02 | 0x20 if self.enabled && command.len() >= 4 && self.busy == 0 => {
                self.enabled = false;
                self.received = command;
                let at = self.address();
                let command = std::mem::take(&mut self.received);
                self.write(command[0] == 0x20, at, &command[4..]);
            }
            _ => {}
        }
    }

    fn write(&mut self, erase: bool, at: usize, data: &[u8]) {
        let how = match self.cut {
            Some((n, how)) if n == self.writes => Some(how),
            _ => None,
        };
        self.writes += 1;
        // What the finished write would leave behind.
        let (start, result): (usize, Vec<u8>) = if erase {
            (at & !0xFFF, vec![0xFF; 4096])
        } else {
            // A page program wraps inside its page.
            let page = at & !0xFF;
            let mut r = self.mem[page..page + 256].to_vec();
            for (i, b) in data.iter().enumerate() {
                r[(at + i) & 0xFF] &= b;
            }
            (page, r)
        };
        self.dead = how.is_some();
        let done = match how {
            Some(Cut::Before) => return,
            Some(Cut::During) => self.random() as usize % result.len(),
            _ => result.len(),
        };
        self.mem[start..start + done].copy_from_slice(&result[..done]);
        if done < result.len() {
            let half = self.random() as u8;
            self.mem[start + done] = self.mem[start + done] & half | result[done] & !half;
        }
        self.busy = self.busy_reads;
    }

    /// One clock cycle on the wires, SPI mode 0. Returns the level of MISO.
    pub fn pins(&mut self, sclk: bool, mosi: bool, cs_n: bool) -> bool {
        if cs_n {
            if !self.received.is_empty() {
                self.deselect();
            }
            self.bits = 0;
            self.shift_out = 0xFF;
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
                self.accept(self.shift_in);
                self.shift_out = self.out;
            }
        }
        self.sclk = sclk;
        self.shift_out & 0x80 != 0
    }
}
