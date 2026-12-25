//! Model checking on small designs where the right answer is known.

use plumb::mc::{Problem, Verdict};
use plumb::unroll::{MemAbs, Unroll};
use plumb::Checked;
use quarry::dsl::*;
use quarry::{examples, Netlist};

fn le_const(u: &mut Unroll, bits: &[plumb::Lit], limit: u64) -> plumb::Lit {
    // value <= limit, as a disjunction over the allowed values (small widths only).
    let mut ok = u.f();
    for v in 0..=limit {
        let e = u.eq_const(bits, v);
        ok = u.or(ok, e);
    }
    ok
}

#[test]
fn fifo_never_holds_more_than_its_depth() {
    let d = examples::fifo();
    let nl = Netlist::lower(&d);
    let mut c = Checked::default();
    let p = Problem::new("fifo count <= 16", &d, &nl, |u, t| {
        let count = u.sig("count", t);
        le_const(u, &count, 16)
    });
    assert_eq!(p.prove(4, &mut c).unwrap(), Verdict::Proven { k: 1 });
    assert!(c.unsat >= 2, "base and step are both checked UNSAT results");

    // "Full and empty are never both true" holds in every state at all.
    let p = Problem::new("not full and empty", &d, &nl, |u, t| {
        let (full, empty) = (u.bit("full", t), u.bit("empty", t));
        !u.and(full, empty)
    });
    assert_eq!(p.prove(2, &mut c).unwrap(), Verdict::Proven { k: 0 });
}

#[test]
fn a_false_property_gives_a_trace_from_reset() {
    let d = examples::counter();
    let nl = Netlist::lower(&d);
    let mut c = Checked::default();
    let p = Problem::new("count never reaches 5", &d, &nl, |u, t| {
        let count = u.sig("count", t);
        !u.eq_const(&count, 5)
    })
    .watching(&["en", "clear", "count"]);
    let v = p.bmc(10, &mut c).unwrap();
    let Verdict::Falsified(tr) = v else { panic!("expected a counterexample, got {v:?}") };
    assert_eq!(tr.at, 5, "the shortest way to 5 is five enabled cycles");
    let count = &tr.signals.iter().find(|(n, _)| n == "count").unwrap().1;
    assert_eq!(count, &vec![Some(0), Some(1), Some(2), Some(3), Some(4), Some(5)]);
    let en = &tr.signals.iter().find(|(n, _)| n == "en").unwrap().1;
    assert!(en[..5].iter().all(|v| *v == Some(1)));
    println!("{tr}");
}

#[test]
fn bounded_is_reported_as_bounded() {
    // True for the first 200 cycles, false after: induction cannot close it,
    // and the verdict must say so instead of claiming a proof.
    let d = examples::counter();
    let nl = Netlist::lower(&d);
    let mut c = Checked::default();
    let p = Problem::new("count never reaches 200", &d, &nl, |u, t| {
        let count = u.sig("count", t);
        !u.eq_const(&count, 200)
    });
    match p.prove(3, &mut c).unwrap() {
        Verdict::Bounded { n: 4, step_trace: Some(_) } => {}
        other => panic!("expected bounded(4), got {other:?}"),
    }
    assert_eq!(p.bmc(30, &mut c).unwrap(), Verdict::Bounded { n: 30, step_trace: None });
}

#[test]
fn some_proofs_need_a_deeper_induction() {
    // r2 is always 0, but only because r1 was 0 a cycle earlier.
    let d = build("chain", || {
        let x = input("x", 1);
        let r1 = reg("r1", 1, 0);
        let r2 = reg("r2", 1, 0);
        let r3 = reg("r3", 1, 0);
        r1.next(x & !x);
        r2.next(*r1);
        r3.next(*r2);
        output("out", *r3);
    });
    let nl = Netlist::lower(&d);
    let mut c = Checked::default();
    let p = Problem::new("out is always 0", &d, &nl, |u, t| !u.bit("r3", t));
    assert_eq!(p.prove(5, &mut c).unwrap(), Verdict::Proven { k: 3 });
    // With the invariants about r1 and r2 supplied as lemmas... they are not
    // proven here, so this only shows the mechanism.
    let p = Problem::new("out is always 0", &d, &nl, |u, t| !u.bit("r3", t)).lemma(|u, t| !u.bit("r2", t));
    assert_eq!(p.prove(5, &mut c).unwrap(), Verdict::Proven { k: 1 });
}

