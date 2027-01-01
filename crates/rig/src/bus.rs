//! The RS-485 bus and the stations on it, wire by wire.
//!
//! Two wires, one speaker at a time. The bus idles high. A station answers a
//! frame after a silence of 3.5 characters. What a station says can be
//! replaced on the way, which is how the tests make malformed frames.

use cistern::modbus::{sealed, Station};
use menhir::pins::{LineRx, LineTx, Parity};
use std::collections::VecDeque;

/// Clock cycles per bit: 19200 baud at 10 MHz, as the communication task
/// sets it up.
pub const BUS_BIT: u32 = 521;

/// A stretch of what goes over the wire.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Bytes(Vec<u8>),
    /// One character with a wrong parity bit.
    BadParity(u8),
    /// Silence, in bit times.
    Silence(u32),
}

/// What becomes of a reply. The second argument counts replies.
pub type Spoil = fn(&[u8], u64) -> Vec<Piece>;

#[derive(Clone)]
pub struct Bus {
    pub stations: Vec<Station>,
    /// Changes every reply on its way to the controller.
    pub spoil: Option<Spoil>,
    /// The cable is broken: nobody hears anybody.
    pub cut: bool,
    /// Somebody talks without being asked and never stops.
    pub babble: bool,
    /// Good requests heard from the controller, and replies sent.
    pub requests: u64,
    pub replies: u64,
    hears: LineRx,
    says: LineTx,
    frame: Vec<u8>,
    damaged: bool,
    quiet: u64,
    todo: VecDeque<Piece>,
    noise: u32,
}

impl Bus {
    pub fn new(stations: Vec<Station>) -> Bus {
        Bus {
            stations,
            spoil: None,
            cut: false,
            babble: false,
            requests: 0,
            replies: 0,
            hears: LineRx::new(BUS_BIT, Parity::Even),
            says: LineTx::new(BUS_BIT, Parity::Even),
            frame: Vec::new(),
            damaged: false,
            quiet: 0,
            todo: VecDeque::new(),
            noise: 1,
        }
    }

    /// One clock cycle. `tx` and `drive` come from the controller; the result
    /// is the level at its receiver, which is switched off while it sends.
    pub fn step(&mut self, tx: bool, drive: bool) -> bool {
        self.hears.sample(tx || !drive);
        for c in self.hears.chars.drain(..) {
            self.frame.push(c.byte);
            self.damaged |= c.error;
            self.quiet = 0;
        }
        if self.hears.busy() {
            self.quiet = 0;
        } else {
            self.quiet += 1;
        }
        // 3.5 characters of 11 bits.
        if !self.frame.is_empty() && self.quiet >= BUS_BIT as u64 * 77 / 2 {
            self.answer();
        }
        if self.says.idle() {
            self.speak();
        }
        let level = self.says.level();
        self.cut || drive || level
    }

    fn answer(&mut self) {
        let frame = std::mem::take(&mut self.frame);
        if std::mem::take(&mut self.damaged) || self.cut {
            return;
        }
        let Some(reply) = self.stations.iter_mut().find_map(|s| s.reply(&frame)) else { return };
        self.requests += 1;
        self.replies += 1;
        match self.spoil {
            Some(f) => self.todo.extend(f(&reply, self.replies)),
            None => self.todo.push_back(Piece::Bytes(reply)),
        }
    }

    fn speak(&mut self) {
        match self.todo.pop_front() {
            Some(Piece::Bytes(b)) => self.says.send(&b),
            Some(Piece::BadParity(b)) => self.says.send_bad_parity(b),
            Some(Piece::Silence(bits)) => self.says.pause(bits as u64 * BUS_BIT as u64),
            None if self.babble => {
                self.noise = self.noise.wrapping_mul(1_103_515_245).wrapping_add(12345);
                self.says.send(&[(self.noise >> 16) as u8]);
            }
            None => {}
        }
    }
}

