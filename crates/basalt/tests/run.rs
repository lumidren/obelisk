//! Compile Basalt programs and run them on the reference model.

use basalt::{compile, Level, Options};
use iss::{Config, Io, Machine};

#[derive(Default)]
struct Console {
    trace: Vec<u32>,
    halted: Option<u32>,
    writes: Vec<(u32, u32)>,
}

impl Io for Console {
    fn mmio_read(&mut self, _addr: u32) -> u32 {
        0
    }
    fn mmio_write(&mut self, addr: u32, data: u32) {
        match addr {
            0x1000_0014 => self.trace.push(data),
            0x1000_0010 => self.halted = Some(data & 0xFFFF),
            _ => self.writes.push((addr, data)),
        }
    }
    fn mcycle(&mut self) -> u64 {
        0
    }
    fn mip(&mut self) -> u32 {
        0
    }
}

/// Compile and run. Returns (traced values, halt code, instructions executed).
fn run_with(src: &str, opt: &Options) -> (Vec<u32>, u32, u64) {
    let c = compile(src, opt).unwrap_or_else(|e| panic!("compile error: {e}\n{src}"));
    let mut m = Machine::new(Config::default());
    m.load_rom(&c.program.words);
    let mut io = Console::default();
    let mut n = 0u64;
    while io.halted.is_none() {
        n += 1;
        assert!(n < 50_000_000, "program did not halt");
        let r = m.step(&mut io);
        assert!(r.trap.is_none(), "unexpected trap {:?} at pc {:#x}\n{}", r.trap, r.pc, c.asm);
    }
    (io.trace, io.halted.unwrap(), n)
}

fn run(src: &str) -> (Vec<u32>, u32) {
    let (t, h, _) = run_with(src, &Options::default());
    (t, h)
}

fn traces(src: &str) -> Vec<u32> {
    run(src).0
}

#[test]
fn arithmetic_wraps_and_types_decide_signedness() {
    let t = traces(
        "
        fn main() -> u32 {
            var a: u32 = 0xFFFFFFFF;
            trace(a + 2);                    // wraps to 1
            var b: u8 = 250;
            b = b + 10;                      // wraps at 8 bits
            trace(b as u32);
            var c: i32 = -7;
            trace((c / 2) as u32);           // -3: rounds toward zero
            trace((c % 2) as u32);           // -1
            trace((c >> 1) as u32);          // arithmetic shift: -4
            var d: u32 = 0x80000000;
            trace(d >> 31);                  // logical shift: 1
            trace(d / 3);                    // unsigned divide
            trace((c < 0) as u32);           // signed compare
            trace((d < 1) as u32);           // unsigned compare
            trace((0 - 1) as u32 * 3);
            var e: u8 = 0x0F;
            trace((~e) as u32);              // complement stays 8 bits
            trace((1 << 35));                // shift amount uses five bits
            trace(7 & 12 | 1 ^ 3);
            return 42;
        }",
    );
    assert_eq!(
        t,
        vec![1, 4, (-3i32) as u32, (-1i32) as u32, (-4i32) as u32, 1, 0x8000_0000 / 3, 1, 0, (-3i32) as u32, 0xF0, 8, (7 & 12) | (1 ^ 3)]
    );
}

#[test]
fn control_flow_and_short_circuit() {
    let (t, h) = run(
        "
        var calls: u32;
        fn touch(v: bool) -> bool { calls = calls + 1; return v; }
        fn main() -> u32 {
            var i: u32 = 0;
            var sum: u32 = 0;
            while true {
                i = i + 1;
                if i == 3 { continue; }
                if i > 6 { break; }
                sum = sum + i;
            }
            trace(sum);                               // 1+2+4+5+6
            if false && touch(true) { trace(111); }
            if true || touch(true) { trace(1); }
            trace(calls);                             // neither right side ran
            if touch(true) && touch(false) { trace(222); } else { trace(2); }
            trace(calls);
            var k: u32 = 10;
            if k < 5 { trace(50); } else if k < 20 { trace(51); } else { trace(52); }
            return sum;
        }",
    );
    assert_eq!(t, vec![18, 1, 0, 2, 2, 51]);
    assert_eq!(h, 18);
}

