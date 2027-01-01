//! The security properties of the SoC, as formulas over its gate netlist.
//!
//! Each property is stated at an interface, not on the design's own verdict
//! signals: the RAM as a store of words, the register state that defines
//! privilege, the bus strobes that reach the devices, the output pins. The
//! tag rule and the PMP rule are written out again here, from the
//! architecture document, in a different form from the hardware description.
//! If the design computed "allowed" wrongly, restating its own signal would
//! prove nothing.
//!
//! **RAM** is modelled by the one-word abstraction: `W` is the contents (data
//! and tag) of the word at an arbitrary address `a*`. "W changed" means a
//! write landed on that word. A property about `W` is a property of every
//! word of RAM.
//!
//! Strength of each result is whatever [`plumb::mc`] returns and nothing
//! more: proven, bounded(n) or falsified.

use plumb::mc::Problem;
use plumb::unroll::{MemAbs, Unroll};
use plumb::Lit;
use quarry::gate::Netlist;
use quarry::Design;

/// A property, with the claim it supports and how deep to try induction.
pub struct Spec {
    pub id: &'static str,
    pub claim: &'static str,
    pub text: &'static str,
    pub max_k: usize,
    pub build: for<'a> fn(&'a Design, &'a Netlist) -> Problem<'a>,
}

// ---- pieces of the architecture, restated --------------------------------

/// Privilege that data accesses are checked against: `mstatus.MPRV`
/// substitutes `MPP` for the current privilege in machine mode.
fn eff_m(u: &mut Unroll, t: usize) -> Lit {
    let m = u.bit("priv_m", t);
    let mprv = u.bit("mstatus_mprv", t);
    let mpp = u.bit("mstatus_mpp_m", t);
    let sel = u.and(m, mprv);
    u.ite(sel, mpp, m)
}

/// Rules T4 to T6a: `tag` is owned by the running task if it equals the
/// owner register and is a task tag, 1 to 14.
fn owned(u: &mut Unroll, tag: &[Lit], t: usize) -> Lit {
    let mtag = u.sig("mtag", t);
    let same = u.eq(tag, &mtag[0..4]);
    let zero = u.eq_const(tag, 0);
    let shared = u.eq_const(tag, 15);
    let a = u.and(same, !zero);
    u.and(a, !shared)
}

/// Unsigned `a < b`: there is no carry out of `a + !b + 1`.
///
/// This is deliberately the same borrow chain, gate for gate, that the
/// netlist lowering builds for a comparison. The prover shares identical
/// structure, so a comparison in a property costs nothing when the design
/// makes the same comparison of the same signals. What is restated
/// independently in this file is the rule (which comparisons, in what
/// priority, with which permission), not the meaning of "less than".
fn ult(u: &mut Unroll, a: &[Lit], b: &[Lit]) -> Lit {
    let mut c = u.t();
    for i in 0..a.len() {
        let nb = !b[i];
        let x = u.xor(a[i], nb);
        let g = u.and(a[i], nb);
        let p = u.and(x, c);
        c = u.or(g, p);
    }
    !c
}

/// PMP as the privileged specification states it, for the 4-byte granule at
/// word address `a` (30 bits). `perm`: 0 read, 1 write, 2 execute.
fn pmp_allows(u: &mut Unroll, a: &[Lit], perm: usize, machine: Lit, t: usize) -> Lit {
    let mut result = machine; // no entry matches: machine mode passes, user mode fails
    for i in (0..4).rev() {
        let cfg = u.sig(&format!("pmpcfg{i}"), t);
        let pa = u.sig(&format!("pmpaddr{i}"), t);
        let lo = if i == 0 { u.constant(0, 30) } else { u.sig(&format!("pmpaddr{}", i - 1), t) };
        // TOR: lo <= a < pa
        let below = ult(u, a, &lo);
        let under = ult(u, a, &pa);
        let tor = u.and(!below, under);
        let na4 = u.eq(a, &pa);
        // NAPOT: bit j of the address is ignored if bits 0..j of pmpaddr are all ones.
        let mut napot = u.t();
        let mut ones_below = u.t();
        for j in 0..30 {
            let x = u.xor(a[j], pa[j]);
            let ok = u.or(ones_below, !x);
            napot = u.and(napot, ok);
            ones_below = u.and(ones_below, pa[j]);
        }
        let (a0, a1) = (cfg[3], cfg[4]);
        let m_tor = u.and(a0, !a1);
        let m_na4 = u.and(!a0, a1);
        let m_napot = u.and(a0, a1);
        let h1 = u.and(m_tor, tor);
        let h2 = u.and(m_na4, na4);
        let h3 = u.and(m_napot, napot);
        let h12 = u.or(h1, h2);
        let hit = u.or(h12, h3);
        let unlocked_m = u.and(machine, !cfg[7]);
        let ok = u.or(unlocked_m, cfg[perm]);
        // Lowest-numbered matching entry decides.
        result = u.ite(hit, ok, result);
    }
    result
}

