//! The devices, driven by real programs on the simulated SoC and observed
//! at the pins.

use menhir::pins::{LineRx, LineTx, Parity, SpiSlave};
use menhir::tb::Soc;
use menhir::Cfg;

const HALT: &str = "
halt:
    li   t0, 0x10000010
    sw   a0, 0(t0)
hang:
    j    hang
";

fn soc(cfg: &Cfg, body: &str) -> Soc {
    let src = format!("{body}\n{HALT}");
    let p = rvasm::assemble(&src, 0).unwrap_or_else(|e| panic!("{e}"));
    Soc::new(cfg, &p.words)
}

const WDT_PROGRAM: &str = "
    li   s0, 0x10000700     # OUT
    li   t0, 0x00F0
    sw   t0, 4(s0)          # safe word
    li   t0, 1
    sw   t0, 8(s0)          # lock it
    li   t0, 0x0F0F
    sw   t0, 0(s0)          # output word
    li   t0, 0xFFFF
    sw   t0, 4(s0)          # locked: ignored
    li   s1, 0x10000300     # WDT
    li   t0, 400
    sw   t0, 4(s1)          # period
    li   t0, 3
    sw   t0, 8(s1)          # enable and lock
    sw   zero, 8(s1)        # try to switch it off: ignored
    li   t0, -1
    sw   t0, 4(s1)          # try to stretch the period: ignored
    li   s2, 0x5AFEC0DE
    li   s3, 3              # three kicks
kick:
    sw   s2, 0(s1)
    li   t1, 60
delay:
    addi t1, t1, -1
    bnez t1, delay
    addi s3, s3, -1
    bnez s3, kick
    li   t0, 0x1234
    sw   t0, 0(s1)          # wrong key: not a kick
wait:                       # stop kicking and wait for the timeout
    lw   t2, 12(s1)
    andi t2, t2, 1
    beqz t2, wait
    sw   s2, 0(s1)          # a kick after the timeout changes nothing
    li   t0, 0xFFFF
    sw   t0, 0(s0)          # nor does new output data
    lw   s4, 12(s0)         # the pins as software sees them
    lw   s5, 0(s0)          # the output word itself did change
    li   a0, 1
";

/// Claims C4 and C5, as observed in simulation (they are proven in milestone 3).
#[test]
fn watchdog_timeout_forces_the_safe_state() {
    let mut s = soc(&Cfg::default(), WDT_PROGRAM);
    let mut last_kick = 0;
    let mut kicks = 0;
    let mut expired_at = None;
    let mut heartbeat_edges = 0;
    let mut last_hb = 0;
    for _ in 0..20_000 {
        if s.halted().is_some() {
            break;
        }
        let cycle = s.sim.cycle();
        if s.sim.peek_name("wdt.kick") == 1 {
            last_kick = cycle;
            kicks += 1;
        }
        let expired = s.sim.peek_name("wdt.expired") == 1;
        let pins = s.pin("out_pins");
        let healthy = s.pin("healthy");
        let hb = s.pin("wdt_heartbeat");
        heartbeat_edges += (hb != last_hb) as u32;
        last_hb = hb;
        if expired {
            expired_at.get_or_insert(cycle);
            assert_eq!(pins, 0x00F0, "cycle {cycle}: outputs must show the safe word once expired");
            assert_eq!(healthy, 0);
        } else {
            assert!(pins == 0 || pins == 0x0F0F, "cycle {cycle}: pins {pins:#x} before the timeout");
            assert_eq!(healthy, 1);
        }
        s.sim.tick();
    }
    assert_eq!(s.halted(), Some(1));
    assert_eq!(kicks, 3, "the wrong key and the late kick are not kicks");
    assert_eq!(heartbeat_edges, 3, "the heartbeat pin toggles once per accepted kick");
    // The kick loads the period at the next edge; it then counts 400, 399 ... 0
    // and the timeout registers one edge after zero.
    let expired_at = expired_at.expect("the watchdog expired");
    assert_eq!(expired_at - last_kick, 402, "locked period of 400 cycles was honoured exactly");
    assert_eq!(s.x(20), 0x00F0, "s4: software reads the safe word on the pins");
    assert_eq!(s.x(21), 0xFFFF, "s5: the output register still accepts writes");
    assert_eq!(s.pin("out_pins"), 0x00F0);
    assert_eq!(s.sim.peek_name("wdt.period"), 400, "the locked period was not stretched");
}