#[test]
fn functions_recursion_and_nested_calls() {
    let t = traces(
        "
        fn fib(n: u32) -> u32 { if n < 2 { return n; } return fib(n - 1) + fib(n - 2); }
        fn gcd(a: u32, b: u32) -> u32 { while b != 0 { var r: u32 = a % b; a = b; b = r; } return a; }
        fn six(a: u32, b: u32, c: u32, d: u32, e: u32, f: u32) -> u32 { return a - b + c * d - e / f; }
        fn sq(x: i32) -> i32 { return x * x; }
        fn main() {
            trace(fib(15));
            trace(gcd(1071, 462));
            trace(six(100, 1, 2, 3, 40, 5));
            // Calls inside an expression while temporaries are live.
            trace(1 + fib(6) * (2 + gcd(12, 18)) - fib(3));
            trace((sq(-5) + sq(3)) as u32);
        }",
    );
    assert_eq!(t, vec![610, 21, 100 - 1 + 6 - 8, 1 + 8 * 8 - 2, 34]);
}

#[test]
fn arrays_slices_and_globals() {
    let (t, _) = run(
        "
        const N: u32 = 5;
        var squares: [u32; 5];
        var text: [u8; 6] = ['h', 'e', 'l', 'l', 'o', 0];
        var primes: [u32; 4] = [2, 3, 5, 7];
        var total: u32 = 1000;
        var flags: [bool; 3];

        fn sum(a: &[u32]) -> u32 {
            var s: u32 = 0;
            var i: u32 = 0;
            while i < len(a) { s = s + a[i]; i = i + 1; }
            return s;
        }
        fn fill(a: &mut [u32], v: u32) {
            var i: u32 = 0;
            while i < len(a) { a[i] = v + i; i = i + 1; }
        }
        fn upper(s: &mut [u8]) {
            var i: u32 = 0;
            while i < len(s) { if s[i] >= 'a' { s[i] = s[i] - 32; } i = i + 1; }
        }
        fn main() {
            var i: u32 = 0;
            while i < N { squares[i] = i * i; i = i + 1; }
            trace(sum(squares));              // 0+1+4+9+16
            trace(sum(primes));
            trace(sum(primes[1..3]));         // 3 + 5
            trace(sum(primes[2..2]));         // empty
            var local: [u32; 3];
            trace(sum(local));                // starts at zero
            fill(local, 7);
            trace(local[2]);
            fill(squares[3..5], 90);
            trace(squares[4]);
            upper(text[0..5]);
            trace(text[0] as u32);
            trace(text[4] as u32);
            total = total + len(text);
            trace(total);
            flags[1] = true;
            trace(flags[0] as u32 + flags[1] as u32 * 2);
        }",
    );
    assert_eq!(t, vec![30, 17, 8, 0, 0, 9, 91, 'H' as u32, 'O' as u32, 1006, 2]);
}

#[test]
fn out_of_bounds_and_division_by_zero_trap() {
    // The halt code is kind << 12 | source line.
    let (t, h) = run("var a: [u32; 4];\nfn main() {\n  var i: u32 = 4;\n  trace(1);\n  a[i] = 5;\n  trace(2);\n}");
    assert_eq!((t, h), (vec![1], 0x1005), "bounds check on line 5 stops the program before the store");
    let (_, h) = run("var a: [u8; 4];\nfn main() -> u32 {\n  var i: u32 = 0xFFFFFFFF;\n  return a[i] as u32;\n}");
    assert_eq!(h, 0x1004);
    let (_, h) = run("fn main() -> u32 {\n  var z: u32 = 0;\n  return 10 / z;\n}");
    assert_eq!(h, 0x2003);
    let (_, h) = run("fn main() -> u32 {\n  var z: i32 = 0;\n  return (7 % z) as u32;\n}");
    assert_eq!(h, 0x2003);
    // A range that runs past the array, or backwards.
    let src = "var a: [u32; 4];\nfn f(s: &[u32]) -> u32 { return len(s); }\nfn main() -> u32 {\n  var n: u32 = 5;\n  return f(a[1..n]);\n}";
    assert_eq!(run(src).1, 0x1005);
    let src = "var a: [u32; 4];\nfn f(s: &[u32]) -> u32 { return len(s); }\nfn main() -> u32 {\n  var n: u32 = 1;\n  return f(a[2..n]);\n}";
    assert_eq!(run(src).1, 0x1005);
    // Inside a slice the limit is the slice, not the array behind it.
    let src = "var a: [u32; 8];\nfn f(s: &mut [u32]) {\n  s[2] = 1;\n}\nfn main() {\n  f(a[0..2]);\n}";
    assert_eq!(run(src).1, 0x1003);
}