/// Word address (30 bits) of the tracked RAM word.
fn ram_word_addr(u: &mut Unroll, ram: usize) -> Vec<Lit> {
    let star = u.star(ram);
    let mut a = star.clone();
    let base = u.constant(0x8000_0000u64 >> 2 >> star.len(), 30 - star.len());
    a.extend(base);
    a
}

fn ram_only(name: &str) -> MemAbs {
    if name == "ram" {
        MemAbs::Word
    } else {
        MemAbs::Free
    }
}

/// `v(t) != v(t-1)` for a named signal.
fn changed(u: &mut Unroll, name: &str, t: usize) -> Lit {
    let (now, before) = (u.sig(name, t), u.sig(name, t - 1));
    !u.eq(&now, &before)
}

fn stable(u: &mut Unroll, name: &str, t: usize) -> Lit {
    !changed(u, name, t)
}

// ---- the properties ---------------------------------------------------------

/// C2: a store that breaks the tag rule changes no RAM word.
fn c2_store<'a>(d: &'a Design, nl: &'a Netlist) -> Problem<'a> {
    Problem::new("C2-store", d, nl, |u, t| {
        let ram = u.mem_index("ram");
        let (now, before) = (u.word(ram, t), u.word(ram, t - 1));
        let same = u.eq(&now, &before);
        let m = eff_m(u, t - 1);
        let own = owned(u, &before[32..36], t - 1);
        let allowed = u.or(m, own);
        u.or(same, allowed)
    })
    .mem(ram_only)
    .from_frame(1)
    .watching(&["priv_m", "mtag", "mem.ram_we", "m_valid", "m_result", "mem.word", "mem.byp_valid", "ram_b_q"])
}

/// C3: a tag changes only by a machine-privilege store with RETAG set, and
/// then to the store tag.
fn c3_tag<'a>(d: &'a Design, nl: &'a Netlist) -> Problem<'a> {
    Problem::new("C3-tag", d, nl, |u, t| {
        let ram = u.mem_index("ram");
        let (now, before) = (u.word(ram, t), u.word(ram, t - 1));
        let same_tag = u.eq(&now[32..36], &before[32..36]);
        let m = eff_m(u, t - 1);
        let mtag = u.sig("mtag", t - 1);
        let is_stag = u.eq(&now[32..36], &mtag[4..8]);
        let a = u.and(m, mtag[8]);
        let retagged = u.and(a, is_stag);
        u.or(same_tag, retagged)
    })
    .mem(ram_only)
    .from_frame(1)
    .watching(&["priv_m", "mtag", "mem.ram_we", "m_result"])
}

