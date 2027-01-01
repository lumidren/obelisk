//! Structured Text programs, compiled and run scan by scan on the reference
//! model. Inputs are written into the process image between scans; outputs
//! are read from the trace the test runtime emits after each scan.

use basalt::{compile_st, Compiled, Options};
use iss::{Config, Io, Machine};

#[derive(Default)]
struct Console {
    trace: Vec<u32>,
    halted: Option<u32>,
}

impl Io for Console {
    fn mmio_read(&mut self, _addr: u32) -> u32 {
        0
    }
    fn mmio_write(&mut self, addr: u32, data: u32) {
        match addr {
            0x1000_0014 => self.trace.push(data),
            0x1000_0010 => self.halted = Some(data & 0xFFFF),
            _ => {}
        }
    }
    fn mcycle(&mut self) -> u64 {
        0
    }
    fn mip(&mut self) -> u32 {
        0
    }
}

struct Plc {
    c: Compiled,
    m: Machine,
    io: Console,
    in_addr: u32,
}

impl Plc {
    fn new(src: &str, dt_ms: u32, scans: u32) -> Plc {
        let c = compile_st(src, dt_ms, scans, &Options::default()).unwrap_or_else(|e| panic!("{e}"));
        let mut m = Machine::new(Config::default());
        m.load_rom(&c.program.words);
        let in_addr = c.global("__in").unwrap().addr;
        // Run the entry stub: it copies the initial values of the globals
        // into RAM, which would otherwise wipe inputs set before the first scan.
        let main = c.program.addr("f_main");
        let mut io = Console::default();
        while m.pc != main {
            m.step(&mut io);
        }
        Plc { c, m, io, in_addr }
    }

    /// Set input word `w` of the process image.
    fn set(&mut self, w: u32, v: u32) {
        self.m.ram[((self.in_addr - 0x8000_0000) / 4 + w) as usize] = v;
    }

    /// Run one scan. Returns the first two output words.
    fn scan(&mut self) -> (u32, u32) {
        let want = self.io.trace.len() + 2;
        let mut n = 0;
        while self.io.trace.len() < want {
            n += 1;
            assert!(n < 5_000_000 && self.io.halted.is_none(), "scan did not finish (halt {:?})", self.io.halted);
            let r = self.m.step(&mut self.io);
            assert!(r.trap.is_none(), "trap {:?}", r.trap);
        }
        (self.io.trace[want - 2], self.io.trace[want - 1])
    }
}

const TANK: &str = "
PROGRAM tank
VAR
    start   AT %IX0.0 : BOOL;
    level   AT %IW1   : INT;      (* millimetres *)
    pump    AT %QX0.0 : BOOL;
    alarm   AT %QX0.1 : BOOL;
    speed   AT %QW1   : INT;
    high    : TON;
    running : BOOL;