#[test]
fn bounds_checks_can_be_compiled_out_for_the_baseline() {
    // With the checks off the same program writes past the array into its neighbour.
    let src = "var a: [u32; 2];\nvar b: u32 = 7;\nfn main() -> u32 {\n  var i: u32 = 2;\n  a[i] = 99;\n  return b;\n}";
    assert_eq!(run(src).1, 0x1005);
    let (_, h, _) = run_with(src, &Options { bounds_checks: false, ..Options::default() });
    assert_eq!(h, 99, "the neighbour was overwritten");
}

#[test]
fn device_registers_are_declared_not_cast() {
    let c = compile(
        "reg OUT_DATA: u32 @ 0x10000700;\nreg OUT_PINS: u32 @ 0x1000070C;\nfn main() -> u32 {\n  OUT_DATA = 0x5A;\n  return OUT_PINS;\n}",
        &Options::default(),
    )
    .unwrap();
    let mut m = Machine::new(Config::default());
    m.load_rom(&c.program.words);
    let mut io = Console::default();
    while io.halted.is_none() {
        m.step(&mut io);
    }
    assert_eq!(io.writes, vec![(0x1000_0700, 0x5A)]);
}

#[test]
fn every_variable_starts_at_zero_each_time() {
    let t = traces(
        "
        fn f() -> u32 { var x: u32; var a: [u32; 4]; var s: u32 = x + a[3]; x = 77; a[3] = 88; return s; }
        fn main() { trace(f()); trace(f()); var i: u32 = 0; while i < 2 { var y: u32; trace(y); y = 5; i = i + 1; } }",
    );
    assert_eq!(t, vec![0, 0, 0, 0]);
}

#[test]
fn compile_errors_name_the_place() {
    let cases: &[(&str, &str)] = &[
        ("fn main() { var a: u32 = true; }", "expected u32, got bool"),
        ("fn main() { var a: u8 = 300; }", "does not fit in u8"),
        ("fn main() { var a: u32 = 1; var b: i32 = 2; trace(a + b); }", "operands are u32 and i32"),
        ("fn main() { x = 1; }", "unknown name 'x'"),
        ("fn f() -> u32 { } fn main() { }", "does not return on every path"),
        ("fn f() -> u32 { if true { return 1; } } fn main() { }", "does not return on every path"),
        ("const K: u32 = 1; fn main() { K = 2; }", "is a constant"),
        ("fn main() { break; }", "inside a loop"),
        ("fn main() { var a: [u32; 2]; var b: u32 = a; }", "is an array"),
        ("fn f(a: &mut [u32]) { } fn g(a: &[u32]) { f(a); } fn main() { }", "read-only slice"),
        ("fn f(a: &[u32]) { a[0] = 1; } fn main() { }", "read-only slice"),
        ("fn f(a: &[u8]) { } var w: [u32; 2]; fn main() { f(w); }", "expected a slice of u8"),
        ("fn main() { var a: u32 = 1; if a { } }", "condition is bool"),
        ("fn main() { 1 + 2; }", "no effect"),
        ("fn main() { var a: u32 = 1; var a: u32 = 2; }", "already declared"),
        ("fn main() { trace(1, 2); }", "takes one argument"),
        ("fn f(a: u32) { } fn main() { f(); }", "takes 1 argument"),
        ("fn main() { var a: i32 = 1; var b: bool = a as bool; }", "cannot cast"),
        ("fn main() -> u8 { return 1; }", "'main' takes no parameters"),
        ("fn other() { }", "no 'main'"),
        ("fn main() { var a: u32 = 1 < 2 < 3; }", "expected ';'"),
        ("fn main() { var s: &[u32]; }", "only as a parameter"),
        ("fn main() { @ }", "expected an expression"),
    ];
    for (src, want) in cases {
        match compile(src, &Options::default()) {
            Ok(_) => panic!("accepted: {src}"),
            Err(e) => assert!(e.contains(want), "for `{src}` wanted '{want}' in '{e}'"),
        }
    }
    let e = compile("fn main() {\n  var a: u32 = 1;\n  a = true;\n}", &Options::default()).err().unwrap();
    assert!(e.starts_with("3:"), "error carries line and column: {e}");
}