/// C1: nothing is written to RAM unless PMP grants write access to that
/// address at the effective privilege. Stated at the RAM write port itself:
/// whenever its enable is high, the address on the port passes the PMP rule.
fn c1_pmp_store<'a>(d: &'a Design, nl: &'a Netlist) -> Problem<'a> {
    Problem::new("C1-store", d, nl, |u, t| {
        let ram = u.mem_index("ram");
        let (en, addr) = {
            let port = &u.nl.mems[ram].wports[0];
            (port.en, port.addr.clone())
        };
        let en = u.gate(en, t);
        let mut a = u.gates(&addr, t);
        let base = u.constant(0x8000_0000u64 >> 2 >> a.len(), 30 - a.len());
        a.extend(base);
        let m = eff_m(u, t);
        let ok = pmp_allows(u, &a, 1, m, t);
        u.implies(en, ok)
    })
    .watching(&["priv_m", "mem.ram_we", "m_result", "pmpcfg0", "pmpaddr0"])
}

/// Auxiliary invariant: no pipeline stage holds an instruction marked as
/// both a load and a store. Proven on its own, then used as a lemma.
fn inv_control<'a>(d: &'a Design, nl: &'a Netlist) -> Problem<'a> {
    Problem::new("INV-control", d, nl, control_exclusive)
}

fn control_exclusive(u: &mut Unroll, t: usize) -> Lit {
    let el = u.bit("ex.is_load", t);
    let es = u.bit("ex.is_store", t);
    let ml = u.bit("m_is_load", t);
    let ms = u.bit("mem.is_store", t);
    let a = u.and(el, es);
    let b = u.and(ml, ms);
    let both = u.or(a, b);
    !both
}

/// The memory stage commits a load from the tracked word.
fn committed_load_at_star(u: &mut Unroll, ram: usize, t: usize) -> Lit {
    let valid = u.bit("m_valid", t);
    let trap = u.bit("mem.trap", t);
    let is_load = u.bit("m_is_load", t);
    let addr = u.sig("m_result", t);
    let a = ram_word_addr(u, ram);
    let at_star = u.eq(&addr[2..32], &a);
    let x = u.and(valid, !trap);
    let y = u.and(x, is_load);
    u.and(y, at_star)
}

/// C2: a load that breaks the tag rule does not commit, so it writes no register.
fn c2_load<'a>(d: &'a Design, nl: &'a Netlist) -> Problem<'a> {
    Problem::new("C2-load", d, nl, |u, t| {
        let ram = u.mem_index("ram");
        let load = committed_load_at_star(u, ram, t);
        let w = u.word(ram, t);
        let m = eff_m(u, t);
        let own = owned(u, &w[32..36], t);
        let shared = u.eq_const(&w[32..36], 15);
        let tag_ok = u.or(own, shared);
        let tag_ok = u.or(m, tag_ok);
        u.implies(load, tag_ok)
    })
    .mem(ram_only)
    .lemma(control_exclusive)
    .watching(&["priv_m", "mtag", "m_valid", "m_result", "m_is_load", "mem.is_store", "mem.trap"])
}

/// C1 for reads: a load from anywhere commits only if PMP grants read access
/// to its address at the effective privilege.
fn c1_pmp_load<'a>(d: &'a Design, nl: &'a Netlist) -> Problem<'a> {
    Problem::new("C1-load", d, nl, |u, t| {
        let valid = u.bit("m_valid", t);
        let trap = u.bit("mem.trap", t);
        let is_load = u.bit("m_is_load", t);
        let addr = u.sig("m_result", t);
        let m = eff_m(u, t);
        let ok = pmp_allows(u, &addr[2..32], 0, m, t);
        let x = u.and(valid, !trap);
        let load = u.and(x, is_load);
        u.implies(load, ok)
    })
    .lemma(control_exclusive)
    .watching(&["priv_m", "m_valid", "m_result", "m_is_load", "mem.is_store", "mem.trap"])
}

/// C1 for fetch: decode marks an instruction as faulting whenever its
/// address is outside ROM and RAM or PMP denies execute at the current privilege.
fn c1_fetch<'a>(d: &'a Design, nl: &'a Netlist) -> Problem<'a> {
    Problem::new("C1-fetch", d, nl, |u, t| {
        let pc = u.sig("pc_d", t);
        let m = u.bit("priv_m", t);
        let ok = pmp_allows(u, &pc[2..32], 2, m, t);
        let (in_rom, in_ram) = fetch_region(u, &pc);
        let mapped = u.or(in_rom, in_ram);
        let allowed = u.and(ok, mapped);
        let exc = u.bit("decode.exc", t);
        u.or(allowed, exc)
    })
    .watching(&["pc_d", "priv_m", "decode.exc", "pmpcfg0", "pmpaddr0"])
}

