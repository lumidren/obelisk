//! Directed tests of the language and the fast simulator.

use quarry::dsl::*;
use quarry::{mask, Sim};
use std::sync::Arc;

#[test]
fn counter_counts_and_holds() {
    let d = build("counter", || {
        let en = input("en", 1);
        let count = reg("count", 8, 0);
        count.when(en, *count + 1);
        output("count", *count);
    });
    let mut s = Sim::new(Arc::new(d));
    assert_eq!(s.out("count"), 0);
    s.set("en", 1);
    s.run(5);
    assert_eq!(s.out("count"), 5);
    s.set("en", 0);
    s.run(3);
    assert_eq!(s.out("count"), 5);
    s.set("en", 1);
    s.run(251);
    assert_eq!(s.out("count"), 0, "8-bit counter wraps at 256");
    assert_eq!(s.cycle(), 259);
}

#[test]
fn later_when_wins() {
    let d = build("prio", || {
        let a = input("a", 1);
        let b = input("b", 1);
        let r = reg("r", 4, 9);
        r.when(a, 1);
        r.when(b, 2);
        output("r", *r);
    });
    let mut s = Sim::new(Arc::new(d));
    assert_eq!(s.out("r"), 9, "reset value");
    s.set("a", 1);
    s.set("b", 1);
    s.tick();
    assert_eq!(s.out("r"), 2);
    s.set("b", 0);
    s.tick();
    assert_eq!(s.out("r"), 1);
    s.set("a", 0);
    s.tick();
    assert_eq!(s.out("r"), 1, "holds with no condition true");
}

/// Every operator against a Rust model, on corner and random operands.
#[test]
fn operators_match_reference() {
    for w in [1u32, 2, 7, 8, 16, 31, 32, 33, 63, 64] {
        let d = build("ops", || {
            let a = input("a", w);
            let b = input("b", w);
            let sh = input("sh", 7);
            output("not", !a);
            output("and", a & b);
            output("or", a | b);
            output("xor", a ^ b);
            output("add", a + b);
            output("sub", a - b);
            output("eq", a.eq(b));
            output("ne", a.ne(b));
            output("ltu", a.ltu(b));
            output("lts", a.lts(b));
            output("geu", a.geu(b));
            output("ges", a.ges(b));
            output("shl", a.shl(sh));
            output("shr", a.shr(sh));
            output("sra", a.sra(sh));
            output("mux", mux(b.bit(0), a, b));
            output("any", a.any());
            output("all", a.all());
            output("parity", a.parity());
            output("zero", a.is_zero());
            if w <= 32 {
                output("cat", cat(&[a, b]));
                output("zext", a.zext(w + 5));
                output("sext", a.sext(w + 5));
            }
            if w >= 2 {
                output("hi", a.bits(w - 1, w / 2));
                output("lo", a.trunc(w / 2 + 1));
            }
        });
        let mut s = Sim::new(Arc::new(d));
        let mut r = kit::Rng::new(w as u64);
        let m = mask(w);
        for _ in 0..4000 {
            let a = r.corner_bits(w);
            let b = r.corner_bits(w);
            let sh = if r.chance(1, 4) { r.bits(7) } else { r.below(w as u64 + 2) };
            s.set("a", a);
            s.set("b", b);
            s.set("sh", sh);
            let sa = quarry::sext64(a, w);
            let sb = quarry::sext64(b, w);
            assert_eq!(s.out("not"), !a & m);
            assert_eq!(s.out("and"), a & b);
            assert_eq!(s.out("or"), a | b);
            assert_eq!(s.out("xor"), a ^ b);
            assert_eq!(s.out("add"), a.wrapping_add(b) & m);
            assert_eq!(s.out("sub"), a.wrapping_sub(b) & m);
            assert_eq!(s.out("eq"), (a == b) as u64);
            assert_eq!(s.out("ne"), (a != b) as u64);
            assert_eq!(s.out("ltu"), (a < b) as u64);
            assert_eq!(s.out("lts"), (sa < sb) as u64);
            assert_eq!(s.out("geu"), (a >= b) as u64);
            assert_eq!(s.out("ges"), (sa >= sb) as u64);
            let big = sh >= w as u64;
            assert_eq!(s.out("shl"), if big { 0 } else { (a << sh) & m }, "shl w={w} a={a:#x} sh={sh}");
            assert_eq!(s.out("shr"), if big { 0 } else { a >> sh });
            let fill = if sa < 0 { m } else { 0 };
            assert_eq!(s.out("sra"), if big { fill } else { (sa >> sh) as u64 & m }, "sra w={w} a={a:#x} sh={sh}");
            assert_eq!(s.out("mux"), if b & 1 == 1 { a } else { b });
            assert_eq!(s.out("any"), (a != 0) as u64);
            assert_eq!(s.out("all"), (a == m) as u64);
            assert_eq!(s.out("parity"), (a.count_ones() & 1) as u64);
            assert_eq!(s.out("zero"), (a == 0) as u64);
            if w <= 32 {
                assert_eq!(s.out("cat"), (a << w) | b);
                assert_eq!(s.out("zext"), a);
                assert_eq!(s.out("sext"), sa as u64 & mask(w + 5));
            }
            if w >= 2 {
                assert_eq!(s.out("hi"), a >> (w / 2));
                assert_eq!(s.out("lo"), a & mask(w / 2 + 1));
            }
        }
    }
}