#[test]
fn halt_forces_the_safe_state() {
    let mut s = soc(
        &Cfg::default(),
        "
    li   s0, 0x10000700
    li   t0, 0xAAAA
    sw   t0, 4(s0)
    li   t0, 0x5555
    sw   t0, 0(s0)
    nop
    nop
    li   a0, 0x77
",
    );
    let mut seen_data = false;
    for _ in 0..200 {
        let halted = s.halted().is_some();
        let pins = s.pin("out_pins");
        if halted {
            assert_eq!(pins, 0xAAAA);
            assert_eq!(s.pin("healthy"), 0);
        } else {
            seen_data |= pins == 0x5555;
        }
        s.sim.tick();
    }
    assert!(seen_data);
    assert_eq!(s.halted(), Some(0x77));
}

/// The baseline build has no safe state: the same program leaves the
/// outputs wherever software put them.
#[test]
fn baseline_build_has_no_safe_state() {
    let mut s = soc(&Cfg::default().baseline(), WDT_PROGRAM);
    assert_eq!(s.run(20_000), Some(1));
    assert_eq!(s.sim.peek_name("wdt.expired"), 1, "the watchdog still expires");
    assert_eq!(s.pin("out_pins"), 0xFFFF, "but nothing forces the pins");
    assert_eq!(s.pin("healthy"), 1);
}

#[test]
fn uart_loopback_and_wire_format() {
    let mut s = soc(
        &Cfg::default(),
        "
    li   s0, 0x10000100
    li   t0, 7
    sw   t0, 8(s0)          # eight cycles per bit
    la   s1, text
    li   s2, 7
send:
    lbu  t0, 0(s1)
    sw   t0, 0(s0)
    addi s1, s1, 1
    addi s2, s2, -1
    bnez s2, send
wait:                       # until seven characters came back
    lw   t0, 4(s0)
    srli t0, t0, 16
    andi t0, t0, 0x1FF
    li   t1, 7
    bne  t0, t1, wait
    li   s3, 0x80000000
    li   s2, 7
recv:
    lw   t0, 0(s0)
    sb   t0, 0(s3)
    addi s3, s3, 1
    addi s2, s2, -1
    bnez s2, recv
    lw   s4, 0(s0)          # empty now
    lw   s5, 4(s0)
    li   a0, 2
    j    halt
text:
    .string \"OBELISK\"
",
    );
    let mut watcher = LineRx::new(8, Parity::None);
    for _ in 0..40_000 {
        if s.halted().is_some() {
            break;
        }
        let tx = s.pin("uart0_tx");
        watcher.sample(tx == 1);
        s.sim.set("uart0_rx", tx); // loop the line back
        s.sim.tick();
    }
    assert_eq!(s.halted(), Some(2));
    assert_eq!(watcher.bytes(), b"OBELISK", "an independent receiver decodes the wire");
    assert!(watcher.chars.iter().all(|c| !c.error));
    let got: Vec<u8> = (0..7).map(|i| (s.ram_word(0x8000_0000 + (i & !3)) >> (8 * (i & 3))) as u8).collect();
    assert_eq!(got, b"OBELISK", "the UART received its own transmission");
    assert_eq!(s.x(20) >> 31, 1, "s4: reading an empty FIFO sets bit 31");
    assert_eq!(s.x(21) & 0x3F, 0b000110, "s5: transmitter idle, receiver empty, no overrun");
}