/// Is a fetch address inside ROM, inside RAM? (Sizes from the netlist.)
fn fetch_region(u: &mut Unroll, pc: &[Lit]) -> (Lit, Lit) {
    let rom_aw = u.nl.mems[u.mem_index("rom")].depth.trailing_zeros() as usize;
    let ram_aw = u.nl.mems[u.mem_index("ram")].depth.trailing_zeros() as usize;
    let in_rom = u.eq_const(&pc[rom_aw + 2..32], 0);
    let in_ram = u.eq_const(&pc[ram_aw + 2..32], 0x8000_0000u64 >> (ram_aw + 2));
    (in_rom, in_ram)
}

/// C2 for fetch: in user mode, decode marks an instruction as faulting
/// unless the tag of the word it was fetched from is owned or shared. ROM
/// carries the kernel tag.
fn c2_fetch<'a>(d: &'a Design, nl: &'a Netlist) -> Problem<'a> {
    Problem::new("C2-fetch", d, nl, |u, t| {
        let pc = u.sig("pc_d", t);
        let m = u.bit("priv_m", t);
        let (_, in_ram) = fetch_region(u, &pc);
        let word = u.sig("fetch.ram_q", t);
        let kernel = u.constant(0, 4);
        let tag = u.ite_bits(in_ram, &word[32..36], &kernel);
        let own = owned(u, &tag, t);
        let shared = u.eq_const(&tag, 15);
        let ok = u.or_all(&[m, own, shared]);
        let exc = u.bit("decode.exc", t);
        u.or(ok, exc)
    })
    .watching(&["pc_d", "priv_m", "mtag", "decode.exc", "fetch.ram_q"])
}

/// A fault found in decode travels with its instruction and becomes a trap
/// at the commit point: the three links of that chain.
fn c2_carry<'a>(d: &'a Design, nl: &'a Netlist) -> Problem<'a> {
    Problem::new("C2-carry", d, nl, |u, t| {
        let stalled = u.bit("stall_ex", t - 1);
        let d_exc = u.bit("decode.exc", t - 1);
        let e_exc_before = u.bit("ex.exc_in", t - 1);
        let e_exc = u.bit("ex.exc_in", t);
        let m_exc = u.bit("mem.exc_in", t);
        let m_valid = u.bit("m_valid", t);
        let trap = u.bit("mem.trap", t);
        // Decode to execute, when execute takes a new instruction.
        let took = u.and(!stalled, d_exc);
        let a = u.implies(took, e_exc);
        // Execute to memory, every cycle.
        let b = u.implies(e_exc_before, m_exc);
        // A faulting instruction at the commit point traps.
        let faulting = u.and(m_valid, m_exc);
        let c = u.implies(faulting, trap);
        u.and_all(&[a, b, c])
    })
    .from_frame(1)
}

/// A trapping instruction writes no register and no memory, and strobes no device.
fn c2_trap_is_clean<'a>(d: &'a Design, nl: &'a Netlist) -> Problem<'a> {
    Problem::new("C2-trap", d, nl, |u, t| {
        let trap = u.bit("mem.trap", t);
        let rd = u.bit("mem.rd_we", t);
        let ram = u.bit("mem.ram_we", t);
        let we = u.bit("mem.mmio_we", t);
        let re = u.bit("mem.mmio_re", t);
        let any = u.or_all(&[rd, ram, we, re]);
        u.implies(trap, !any)
    })
}

