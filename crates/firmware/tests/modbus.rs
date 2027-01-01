//! Claim C15, first half: `fw/modbus.bas` builds the frames of the Modbus
//! specifications and accepts nothing but the reply that was asked for.
//!
//! The code runs on the reference model of the processor. What a right reply
//! looks like is worked out here in another way: the one frame that would be
//! right is rebuilt from the request and compared byte for byte.

use basalt::{compile_with, Level, Options};
use cistern::modbus::{crc16, sealed, Station};
use firmware::product::MODBUS_BAS;
use iss::{Config, Io, Machine};
use kit::{Json, Rng};
use std::collections::{HashMap, VecDeque};

/// Values from the two documents, copied by `extract_modbus.py`.
fn spec() -> HashMap<&'static str, Vec<u8>> {
    include_str!("modbus_spec.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| {
            let (k, v) = l.split_once(" = ").unwrap();
            let v = v.split_whitespace().next().unwrap();
            (k, (0..v.len()).step_by(2).map(|i| u8::from_str_radix(&v[i..i + 2], 16).unwrap()).collect())
        })
        .collect()
}

/// Feeds numbers to a program and collects what it traces.
struct Feed {
    give: VecDeque<u32>,
    got: Vec<u32>,
}

impl Io for Feed {
    fn mmio_read(&mut self, _: u32) -> u32 {
        self.give.pop_front().unwrap_or(0)
    }
    fn mmio_write(&mut self, addr: u32, v: u32) {
        assert_eq!(addr, 0x1000_0014, "the program halted with {v:#x}");
        self.got.push(v);
    }
    fn mcycle(&mut self) -> u64 {
        0
    }
    fn mip(&mut self) -> u32 {
        0
    }
}

/// Run `main` over `modbus` with these inputs until it has traced `n` values.
fn run(modbus: &str, main: &str, give: Vec<u32>, n: usize) -> Vec<u32> {
    let src = format!("reg NEXT: u32 @ 0x10000600;\nvar f: [u8; 64];\nvar r: [u8; 256];\n{main}\n{modbus}");
    let c = compile_with(&src, &["const FRAME_CHECKS: bool = true;"], &Options { level: Level::Plain, ..Options::default() }).unwrap_or_else(|e| panic!("{e}"));
    let mut m = Machine::new(Config::default());
    m.load_rom(&c.program.words);
    let mut io = Feed { give: give.into(), got: vec![] };
    while io.got.len() < n {
        assert!(m.step(&mut io).trap.is_none());
    }
    io.got
}

const JUDGE: &str = "
fn main() {
    while true {
        var n: u32 = NEXT;
        var i: u32 = 0;
        while i < n { f[i] = NEXT as u8; i = i + 1; }
        n = NEXT;
        i = 0;
        while i < n { r[i] = NEXT as u8; i = i + 1; }
        trace(judge(f, r, n, NEXT != 0));
    }
}";

/// (request, reply, did the receiver complain) for each exchange; the verdicts.
fn judge(modbus: &str, cases: &[(Vec<u8>, Vec<u8>, bool)]) -> Vec<u32> {
    let mut give = Vec::new();
    for (f, r, bad) in cases {
        for frame in [f, r] {
            give.push(frame.len() as u32);
            give.extend(frame.iter().map(|&b| b as u32));
        }
        give.push(*bad as u32);
    }
    run(modbus, JUDGE, give, cases.len())
}

/// The CRC function printed in the serial line specification, page 42, with
/// its two tables from page 43.
fn printed_crc(v: &HashMap<&str, Vec<u8>>, m: &[u8]) -> u16 {
    let (mut hi, mut lo) = (0xFFu8, 0xFFu8);
    for b in m {
        let i = (lo ^ b) as usize;
        lo = hi ^ v["crc_hi"][i];
        hi = v["crc_lo"][i];
    }
    (hi as u16) << 8 | lo as u16
}

#[test]
fn the_crc_is_the_one_in_the_specification() {
    let v = spec();
    // Frame 02 07, and its CRC in the order of transmission.
    let e = &v["crc_example"];
    assert_eq!(sealed(e[..2].to_vec()), e[..]);
    let mut rng = Rng::new(15);
    let messages: Vec<Vec<u8>> = (0..60).map(|i| (0..1 + i * 4).map(|_| rng.next_u32() as u8).collect()).chain([e[..2].to_vec()]).collect();
    let give = messages.iter().flat_map(|m| std::iter::once(m.len() as u32).chain(m.iter().map(|&b| b as u32))).collect();
    let main = "fn main() { while true { var n: u32 = NEXT; var i: u32 = 0; while i < n { r[i] = NEXT as u8; i = i + 1; } trace(crc16(r, n)); } }";
    let got = run(MODBUS_BAS, main, give, messages.len());
    for (m, got) in messages.iter().zip(got) {
        let want = printed_crc(&v, m);
        assert_eq!((got as u16, crc16(m)), (want, want), "{m:02x?}");
    }
}