#[test]
fn rs485_frames_parity_gap_and_driver_enable() {
    let mut s = soc(
        &Cfg::default(),
        "
    li   s0, 0x10000600
    li   t0, 7
    sw   t0, 8(s0)          # eight cycles per bit
    li   t0, 0x1401
    sw   t0, 12(s0)         # even parity, frame gap after 20 bit times
wait:
    lw   t0, 4(s0)
    andi t0, t0, 0x20
    beqz t0, wait           # a whole frame has arrived
    lw   s1, 4(s0)
    li   s3, 0x80000000
    li   s2, 5
recv:
    lw   t0, 0(s0)
    sh   t0, 0(s3)
    addi s3, s3, 2
    addi s2, s2, -1
    bnez s2, recv
    li   t0, 0x20
    sw   t0, 16(s0)         # clear the gap flag
    lw   s4, 4(s0)
    li   t0, 0x11
    sw   t0, 0(s0)
    li   t0, 0x22
    sw   t0, 0(s0)
    li   t0, 0x33
    sw   t0, 0(s0)
txwait:
    lw   t0, 4(s0)
    andi t0, t0, 2
    beqz t0, txwait
    li   a0, 3
",
    );
    let mut remote_tx = LineTx::new(8, Parity::Even);
    remote_tx.pause(300);
    remote_tx.send(&[0x01, 0x03, 0x00]);
    remote_tx.send_bad_parity(0x6B);
    remote_tx.send(&[0xFF]);
    let mut remote_rx = LineRx::new(8, Parity::Even);
    let mut de_cycles = 0u64;
    let mut de_spans = 0;
    let mut last_de = 0;
    for _ in 0..60_000 {
        if s.halted().is_some() {
            break;
        }
        let level = remote_tx.level();
        s.sim.set("rs485_rx", level as u64);
        let tx = s.pin("rs485_tx");
        let de = s.pin("rs485_de");
        remote_rx.sample(tx == 1);
        if de == 0 {
            assert_eq!(tx, 1, "the line idles high when the driver is off");
        }
        de_cycles += de;
        de_spans += (de == 1 && last_de == 0) as u32;
        last_de = de;
        s.sim.tick();
    }
    assert_eq!(s.halted(), Some(3));
    let got: Vec<u32> = (0..5).map(|i| (s.ram_word(0x8000_0000 + (2 * i & !3)) >> (16 * (i & 1))) & 0xFFFF).collect();
    assert_eq!(got, vec![0x001, 0x003, 0x000, 0x16B, 0x0FF], "bit 8 marks the character with bad parity");
    assert_eq!((s.x(9) >> 16) & 0x1FF, 5, "s1: five characters waiting when the gap was seen");
    assert_eq!(s.x(9) & 0x20, 0x20);
    assert_eq!(s.x(20) & 0x20, 0, "s4: the gap flag clears");
    assert_eq!(remote_rx.bytes(), vec![0x11, 0x22, 0x33], "the reply decodes with even parity");
    assert!(remote_rx.chars.iter().all(|c| !c.error));
    assert_eq!(de_spans, 1, "driver enable is one unbroken span per frame");
    // Three characters of eleven bits at eight cycles each, plus the cycle
    // between the push and the first start bit.
    assert!((264..=268).contains(&de_cycles), "driver enabled for {de_cycles} cycles");
}

/// CTRL bit 4: a silence inside a frame marks the character behind it.
#[test]
fn rs485_marks_torn_frames() {
    // (silence in bit times before the third character, is it marked?)
    let cases = [(0, false), (10, false), (16, false), (18, true), (30, true), (38, true), (45, true)];
    for ((bits, marked), on) in cases.into_iter().flat_map(|c| [(c, true), (c, false)]) {
        let mut s = soc(
            &Cfg::default(),
            &format!(
                "
    li   s0, 0x10000600
    li   t0, 7
    sw   t0, 8(s0)
    li   t0, {}
    sw   t0, 12(s0)
    li   t1, 2000
delay:
    addi t1, t1, -1
    bnez t1, delay
    lw   a0, 0(s0)
    lw   a1, 0(s0)
    lw   a2, 0(s0)
    lw   a3, 0(s0)
    li   s3, 0x80000000
    sw   a0, 0(s3)
    sw   a1, 4(s3)
    sw   a2, 8(s3)
    sw   a3, 12(s3)
    li   a0, 3
",
                0x2701 | (on as u32) << 4
            ),
        );
        let mut tx = LineTx::new(8, Parity::Even);
        for (silence, text) in [(50, [0x11, 0x22]), (bits, [0x33, 0x44])] {
            tx.pause(8 * silence);
            tx.send(&text);
            while !tx.idle() {
                let level = tx.level();
                s.sim.set("rs485_rx", level as u64);
                s.sim.tick();
            }
        }
        s.sim.set("rs485_rx", 1);
        s.run(20_000);
        assert_eq!(s.halted(), Some(3));
        let got: Vec<u32> = (0..4).map(|i| s.ram_word(0x8000_0000 + 4 * i) & 0x1FF).collect();
        assert_eq!(got, vec![0x11, 0x22, 0x33 | ((marked && on) as u32) << 8, got[3]], "{bits} bits of silence, marking {on}");
        assert_eq!(got[3] & 0xFF, 0x44);
    }
}