END_VAR
    IF start AND level < 800 THEN
        running := TRUE;
    END_IF;
    IF level >= 900 THEN
        running := FALSE;
    END_IF;
    pump := running;
    high(IN := level >= 900, PT := T#30ms);
    alarm := high.Q;
    IF running THEN
        speed := level / 2 + 100;
    ELSE
        speed := 0;
    END_IF;
END_PROGRAM
";

#[test]
fn tank_controller_scan_by_scan() {
    let mut p = Plc::new(TANK, 10, 100);
    // Idle: nothing asked for.
    p.set(1, 500);
    assert_eq!(p.scan(), (0, 0));
    // Start pressed with the level low: the pump runs, speed follows the level.
    p.set(0, 1);
    assert_eq!(p.scan(), (0b01, 350));
    // Start released: it keeps running (it is latched).
    p.set(0, 0);
    p.set(1, 700);
    assert_eq!(p.scan(), (0b01, 450));
    // Level reaches the high mark: the pump stops at once, the alarm waits 30 ms.
    p.set(1, 900);
    assert_eq!(p.scan(), (0b00, 0), "10 ms above the mark");
    assert_eq!(p.scan(), (0b00, 0), "20 ms");
    assert_eq!(p.scan(), (0b10, 0), "30 ms: alarm");
    assert_eq!(p.scan(), (0b10, 0));
    // Level falls back: the alarm clears, the pump stays off until start.
    p.set(1, 850);
    assert_eq!(p.scan(), (0b00, 0));
    // Start while still above 800: refused.
    p.set(0, 1);
    assert_eq!(p.scan(), (0b00, 0));
    p.set(1, 799);
    assert_eq!(p.scan(), (0b01, 499));
}

#[test]
fn edges_counters_and_latches() {
    let src = "
PROGRAM count
VAR
    button AT %IX0.0 : BOOL;
    reset  AT %IX0.1 : BOOL;
    full   AT %QX0.0 : BOOL;
    latch  AT %QX0.1 : BOOL;
    fell   AT %QX0.2 : BOOL;
    n      AT %QW1   : INT;
    edge : R_TRIG;
    drop : F_TRIG;
    c    : CTU;
    keep : SR;
END_VAR
    edge(CLK := button);
    drop(CLK := button);
    c(CU := button, R := reset, PV := 3);
    keep(S1 := edge.Q, R := reset);
    full := c.Q;
    latch := keep.Q1;
    fell := drop.Q;
    n := c.CV;
END_PROGRAM
";
    let mut p = Plc::new(src, 10, 100);
    let mut out = Vec::new();
    for input in [0b00, 0b01, 0b01, 0b00, 0b01, 0b00, 0b01, 0b01, 0b10, 0b00] {
        p.set(0, input);
        out.push(p.scan());
    }
    assert_eq!(
        out,
        vec![
            (0b000, 0), // nothing yet
            (0b010, 1), // first press: counted, latched
            (0b010, 1), // held: not counted again
            (0b110, 1), // released: falling edge seen for one scan
            (0b010, 2),
            (0b110, 2),
            (0b011, 3), // third press: counter reached its preset
            (0b011, 3),
            (0b100, 0), // reset wins; the button fell in the same scan
            (0b000, 0),
        ]
    );
}

#[test]
fn case_for_while_and_fixed_point() {
    let src = "
PROGRAM maths
VAR
    sel  AT %IW1 : INT;
    out0 AT %QW0 : INT;
    out1 AT %QW1 : INT;
    i, total : INT;
    r : REAL := 2.5;
    area : REAL;
END_VAR
    total := 0;
    FOR i := 1 TO 10 DO
        total := total + i;
    END_FOR;
    CASE sel OF
        0:      out0 := total;                   (* 55 *)
        1, 2:   out0 := total * sel;             (* 55, 110 *)
        3..5:   FOR i := 10 TO 2 BY -4 DO total := total - i; END_FOR;
                out0 := total;                   (* 55 - 10 - 6 - 2 *)
        -1:     WHILE total > 7 DO total := total / 2; END_WHILE;
                out0 := total;                   (* 55, 27, 13, 6 *)
    ELSE
        out0 := -1;
    END_CASE;
    (* 2.5 * 2.5 * 3.14159 = 19.6349...; to hundredths, truncated *)
    area := r * r * 3.14159;
    out1 := REAL_TO_INT(area * 100.0) + REAL_TO_INT(INT_TO_REAL(7) / 2.0);
END_PROGRAM
";
    let mut p = Plc::new(src, 10, 100);
    let mut run = |sel: i32| {
        p.set(1, sel as u32);
        p.scan()
    };
    assert_eq!(run(0), (55, 1963 + 3));
    assert_eq!(run(1).0, 55);
    assert_eq!(run(2).0, 110);
    assert_eq!(run(4).0, 37);
    assert_eq!(run(-1).0, 6);
    assert_eq!(run(9).0 as i32, -1);
}

#[test]
fn timers_follow_the_scan_period() {
    let src = "
PROGRAM timers
VAR
    go   AT %IX0.0 : BOOL;
    on   AT %QX0.0 : BOOL;
    off  AT %QX0.1 : BOOL;
    et   AT %QW1   : INT;
    a : TON;
    b : TOF;
END_VAR
    a(IN := go, PT := T#1s);
    b(IN := go, PT := T#500ms);
    on := a.Q;
    off := b.Q;
    et := REAL_TO_INT(INT_TO_REAL(0)) + 0;
    IF a.ET > T#0ms THEN et := 1; END_IF;
END_PROGRAM
";
    // 250 ms per scan.
    let mut p = Plc::new(src, 250, 100);
    p.set(0, 1);
    let on: Vec<u32> = (0..6).map(|_| p.scan().0).collect();
    // TON reaches 1 s on the fourth scan; TOF is on as long as the input is.
    assert_eq!(on, vec![0b10, 0b10, 0b10, 0b11, 0b11, 0b11]);
    p.set(0, 0);
    let off: Vec<u32> = (0..4).map(|_| p.scan().0).collect();
    // TON drops at once; TOF holds for 500 ms: two scans.
    assert_eq!(off, vec![0b10, 0b00, 0b00, 0b00]);
}

#[test]
fn errors_are_reported_in_structured_text_terms() {
    let wrap = |decl: &str, body: &str| format!("PROGRAM p\nVAR\n{decl}\nEND_VAR\n{body}\nEND_PROGRAM\n");
    let cases: &[(&str, &str, &str)] = &[
        ("x : INT;", "x := TRUE;", "expected INT, found BOOL"),
        ("x : INT; r : REAL;", "x := x + r;", "operands are INT and REAL"),
        ("x : INT;", "y := 1;", "unknown name 'y'"),
        ("s AT %IX0.0 : BOOL;", "s := TRUE;", "is an input"),
        ("s AT %IW1 : BOOL;", "", "a bit address holds a BOOL"),
        ("s AT %QX16.0 : BOOL;", "", "outside the process image"),
        ("t : TON;", "t(IN := TRUE, XX := 1);", "TON has no input XX"),
        ("t : TON; b : BOOL;", "b := t.CV;", "TON has no output CV"),
        ("x : INT;", "IF x THEN x := 1; END_IF;", "expected BOOL, found INT"),
        ("x : INT;", "FOR x := 1 TO 5 BY 0 DO x := x; END_FOR;", "non-zero integer constant"),
        ("b : BOOL;", "FOR b := 1 TO 5 DO b := b; END_FOR;", "FOR counter is an INT"),
        ("x : INT; x : INT;", "", "declared twice"),
        ("while : INT;", "", "reserved name"),
        ("x : WORD;", "", "unknown type"),
        ("x : INT;", "x := 1", "expected ';'"),
        ("x : INT;", "IF x = 1 THEN x := 2;", "expected ELSIF"),
        ("t : TIME; x : INT;", "x := t * 2;", "operands are TIME and INT"),
        ("t : TIME;", "t := t * t;", "does not apply to TIME"),
    ];
    for (decl, body, want) in cases {
        match compile_st(&wrap(decl, body), 10, 1, &Options::default()) {
            Ok(_) => panic!("accepted: {decl} / {body}"),
            Err(e) => assert!(e.contains(want), "for `{decl}` / `{body}` wanted '{want}' in '{e}'"),
        }
    }
}

/// The first link of the demo's chain: an output image store is mapped back
/// to the Structured Text line that made it.
#[test]
fn source_map_reaches_structured_text_lines() {
    let mut p = Plc::new(TANK, 10, 3);
    let out_addr = p.c.global("__out").unwrap().addr;
    p.set(0, 1);
    p.set(1, 500);
    let mut stores: Vec<(u32, u32)> = Vec::new(); // (ST line, value written to output word 0)
    while p.io.trace.len() < 2 {
        let r = p.m.step(&mut p.io);
        if let Some((addr, value, _)) = r.ram_write {
            if addr == out_addr {
                stores.push((p.c.line_of(r.pc).expect("an output store has a source line"), value));
            }
        }
    }
    // Line numbers within TANK: `pump := running;` and `alarm := high.Q;`.
    let line_of = |needle: &str| TANK.lines().position(|l| l.contains(needle)).unwrap() as u32 + 1;
    assert_eq!(stores, vec![(line_of("pump := running;"), 1), (line_of("alarm := high.Q;"), 1)]);
    // No instruction is attributed to a line outside the program text.
    let last = TANK.lines().count() as u32;
    assert!(p.c.map.iter().all(|m| m.line >= 1 && m.line <= last));
}

/// Dividing a REAL by zero happens inside a helper function. The halt code
/// still names the line of the control program.
#[test]
fn a_real_division_by_zero_names_its_line() {
    let src = "PROGRAM p
VAR
    a AT %IW1 : REAL;
    b : REAL := 1.5;
END_VAR
    IF b > 9.0 THEN
        b := 0.0;
    ELSIF b / a > 1.0 THEN
        b := 1.0;
    END_IF;
END_PROGRAM
";
    let mut p = Plc::new(src, 10, 5);
    p.set(1, 65536);
    assert_eq!(p.scan(), (0, 0));
    p.set(1, 0);
    while p.io.halted.is_none() {
        p.m.step(&mut p.io);
    }
    assert_eq!(p.io.halted, Some(2 << 12 | 8), "kind 2 (division), line 8");
}