#[test]
fn uart_bit_counter_stays_in_range_while_busy() {
    let d = examples::uart_tx();
    let nl = Netlist::lower(&d);
    let mut c = Checked::default();
    let p = Problem::new("busy implies bits <= 9", &d, &nl, |u, t| {
        let busy = u.bit("busy", t);
        let bits = u.sig("bits", t);
        let small = le_const(u, &bits, 9);
        u.implies(busy, small)
    });
    assert!(p.prove(3, &mut c).unwrap().is_proven());
}

/// A memory with one protected address, and the same memory without the guard.
fn guarded_ram(guard: bool) -> quarry::Design {
    build("guarded", || {
        let we = input("we", 1);
        let wa = input("wa", 4);
        let wd = input("wd", 8);
        let ra = input("ra", 4);
        let re = input("re", 1);
        let m = mem("store", 16, 8);
        let allowed = if guard { !wa.eq(13) } else { lit(1, 1) };
        m.write((we & allowed).named("do_write"), wa, wd);
        output("q", m.read_sync(ra, re).named("q"));
        output("now", m.read(ra).named("now"));
    })
}

#[test]
fn one_word_abstraction_proves_a_property_of_every_word() {
    let mut c = Checked::default();
    // "The word at address 13 never changes." Stated on the tracked word W
    // at the arbitrary address a*: if a* is 13, W is what it was a cycle ago.
    let frozen = |u: &mut Unroll, t: usize| {
        let m = u.mem_index("store");
        let star = u.star(m);
        let is13 = u.eq_const(&star, 13);
        let (now, before) = (u.word(m, t), u.word(m, t - 1));
        let same = u.eq(&now, &before);
        u.implies(is13, same)
    };
    let d = guarded_ram(true);
    let nl = Netlist::lower(&d);
    let p = Problem::new("word 13 is frozen", &d, &nl, frozen).mem(|_| MemAbs::Word).from_frame(1);
    assert_eq!(p.prove(2, &mut c).unwrap(), Verdict::Proven { k: 0 });

    // Without the guard the same property is false, and found false.
    let d = guarded_ram(false);
    let nl = Netlist::lower(&d);
    let p = Problem::new("word 13 is frozen", &d, &nl, frozen)
        .mem(|_| MemAbs::Word)
        .from_frame(1)
        .watching(&["we", "wa", "wd", "do_write"]);
    let v = p.prove(2, &mut c).unwrap();
    let Verdict::Falsified(tr) = v else { panic!("expected a counterexample, got {v:?}") };
    let wa = tr.signals.iter().find(|(n, _)| n == "wa").unwrap().1[0];
    assert_eq!(wa, Some(13), "the counterexample writes to address 13");
}

#[test]
fn reads_of_the_tracked_word_return_it() {
    let d = guarded_ram(true);
    let nl = Netlist::lower(&d);
    let mut c = Checked::default();
    // Asynchronous read at a* returns W in the same cycle.
    let p = Problem::new("async read", &d, &nl, |u, t| {
        let m = u.mem_index("store");
        let (star, w) = (u.star(m), u.word(m, t));
        let ra = u.sig("ra", t);
        let now = u.sig("now", t);
        let hit = u.eq(&ra, &star);
        let same = u.eq(&now, &w);
        u.implies(hit, same)
    })
    .mem(|_| MemAbs::Word);
    assert_eq!(p.prove(1, &mut c).unwrap(), Verdict::Proven { k: 0 });
    // Synchronous read: one cycle later, and it is the old contents even if
    // the same address was written in that cycle.
    let p = Problem::new("sync read is read-first", &d, &nl, |u, t| {
        let m = u.mem_index("store");
        let star = u.star(m);
        let old = u.word(m, t - 1);
        let ra = u.sig("ra", t - 1);
        let re = u.bit("re", t - 1);
        let q = u.sig("q", t);
        let hit = u.eq(&ra, &star);
        let cond = u.and(re, hit);
        let same = u.eq(&q, &old);
        u.implies(cond, same)
    })
    .mem(|_| MemAbs::Word)
    .from_frame(1);
    assert_eq!(p.prove(1, &mut c).unwrap(), Verdict::Proven { k: 0 });
    // With the memory left free the same claim cannot be proven: a free
    // abstraction says nothing about what a read returns.
    let p = Problem::new("free memory knows nothing", &d, &nl, |u, t| {
        let now = u.sig("now", t);
        u.eq_const(&now, 0)
    });
    assert!(matches!(p.prove(0, &mut c).unwrap(), Verdict::Falsified(_) | Verdict::Bounded { .. }));
}