#[test]
fn spi_transfers_bytes_both_ways() {
    let mut s = soc(
        &Cfg::default(),
        "
    li   s0, 0x10000500
    li   t0, 1
    sw   t0, 8(s0)          # two cycles per half clock
    sw   t0, 12(s0)         # select device 0
    li   s3, 0x80000000
    la   s1, bytes
    li   s2, 4
xfer:
    lbu  t0, 0(s1)
    sw   t0, 0(s0)
busy:
    lw   t1, 4(s0)
    bnez t1, busy
    lw   t0, 0(s0)
    sb   t0, 0(s3)
    addi s1, s1, 1
    addi s3, s3, 1
    addi s2, s2, -1
    bnez s2, xfer
    sw   zero, 12(s0)       # deselect
    li   a0, 4
    j    halt
bytes:
    .byte 0x9F, 0x00, 0xA5, 0x3C
",
    );
    let mut flash = SpiSlave::new(0x5A, |b| !b);
    let mut clocks = 0;
    let mut last = 0;
    let mut selected_seen = false;
    for _ in 0..20_000 {
        if s.halted().is_some() {
            break;
        }
        let sclk = s.pin("spi_sclk");
        let mosi = s.pin("spi_mosi");
        let cs_n = s.pin("spi_cs_n");
        selected_seen |= cs_n == 0b10;
        clocks += (sclk == 1 && last == 0) as u32;
        last = sclk;
        let miso = flash.step(sclk == 1, mosi == 1, cs_n & 1 == 1);
        s.sim.set("spi_miso", miso as u64);
        s.sim.tick();
    }
    assert_eq!(s.halted(), Some(4));
    assert!(selected_seen);
    assert_eq!(s.pin("spi_cs_n"), 0b11, "both devices deselected at the end");
    assert_eq!(clocks, 32, "eight clock pulses per byte");
    assert_eq!(flash.received, vec![0x9F, 0x00, 0xA5, 0x3C]);
    assert_eq!(s.ram_word(0x8000_0000), u32::from_le_bytes([0x5A, 0x60, 0xFF, 0x5A]), "first byte, then each reply is the inverse of the byte before");
}

#[test]
fn gpio_inputs_are_synchronised_and_leds_follow_software() {
    let mut s = soc(
        &Cfg::default(),
        "
    li   s0, 0x10000400
loop:
    lw   t0, 0(s0)
    sw   t0, 4(s0)          # LEDs show the low eight inputs
    li   t1, 0xA5C3
    bne  t0, t1, loop
    li   a0, 5
",
    );
    s.sim.run(50);
    assert_eq!(s.pin("leds"), 0);
    s.sim.set("gpio_in", 0x1234);
    s.sim.run(60);
    assert_eq!(s.pin("leds"), 0x34);
    s.sim.set("gpio_in", 0xA5C3);
    assert_eq!(s.run(200), Some(5));
    assert_eq!(s.pin("leds"), 0xC3);
    // The key switch reaches SYSCTL status bit 1.
    assert_eq!(s.sim.peek_name("key_sync"), 0);
    s.sim.set("key", 1);
    s.sim.run(3);
    assert_eq!(s.sim.peek_name("key_sync"), 1);
}