#[test]
fn source_map_points_every_statement_at_its_line() {
    let src = "var g: u32;\nfn main() -> u32 {\n  var a: u32 = 3;\n  g = a * 2;\n  while a > 0 {\n    a = a - 1;\n  }\n  return g;\n}";
    let c = compile(src, &Options::default()).unwrap();
    let mut lines: Vec<u32> = c.map.iter().map(|m| m.line).collect();
    lines.dedup();
    for want in [3, 4, 5, 6, 8] {
        assert!(lines.contains(&want), "no instruction mapped to line {want}: {lines:?}");
    }
    // The instruction that stores to g is on line 4.
    let g = c.global("g").unwrap().addr;
    let mut m = Machine::new(Config::default());
    m.load_rom(&c.program.words);
    let mut io = Console::default();
    let mut store_line = None;
    while io.halted.is_none() {
        let r = m.step(&mut io);
        if let Some((addr, value, _)) = r.ram_write {
            if addr == g && value == 6 {
                store_line = c.line_of(r.pc);
            }
        }
    }
    assert_eq!(store_line, Some(4), "the store of 6 into g comes from line 4");
    assert_eq!(io.halted, Some(6));
    // Map entries are sorted by address and lie inside the image.
    assert!(c.map.windows(2).all(|w| w[0].addr < w[1].addr));
    assert!(c.map.last().unwrap().addr < c.program.end());
}

const SHA256: &str = "
const K: u32 = 0;
var k: [u32; 64] = [
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
  0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
  0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
  0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
  0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
  0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2];
var h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
var block: [u8; 64];
var w: [u32; 64];

fn rotr(x: u32, n: u32) -> u32 { return (x >> n) | (x << (32 - n)); }

fn compress(b: &[u8]) {
    var i: u32 = 0;
    while i < 16 {
        w[i] = (b[4 * i] as u32 << 24) | (b[4 * i + 1] as u32 << 16) | (b[4 * i + 2] as u32 << 8) | b[4 * i + 3] as u32;
        i = i + 1;
    }
    while i < 64 {
        var s0: u32 = rotr(w[i - 15], 7) ^ rotr(w[i - 15], 18) ^ (w[i - 15] >> 3);
        var s1: u32 = rotr(w[i - 2], 17) ^ rotr(w[i - 2], 19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16] + s0 + w[i - 7] + s1;
        i = i + 1;
    }
    var a: u32 = h[0]; var bb: u32 = h[1]; var c: u32 = h[2]; var d: u32 = h[3];
    var e: u32 = h[4]; var f: u32 = h[5]; var g: u32 = h[6]; var hh: u32 = h[7];
    i = 0;
    while i < 64 {
        var big1: u32 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25);
        var ch: u32 = (e & f) ^ (~e & g);
        var t1: u32 = hh + big1 + ch + k[i] + w[i];
        var big0: u32 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22);
        var maj: u32 = (a & bb) ^ (a & c) ^ (bb & c);
        var t2: u32 = big0 + maj;
        hh = g; g = f; f = e; e = d + t1; d = c; c = bb; bb = a; a = t1 + t2;
        i = i + 1;
    }
    h[0] = h[0] + a; h[1] = h[1] + bb; h[2] = h[2] + c; h[3] = h[3] + d;
    h[4] = h[4] + e; h[5] = h[5] + f; h[6] = h[6] + g; h[7] = h[7] + hh;
}

fn main() -> u32 {
    // The one-block message \"abc\", padded.
    block[0] = 'a'; block[1] = 'b'; block[2] = 'c'; block[3] = 0x80;
    block[63] = 24;
    compress(block);
    var i: u32 = 0;
    while i < 8 { trace(h[i]); i = i + 1; }
    return K;
}";