/// Replies that a master has to throw away. Each kind carries the values of
/// [`tempting`], and everything about it that the kind does not spoil is
/// right, so exactly one check stands between them and the control program.
pub const MALFORMED: [(&str, Spoil); 16] = [
    ("one bit of the CRC wrong", |r, n| {
        let mut f = sealed(tempting(r));
        let at = f.len() - 1 - (n % 2) as usize;
        f[at] ^= 1 << (n % 8);
        whole(f)
    }),
    ("one bit of the data wrong", |r, n| {
        let mut f = sealed(tempting(r));
        f[3] ^= 1 << (n % 8);
        whole(f)
    }),
    ("CRC bytes swapped", |r, _| {
        let mut f = sealed(tempting(r));
        let n = f.len();
        f.swap(n - 1, n - 2);
        whole(f)
    }),
    ("one character with bad parity", |r, n| {
        let f = sealed(tempting(r));
        let at = n as usize % f.len();
        vec![Piece::Bytes(f[..at].to_vec()), Piece::BadParity(f[at]), Piece::Bytes(f[at + 1..].to_vec())]
    }),
    ("last byte missing", |r, _| {
        let f = sealed(tempting(r));
        whole(f[..f.len() - 1].to_vec())
    }),
    ("a shorter frame with a right CRC", |r, _| whole(sealed(tempting(r)[..3].to_vec()))),
    ("two bytes too many, right CRC", |r, _| whole(sealed([&tempting(r)[..], &[0, 7]].concat()))),
    ("300 bytes, longer than any frame", |r, _| {
        let mut f = tempting(r);
        f.resize(298, 0x55);
        whole(sealed(f))
    }),
    ("another station's reply", |r, _| {
        let mut f = tempting(r);
        f[0] ^= 3;
        whole(sealed(f))
    }),
    ("another function", |r, _| {
        let mut f = tempting(r);
        f[1] ^= 7;
        whole(sealed(f))
    }),
    ("byte count that lies", |r, n| {
        let mut f = tempting(r);
        f[2] = f[2].wrapping_add(1 + (n % 250) as u8);
        whole(sealed(f))
    }),
    ("exception reply", |r, n| whole(sealed(vec![r[0], r[1] | 0x80, 1 + (n % 4) as u8]))),
    ("a silence of 2.3 characters inside", |r, n| torn(r, n, 25)),
    ("a silence of 5 characters inside", |r, n| torn(r, n, 55)),
    ("the same frame twice without a silence", |r, _| {
        let f = sealed(tempting(r));
        whole([&f[..], &f].concat())
    }),
    ("noise", |r, n| {
        let mut x = (n as u32).wrapping_mul(2_654_435_761) + 1;
        whole((0..r.len() + n as usize % 40).map(|_| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (x >> 16) as u8
        }).collect())
    }),
];

/// What the spoiled replies try to get through: 0.77 mg/l of chlorine, which
/// the control program would accept, and a valve that stands at 33.3 %.
pub const TEMPTING: [u16; 2] = [77, 333];

/// A reply with those values in it, without its CRC.
fn tempting(reply: &[u8]) -> Vec<u8> {
    let mut f = reply[..reply.len() - 2].to_vec();
    match f[1] {
        3 => f[3..5].copy_from_slice(&TEMPTING[0].to_be_bytes()),
        4 => f[3..5].copy_from_slice(&TEMPTING[1].to_be_bytes()),
        _ => {}
    }
    f
}

fn whole(frame: Vec<u8>) -> Vec<Piece> {
    vec![Piece::Bytes(frame)]
}

fn torn(reply: &[u8], n: u64, bits: u32) -> Vec<Piece> {
    let f = sealed(tempting(reply));
    let at = 1 + n as usize % (f.len() - 1);
    vec![Piece::Bytes(f[..at].to_vec()), Piece::Silence(bits), Piece::Bytes(f[at..].to_vec())]
}