/// The examples of sections 6.3, 6.4, 6.12 and 7 in both directions.
#[test]
fn the_examples_in_the_specification() {
    let v = spec();
    let frame = |name: &str| sealed([&[17], &v[name][..]].concat());
    let main = "
var two: [u32; 2] = [0x000A, 0x0102];
fn show(n: u32) { var i: u32 = 0; while i < n { trace(f[i] as u32); i = i + 1; } }
fn main() {
    show(ask_read(f, 17, READ_HOLDING, 107, 3));
    show(ask_read(f, 17, READ_INPUT, 8, 1));
    show(ask_write(f, 17, 1, two));
}";
    let want: Vec<u8> = ["read_holding.request", "read_input.request", "write_several.request"].iter().flat_map(|n| frame(n)).collect();
    let got: Vec<u8> = run(MODBUS_BAS, main, vec![], want.len()).iter().map(|&b| b as u8).collect();
    assert_eq!(got, want, "requests");

    let mut cases: Vec<_> = ["read_holding", "read_input", "write_several"].iter().map(|n| (frame(&format!("{n}.request")), frame(&format!("{n}.reply")), false)).collect();
    // A refusal is recognised as one. The example in section 7 is for
    // function 01; the same exception for function 03 differs in one digit.
    let mut refusal = v["exception.reply"].clone();
    assert_eq!(refusal, [0x81, 0x02]);
    refusal[0] = 0x83;
    cases.push((frame("read_holding.request"), sealed([&[17], &refusal[..]].concat()), false));
    assert_eq!(judge(MODBUS_BAS, &cases), vec![0, 0, 0, 7]);

    // The stations of the plant answer the same requests the same way.
    let mut s = Station::new(17, 9, 110);
    s.input[8] = 10;
    s.holding[107..110].copy_from_slice(&[555, 0, 100]);
    for n in ["read_holding", "read_input", "write_several"] {
        assert_eq!(s.reply(&frame(&format!("{n}.request"))), Some(frame(&format!("{n}.reply"))), "{n}");
    }
    assert_eq!(s.holding[1..3], [0x000A, 0x0102]);
    assert_eq!(s.reply(&sealed([&[17], &v["exception.request"][..]].concat())), Some(sealed(vec![17, 0x81, 1])), "function 01 does not exist here");
}

/// A random request with its one right reply.
fn exchange(r: &mut Rng) -> (Vec<u8>, Vec<u8>) {
    let mut s = Station::new(r.range(1, 247) as u8, 32, 32);
    for v in s.input.iter_mut().chain(&mut s.holding) {
        *v = r.next_u32() as u16;
    }
    let count = r.range(1, 12) as u16;
    let first = r.below(20) as u16;
    let mut f = vec![s.address, *r.pick(&[3, 4, 16])];
    f.extend(first.to_be_bytes());
    f.extend(count.to_be_bytes());
    if f[1] == 16 {
        f.push(2 * count as u8);
        f.extend((0..2 * count).map(|_| r.next_u32() as u8));
    }
    let f = sealed(f);
    let reply = s.reply(&f).unwrap();
    (f, reply)
}

/// Damage a reply. The result may by chance still be right.
fn damaged(r: &mut Rng, f: &[u8], good: &[u8]) -> (Vec<u8>, bool) {
    let mut g = good.to_vec();
    let body = |g: &[u8]| g[..g.len() - 2].to_vec();
    match r.below(12) {
        // Anything after the CRC was made.
        0 => {
            for _ in 0..r.range(1, 8) {
                let at = r.below(g.len() as u64) as usize;
                g[at] ^= 1 << r.below(8);
            }
        }
        1 => g.truncate(r.below(g.len() as u64) as usize),
        2 => g.extend((0..r.range(1, 200)).map(|_| r.next_u32() as u8)),
        3 => return (g, true),
        // One byte changed before the CRC was made.
        4..=6 => {
            g = body(&g);
            let at = r.below(3.min(g.len() as u64)) as usize;
            g[at] = r.next_u32() as u8;
            g = sealed(g);
        }
        // Longer or shorter, with a right CRC.
        7 => {
            g = body(&g);
            g.resize(r.range(1, 250) as usize, r.next_u32() as u8);
            g = sealed(g);
        }
        // An echo of something else.
        8 => {
            g = body(&g);
            let at = r.below(g.len() as u64) as usize;
            if f[1] == 16 {
                g[at] ^= 1 << r.below(8);
            } else {
                g[2] ^= 1 << r.below(8);
            }
            g = sealed(g);
        }
        // The reply to another request.
        9 => g = exchange(r).1,
        10 => g = sealed(vec![f[0], f[1] | 0x80, r.range(1, 11) as u8]),
        _ => g = (0..r.below(256)).map(|_| r.next_u32() as u8).collect(),
    }
    g.truncate(256);
    (g, false)
}