/// SHA-256 of \"abc\" (FIPS 180-4, appendix B.1), computed by compiled Basalt.
#[test]
fn sha256_of_abc() {
    let (t, h, n) = run_with(SHA256, &Options::default());
    assert_eq!(
        t,
        vec![0xba7816bf, 0x8f01cfea, 0x414140de, 0x5dae2223, 0xb00361a3, 0x96177a9c, 0xb410ff61, 0xf20015ad]
    );
    assert_eq!(h, 0);
    println!("one SHA-256 block: {n} instructions");
}

/// The functions that reach the machine: values go where the instruction
/// says, live temporaries survive, and `extern fn` calls assembly.
#[test]
fn machine_level_functions() {
    let opt = Options {
        level: Level::Machine,
        asm: "f_twice:\n    add a0, a0, a0\n    ret\nf_handler:\n    la a0, trap\n    ret\n\
              trap:\n    csrr a3, mepc\n    addi a3, a3, 4\n    csrw mepc, a3\n    add a0, a0, a1\n    add a0, a0, a2\n    add a0, a0, a7\n    mret\n"
            .into(),
        ..Options::default()
    };
    let src = "
const MSCRATCH: u32 = 0x340;
const RAM: u32 = 0x80001000;
var bytes: [u8; 8] = [1, 2, 3, 4];
extern fn twice(x: u32) -> u32;
extern fn handler() -> u32;
fn main() -> u32 {
    csr_write(MSCRATCH, 0x1234);
    trace(1 + csr_read(MSCRATCH));
    store32(RAM, 0xA1B2C3D4);
    store8(RAM + 1, 0x77);
    trace(load32(RAM));
    trace(load8(RAM + 3) + 5 * load8(RAM + 1));
    trace(load32(addr_of(bytes)));
    trace(3 + twice(4 + twice(5)));
    csr_write(0x305, handler());
    trace(1000 * ecall(7, 10, 200, 3000));
    fence_i();
    wfi();
    jump(handler() + 0);
    return 1;
}";
    let c = compile(src, &opt).unwrap();
    let mut m = Machine::new(Config::default());
    m.load_rom(&c.program.words);
    let mut io = Console::default();
    let mut n = 0;
    while m.pc != c.program.addr("trap") || io.trace.len() < 6 {
        n += 1;
        assert!(n < 10_000 && io.halted.is_none());
        m.step(&mut io);
    }
    assert_eq!(io.trace, vec![0x1235, 0xA1B2_77D4, 0xA1 + 5 * 0x77, 0x0403_0201, 31, 3_217_000]);
}

#[test]
fn machine_level_is_refused_below_it() {
    let at = |level, body: &str| compile(body, &Options { level, ..Options::default() }).map(|_| ());
    let body = |s: &str| format!("fn main() {{ {s} }}");
    for s in ["store32(0, 0);", "trace(load8(0));", "csr_write(0x300, 0);", "jump(0);", "wfi();", "fence_i();", "trace(csr_read(0x300));"] {
        assert!(at(Level::Machine, &body(s)).is_ok(), "{s}");
        for level in [Level::Plain, Level::Task] {
            assert!(at(level, &body(s)).unwrap_err().contains("not available at this level"), "{s}");
        }
    }
    assert!(at(Level::Task, &body("trace(ecall(1, 2, 3, 4));")).is_ok());
    assert!(at(Level::Plain, &body("trace(ecall(1, 2, 3, 4));")).unwrap_err().contains("not available"));
    assert!(at(Level::Task, "extern fn f(); fn main() { f(); }").unwrap_err().contains("not available"));
    // The names stay free for ordinary functions where they mean nothing.
    assert!(at(Level::Plain, "fn wfi() { } fn main() { wfi(); }").is_ok());
    assert!(at(Level::Machine, "fn wfi() { } fn main() { wfi(); }").unwrap_err().contains("already defined"));
    assert!(at(Level::Machine, &body("var n: u32 = 1; trace(csr_read(n));")).unwrap_err().contains("not a constant"));
}