/// C2: no device sees a read or write strobe that breaks the tag rule.
fn c2_device<'a>(d: &'a Design, nl: &'a Netlist) -> Problem<'a> {
    Problem::new("C2-device", d, nl, |u, t| {
        let we = u.bit("mem.mmio_we", t);
        let re = u.bit("mem.mmio_re", t);
        let addr = u.sig("m_result", t);
        let tags = u.sig("sysctl.devtags", t);
        let m = eff_m(u, t);
        // The owner tag of the addressed slot.
        let mut tag = u.constant(0, 4);
        for s in 0..8u64 {
            let here = u.eq_const(&addr[8..11], s);
            let slot_tag = tags[4 * s as usize..4 * s as usize + 4].to_vec();
            tag = u.ite_bits(here, &slot_tag, &tag);
        }
        let own = owned(u, &tag, t);
        let shared = u.eq_const(&tag, 15);
        let may_write = u.or(m, own);
        let rd_ok = u.or(may_write, shared);
        let a = u.implies(we, may_write);
        let b = u.implies(re, rd_ok);
        u.and(a, b)
    })
    .watching(&["priv_m", "mtag", "m_result", "sysctl.devtags", "mem.mmio_we"])
}

/// C3: the owner register, the PMP registers and the device owner tags
/// change only in machine mode.
fn c3_registers<'a>(d: &'a Design, nl: &'a Netlist) -> Problem<'a> {
    Problem::new("C3-registers", d, nl, |u, t| {
        let m = u.bit("priv_m", t - 1);
        let mut all_same = u.t();
        for name in [
            "mtag", "pmpcfg0", "pmpcfg1", "pmpcfg2", "pmpcfg3", "pmpaddr0", "pmpaddr1", "pmpaddr2",
            "pmpaddr3", "sysctl.devtag", "sysctl.devlock", "mtvec",
        ] {
            let s = stable(u, name, t);
            all_same = u.and(all_same, s);
        }
        u.or(m, all_same)
    })
    .from_frame(1)
    .watching(&["priv_m", "mtag", "sysctl.devtag"])
}

/// C20: privilege rises only by a trap, and a trap goes to the handler.
fn c20_privilege<'a>(d: &'a Design, nl: &'a Netlist) -> Problem<'a> {
    Problem::new("C20-privilege", d, nl, |u, t| {
        let was_m = u.bit("priv_m", t - 1);
        let is_m = u.bit("priv_m", t);
        let trap = u.bit("mem.trap", t - 1);
        let rose = u.and(!was_m, is_m);
        let a = u.implies(rose, trap);
        // After a trap the fetch address is the handler.
        let pc = u.sig("pc_f", t);
        let mtvec = u.sig("mtvec", t - 1);
        let mut target = u.constant(0, 2);
        target.extend(mtvec);
        let at_handler = u.eq(&pc, &target);
        let b = u.implies(trap, at_handler);
        let c = u.implies(trap, is_m);
        let ab = u.and(a, b);
        u.and(ab, c)
    })
    .from_frame(1)
    .watching(&["priv_m", "mem.trap", "pc_f", "mtvec"])
}

/// C4: while the watchdog is expired or the system halted, the pins show the safe word.
fn c4_safe_pins<'a>(d: &'a Design, nl: &'a Netlist) -> Problem<'a> {
    Problem::new("C4-pins", d, nl, |u, t| {
        let expired = u.bit("wdt.expired", t);
        let halted = u.bit("sysctl.halted", t);
        let unsafe_ = u.or(expired, halted);
        let pins = u.sig("out.pins", t);
        let safe = u.sig("out.safe", t);
        let same = u.eq(&pins, &safe);
        u.implies(unsafe_, same)
    })
}

/// C4: expiry and halt are sticky, and a locked safe word never changes.
fn c4_sticky<'a>(d: &'a Design, nl: &'a Netlist) -> Problem<'a> {
    Problem::new("C4-sticky", d, nl, |u, t| {
        let e0 = u.bit("wdt.expired", t - 1);
        let e1 = u.bit("wdt.expired", t);
        let h0 = u.bit("sysctl.halted", t - 1);
        let h1 = u.bit("sysctl.halted", t);
        let l0 = u.bit("out.lock", t - 1);
        let l1 = u.bit("out.lock", t);
        let safe_same = stable(u, "out.safe", t);
        let a = u.implies(e0, e1);
        let b = u.implies(h0, h1);
        let c = u.implies(l0, l1);
        let dd = u.implies(l0, safe_same);
        u.and_all(&[a, b, c, dd])
    })
    .from_frame(1)
}