/// The one frame that would be right, given the values it claims to carry.
fn right(f: &[u8], r: &[u8]) -> bool {
    if f[1] == 16 {
        return r == sealed(f[..6].to_vec());
    }
    let bytes = 2 * f[5] as usize;
    r.len() >= 3 + bytes && r == sealed([&[f[0], f[1], bytes as u8], &r[3..3 + bytes]].concat())
}

#[test]
fn only_the_right_reply_is_accepted() {
    let n = kit::sized(40_000, 1_000);
    let parts: Vec<(Vec<(Vec<u8>, Vec<u8>, bool)>, Vec<u32>)> = std::thread::scope(|scope| {
        let lanes: Vec<_> = (0..4)
            .map(|lane| {
                scope.spawn(move || {
                    let mut r = Rng::new(0xC15 + lane);
                    let cases: Vec<_> = (0..n / 4)
                        .map(|i| {
                            let (f, good) = exchange(&mut r);
                            if i % 8 == 0 {
                                return (f, good, false);
                            }
                            let (g, bad) = damaged(&mut r, &f, &good);
                            (f, g, bad)
                        })
                        .collect();
                    let verdicts = judge(MODBUS_BAS, &cases);
                    (cases, verdicts)
                })
            })
            .collect();
        lanes.into_iter().map(|l| l.join().unwrap()).collect()
    });
    let (mut refused, mut accepted) = (0u64, 0u64);
    let mut by_reason = [0u64; 8];
    for (cases, verdicts) in &parts {
        for ((f, g, bad), v) in cases.iter().zip(verdicts) {
            let fine = right(f, g) && !bad;
            assert_eq!(*v == 0, fine, "verdict {v} on {g:02x?}, request {f:02x?}, line bad {bad}");
            by_reason[*v as usize] += 1;
            if fine {
                accepted += 1;
            } else {
                refused += 1;
            }
        }
    }
    println!("{refused} malformed replies refused, {accepted} right ones accepted; by reason {by_reason:?}");
    assert!(by_reason.iter().all(|&c| c > 0), "a reason never came up: {by_reason:?}");

    // Teeth: each check, taken out, lets something through.
    let mut cases = parts.into_iter().next().unwrap().0;
    cases.truncate(kit::sized(6_000, 1_000) as usize);
    for check in [
        "if line_bad { return BAD_LINE; }",
        "if n != want && n != 5 { return BAD_LENGTH; }",
        "if crc16(r, n - 2) != ((r[n - 2] as u32) | ((r[n - 1] as u32) << 8)) { return BAD_CRC; }",
        "if r[0] != f[0] { return BAD_STATION; }",
        "if r[1] != f[1] { return BAD_FUNCTION; }",
        "if get16(r, 2) != get16(f, 2) || get16(r, 4) != get16(f, 4) { return BAD_CONTENT; }",
        "if r[2] as u32 != data { return BAD_CONTENT; }",
    ] {
        assert!(MODBUS_BAS.contains(check), "modbus.bas no longer has: {check}");
        let mut weak = MODBUS_BAS.replace(check, "");
        if check.contains("BAD_LENGTH") {
            // Too short for a CRC at all: keep that much. The second length
            // check covers the same ground, so both go.
            weak = MODBUS_BAS.replace(check, "if n < 5 { return BAD_LENGTH; }").replace("    if n != want { return BAD_LENGTH; }\n", "");
        }
        let through = cases.iter().zip(judge(&weak, &cases)).filter(|((f, g, bad), v)| *v == 0 && !(right(f, g) && !bad)).count();
        println!("without `{}...`: {through} get through", &check[..24]);
        assert!(through > 0, "nothing notices that this check is gone: {check}");
    }
    if !kit::fast_mode() {
        kit::write_results("modbus", &[("replies_refused", Json::from(refused)), ("replies_accepted", Json::from(accepted)), ("wrongly_accepted", Json::from(0u64))]);
    }
}
