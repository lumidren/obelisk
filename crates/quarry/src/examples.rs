//! Small complete designs. They are the directed test set for the back ends
//! and worked examples of the description language.

use crate::dsl::*;
use crate::ir::Design;

/// An 8-bit counter with enable and synchronous clear.
pub fn counter() -> Design {
    build("counter", || {
        let en = input("en", 1);
        let clear = input("clear", 1);
        let count = reg("count", 8, 0);
        count.when(en, *count + 1);
        count.when(clear, 0);
        output("count", *count);
        output("wrap", (count.eq(255) & en).named("wrap"));
    })
}

/// A 32-bit ALU with the ten RV32I operations.
pub fn alu() -> Design {
    build("alu", || {
        let a = input("a", 32);
        let b = input("b", 32);
        let op = input("op", 4);
        let sh = b.bits(4, 0).named("shamt");
        let result = scope("alu", || {
            select(
                lit(0, 32),
                &[
                    (op.eq(0), (a + b).named("sum")),
                    (op.eq(1), (a - b).named("diff")),
                    (op.eq(2), a.shl(sh)),
                    (op.eq(3), a.lts(b).zext(32)),
                    (op.eq(4), a.ltu(b).zext(32)),
                    (op.eq(5), a ^ b),
                    (op.eq(6), a.shr(sh)),
                    (op.eq(7), a.sra(sh)),
                    (op.eq(8), a | b),
                    (op.eq(9), a & b),
                ],
            )
            .named("result")
        });
        output("result", result);
        output("zero", result.is_zero());
    })
}

/// A 16-entry synchronous FIFO built on a memory with an asynchronous read.
pub fn fifo() -> Design {
    build("fifo", || {
        let push = input("push", 1);
        let pop = input("pop", 1);
        let din = input("din", 12);
        let store = mem("store", 16, 12);
        let head = reg("head", 4, 0);
        let tail = reg("tail", 4, 0);
        let count = reg("count", 5, 0);
        let full = count.eq(16).named("full");
        let empty = count.is_zero().named("empty");
        let do_push = (push & !full).named("do_push");
        let do_pop = (pop & !empty).named("do_pop");
        store.write(do_push, *tail, din);
        tail.when(do_push, *tail + 1);
        head.when(do_pop, *head + 1);
        count.when(do_push & !do_pop, *count + 1);
        count.when(do_pop & !do_push, *count - 1);
        output("dout", store.read(*head));
        output("full", full);
        output("empty", empty);
        output("count", *count);
    })
}

/// A UART transmitter: 8 data bits, no parity, one stop bit, with a
/// programmable clock divider.
pub fn uart_tx() -> Design {
    build("uart_tx", || {
        let start = input("start", 1);
        let data = input("data", 8);
        let div = input("div", 8);
        let busy = reg("busy", 1, 0);
        let shift = reg("shift", 10, 0x3FF);
        let bits = reg("bits", 4, 0);
        let tick_cnt = reg("tick_cnt", 8, 0);
        let tick = scope("baud", || {
            let tick = tick_cnt.eq(0).named("tick");
            tick_cnt.next(mux(tick | !*busy, div, *tick_cnt - 1));
            tick
        });
        let load = (start & !*busy).named("load");
        let last = bits.eq(9).named("last");
        // Frame, least significant bit first: start(0), data, stop(1).
        shift.when(*busy & tick, cat(&[lit(1, 1), shift.bits(9, 1)]));
        shift.when(load, cat(&[lit(1, 1), data, lit(0, 1)]));
        bits.when(*busy & tick, *bits + 1);
        bits.when(load, 0);
        busy.when(*busy & tick & last, 0);
        busy.when(load, 1);
        output("tx", mux(*busy, shift.bit(0), lit(1, 1)));
        output("busy", *busy);
    })
}

/// Greatest common divisor by repeated subtraction.
pub fn gcd() -> Design {
    build("gcd", || {
        let go = input("go", 1);
        let x_in = input("x", 16);
        let y_in = input("y", 16);
        let x = reg("x", 16, 0);
        let y = reg("y", 16, 0);
        let running = reg("running", 1, 0);
        let done = (y.is_zero() | x.eq(*y)).named("done");
        let x_bigger = y.ltu(*x).named("x_bigger");
        x.when(*running & !done & x_bigger, *x - *y);
        y.when(*running & !done & !x_bigger, *y - *x);
        running.when(*running & done, 0);
        x.when(go & !*running, x_in);
        y.when(go & !*running, y_in);
        running.when(go & !*running, 1);
        output("result", *x);
        output("valid", !*running);
    })
}

/// A table lookup through a memory with a synchronous read, like block RAM.
pub fn rom_lookup() -> Design {
    build("rom_lookup", || {
        let addr = input("addr", 5);
        let en = input("en", 1);
        let we = input("we", 1);
        let wdata = input("wdata", 36);
        let table = mem("table", 32, 36);
        let init: Vec<u64> = (0..32u64).map(|i| (i * 0x1_2345_6789) & 0xF_FFFF_FFFF).collect();
        table.init(&init);
        table.write(we, addr, wdata);
        let q = table.read_sync(addr, en).named("q");
        output("data", q.bits(31, 0));
        output("tag", q.bits(35, 32));
    })
}

/// Every example, by name.
pub fn all() -> Vec<Design> {
    vec![counter(), alu(), fifo(), uart_tx(), gcd(), rom_lookup()]
}