/// The watchdog kick as the bus sees it: a committed write of the key to WDT offset 0.
fn wdt_write(u: &mut Unroll, off: u64, t: usize) -> Lit {
    let we = u.bit("mem.mmio_we", t);
    let addr = u.sig("m_result", t);
    let here = u.eq_const(&addr[0..11], 0x300 + off);
    u.and(we, here)
}

/// C4: a running watchdog that is not kicked counts down by one each cycle,
/// and at zero it expires. (That it therefore expires within period + 2
/// cycles of the last kick is a three-line argument on top of this.)
fn c4_countdown<'a>(d: &'a Design, nl: &'a Netlist) -> Problem<'a> {
    Problem::new("C4-countdown", d, nl, |u, t| {
        let enable = u.bit("wdt.enable", t - 1);
        let expired = u.bit("wdt.expired", t - 1);
        let running = u.and(enable, !expired);
        let kick_write = wdt_write(u, 0, t - 1);
        let period_write = wdt_write(u, 4, t - 1);
        let touched = u.or(kick_write, period_write);
        let quiet = u.and(running, !touched);
        let c0 = u.sig("wdt.count", t - 1);
        let c1 = u.sig("wdt.count", t);
        let zero = u.eq_const(&c0, 0);
        // c1 + 1 == c0, as a ripple increment of c1.
        let mut carry = u.t();
        let mut dec_ok = u.t();
        for i in 0..32 {
            let sum = u.xor(c1[i], carry);
            let same = u.xor(sum, c0[i]);
            dec_ok = u.and(dec_ok, !same);
            carry = u.and(c1[i], carry);
        }
        let counts = u.or(zero, dec_ok);
        let a = u.implies(quiet, counts);
        let at_zero = u.and(quiet, zero);
        let now_expired = u.bit("wdt.expired", t);
        let b = u.implies(at_zero, now_expired);
        u.and(a, b)
    })
    .from_frame(1)
    .watching(&["wdt.enable", "wdt.expired", "wdt.count", "mem.mmio_we", "m_result"])
}

/// C5: once locked, the lock, the enable and the period never change, and
/// the count never goes up except to the locked period.
fn c5_locked<'a>(d: &'a Design, nl: &'a Netlist) -> Problem<'a> {
    Problem::new("C5-locked", d, nl, |u, t| {
        let l0 = u.bit("wdt.lock", t - 1);
        let l1 = u.bit("wdt.lock", t);
        let en_same = stable(u, "wdt.enable", t);
        let period_same = stable(u, "wdt.period", t);
        let c0 = u.sig("wdt.count", t - 1);
        let c1 = u.sig("wdt.count", t);
        let period = u.sig("wdt.period", t - 1);
        let grew = ult(u, &c0, &c1);
        let reloaded = u.eq(&c1, &period);
        let count_ok = u.or(!grew, reloaded);
        let all = u.and_all(&[l1, en_same, period_same, count_ok]);
        u.implies(l0, all)
    })
    .from_frame(1)
    .watching(&["wdt.lock", "wdt.enable", "wdt.period", "wdt.count"])
}

/// C21: a chip select that is locked stays locked, and its pin stays off.
fn c21_lock<'a>(d: &'a Design, nl: &'a Netlist) -> Problem<'a> {
    Problem::new("C21-lock", d, nl, |u, t| {
        let l0 = u.sig("spi.lock", t - 1);
        let l1 = u.sig("spi.lock", t);
        let pin = u.sig("spi.select", t);
        let mut all = u.t();
        for i in 0..l0.len() {
            let held = u.and(l1[i], !pin[i]);
            let ok = u.implies(l0[i], held);
            all = u.and(all, ok);
        }
        all
    })
    .from_frame(1)
    .watching(&["spi.lock", "spi.cs"])
}