#[test]
fn memory_async_and_sync_read() {
    let d = build("mem", || {
        let we = input("we", 1);
        let wa = input("wa", 4);
        let wd = input("wd", 12);
        let ra = input("ra", 4);
        let re = input("re", 1);
        let m = mem("store", 16, 12);
        m.init(&[0x111, 0x222, 0x333]);
        m.write(we, wa, wd);
        output("async", m.read(ra));
        output("sync", m.read_sync(ra, re));
    });
    let mut s = Sim::new(Arc::new(d));
    s.set("ra", 1);
    assert_eq!(s.out("async"), 0x222, "initial contents");
    assert_eq!(s.out("sync"), 0, "synchronous read resets to zero");
    s.set("re", 1);
    s.tick();
    assert_eq!(s.out("sync"), 0x222);

    // Write and read the same address in one cycle: both reads see old data.
    s.set("we", 1);
    s.set("wa", 1);
    s.set("wd", 0xABC);
    assert_eq!(s.out("async"), 0x222);
    s.tick();
    assert_eq!(s.out("sync"), 0x222, "read-first on a same-cycle write");
    assert_eq!(s.out("async"), 0xABC, "write landed at the edge");
    s.set("we", 0);
    s.tick();
    assert_eq!(s.out("sync"), 0xABC);

    // Enable low holds the synchronous output.
    s.set("re", 0);
    s.set("ra", 2);
    s.tick();
    assert_eq!(s.out("sync"), 0xABC);
    assert_eq!(s.out("async"), 0x333);
}

#[test]
fn wires_allow_feedback_through_registers() {
    let d = build("fb", || {
        let stall = wire("stall", 1);
        let c = reg("c", 4, 0);
        c.when(!*stall, *c + 1);
        stall.assign(c.eq(5));
        output("c", *c);
        output("stall", *stall);
    });
    let mut s = Sim::new(Arc::new(d));
    s.run(20);
    assert_eq!(s.out("c"), 5);
    assert_eq!(s.out("stall"), 1);
}

#[test]
fn combinational_loop_is_rejected() {
    let r = try_build("loop", || {
        let a = wire("a", 1);
        let b = wire("b", 1);
        a.assign(!*b);
        b.assign(*a);
    });
    let e = r.unwrap_err();
    assert!(e.contains("combinational loop"), "{e}");
    assert!(e.contains("basics.rs"), "error names the source file: {e}");
}

#[test]
fn unassigned_wire_is_rejected() {
    let r = try_build("open", || {
        let a = wire("floating", 3);
        output("a", *a);
    });
    let e = r.unwrap_err();
    assert!(e.contains("floating") && e.contains("never assigned"), "{e}");
}

#[test]
#[should_panic(expected = "operands are 8 and 4 bits")]
fn width_mismatch_panics_at_build() {
    build("bad", || {
        let a = input("a", 8);
        let b = input("b", 4);
        output("x", a + b);
    });
}

#[test]
fn scopes_names_and_source_locations() {
    let d = build("named", || {
        let a = input("a", 8);
        scope("alu", || {
            let sum = (a + 1).named("sum");
            scope("flags", || {
                output("z", sum.is_zero().named("zero"));
            });
        });
    });
    let sum = d.find("alu.sum").expect("alu.sum exists");
    assert!(d.find("alu.flags.zero").is_some());
    let loc = d.loc_of(sum.id());
    assert!(loc.contains("tests/basics.rs:"), "location is {loc}");
    let line: u32 = loc.split(':').nth(1).unwrap().parse().unwrap();
    assert!(line > 200, "points at the line that built the adder, got {line}");
    // Unnamed nodes still have a location and a generated name.
    let anon = d.nodes.iter().position(|n| n.name.is_none()).unwrap() as u32;
    assert!(d.name_of(anon).starts_with("_n"));
    assert!(d.loc_of(anon).contains("basics.rs"));
}

#[test]
fn snapshot_restores_exact_state() {
    let d = build("snap", || {
        let x = input("x", 8);
        let acc = reg("acc", 16, 1);
        let m = mem("m", 8, 16);
        let ptr = reg("ptr", 3, 0);
        ptr.next(*ptr + 1);
        m.write(lit(1, 1), *ptr, *acc);
        acc.next(*acc + x.zext(16) + m.read_sync(*ptr, lit(1, 1)));
        output("acc", *acc);
    });
    let d = Arc::new(d);
    let mut a = Sim::new(d.clone());
    let mut r = kit::Rng::new(5);
    let mut stim: Vec<u64> = Vec::new();
    for _ in 0..200 {
        stim.push(r.bits(8));
    }
    for &x in &stim[..80] {
        a.set("x", x);
        a.tick();
    }
    let snap = a.snapshot();
    let mut trace_a = Vec::new();
    for &x in &stim[80..] {
        a.set("x", x);
        trace_a.push(a.out("acc"));
        a.tick();
    }
    let mut b = Sim::new(d);
    b.restore(&snap);
    assert_eq!(b.cycle(), 80);
    let mut trace_b = Vec::new();
    for &x in &stim[80..] {
        b.set("x", x);
        trace_b.push(b.out("acc"));
        b.tick();
    }
    assert_eq!(trace_a, trace_b);
    assert_eq!(a.snapshot(), b.snapshot());
}