/// The cycle counter, which is also the timer, goes up by one every cycle.
/// Found missing by the mutation campaign: a counter that ran backwards
/// passed everything else.
fn t_mcycle<'a>(d: &'a Design, nl: &'a Netlist) -> Problem<'a> {
    Problem::new("T-mcycle", d, nl, |u, t| {
        let c0 = u.sig("mcycle", t - 1);
        let c1 = u.sig("mcycle", t);
        // c0 + 1 == c1, as a ripple increment of c0.
        let mut carry = u.t();
        let mut ok = u.t();
        for i in 0..64 {
            let sum = u.xor(c0[i], carry);
            let differs = u.xor(sum, c1[i]);
            ok = u.and(ok, !differs);
            carry = u.and(c0[i], carry);
        }
        ok
    })
    .from_frame(1)
}

/// Every property, in the order they are reported.
pub fn all() -> Vec<Spec> {
    vec![
        Spec { id: "INV-control", claim: "lemma", text: "No pipeline stage holds an instruction marked as both load and store", max_k: 2, build: inv_control },
        Spec { id: "C1-store", claim: "C1", text: "The RAM write enable is high only if PMP grants write access to the address on the port", max_k: 1, build: c1_pmp_store },
        Spec { id: "C1-load", claim: "C1", text: "A load commits only if PMP grants read access to its address (uses INV-control)", max_k: 1, build: c1_pmp_load },
        Spec { id: "C1-fetch", claim: "C1", text: "Decode marks an instruction as faulting unless its address is mapped and PMP grants execute", max_k: 0, build: c1_fetch },
        Spec { id: "C2-store", claim: "C2", text: "A RAM word changes only if the writer has machine privilege or owns the word", max_k: 2, build: c2_store },
        Spec { id: "C2-load", claim: "C2", text: "A load from RAM commits only if the tag rule allows the read (uses INV-control)", max_k: 2, build: c2_load },
        Spec { id: "C2-fetch", claim: "C2", text: "In user mode, decode marks an instruction as faulting unless the tag of its word is owned or shared", max_k: 0, build: c2_fetch },
        Spec { id: "C2-carry", claim: "C2", text: "A fault found in decode stays with its instruction and traps at the commit point", max_k: 0, build: c2_carry },
        Spec { id: "C2-device", claim: "C2", text: "A device read or write strobe is raised only if the tag rule allows it", max_k: 1, build: c2_device },
        Spec { id: "C2-trap", claim: "C2", text: "A trapping instruction writes no register or memory and strobes no device", max_k: 1, build: c2_trap_is_clean },
        Spec { id: "C3-tag", claim: "C3", text: "A tag changes only by a machine-privilege store with RETAG set, to the store tag", max_k: 2, build: c3_tag },
        Spec { id: "C3-registers", claim: "C3", text: "The owner register, PMP registers, device tags and trap vector change only in machine mode", max_k: 1, build: c3_registers },
        Spec { id: "C4-pins", claim: "C4", text: "While expired or halted, the output pins equal the safe word", max_k: 0, build: c4_safe_pins },
        Spec { id: "C4-sticky", claim: "C4", text: "Expiry and halt never clear; a locked safe word never changes", max_k: 0, build: c4_sticky },
        Spec { id: "C4-countdown", claim: "C4", text: "A running watchdog that is not kicked counts down by one per cycle and expires at zero", max_k: 0, build: c4_countdown },
        Spec { id: "C5-locked", claim: "C5", text: "Once locked: lock, enable and period never change; the count only falls or reloads the period", max_k: 0, build: c5_locked },
        Spec { id: "C21-lock", claim: "C21", text: "A chip select that is locked stays locked, and its pin stays off, until reset", max_k: 0, build: c21_lock },
        Spec { id: "T-mcycle", claim: "timer", text: "The cycle counter, which is the timer, increases by one every cycle", max_k: 0, build: t_mcycle },
        Spec { id: "C20-privilege", claim: "C20", text: "Privilege rises only by a trap, and a trap continues at the handler address in machine mode", max_k: 1, build: c20_privilege },
    ]
}
