# Progress

Exact state of the build. Read this first in every session. Update it in the same commit as the work.

Last updated: 2026-12-25

## Milestones

| # | Milestone | State |
|---|-----------|-------|
| 0 | README and architecture | done, pushed |
| 1 | Hardware language and simulator (`quarry`) | done, pushed |
| 2 | Processor (`menhir`, `iss`) | done, pushed |
| 3 | Proofs (`plumb`, `plumbcheck`) | next |
| 4 | Compiler (`basalt`, `st`) | not started |
| 5 | Secure boot and kernel (`plinth`, `strata`) | not started |
| 6 | Plant and safety tests (`cistern`) | not started |
| 7 | Board (`OBELISK-1`) | not started |
| 8 | Microscope | not started |

## Done

- **M0.** README with every part marked planned, architecture, decisions, document checker. Private repo `lumidren/obelisk` created, `main` pushed.
- **M1.** `crates/kit` (rng, json, results writer). `crates/quarry`:
  - `ir.rs` design IR and `Builder`: width rules, scopes, source locations, loop detection.
  - `dsl.rs` the description language (thread-local builder, `#[track_caller]`).
  - `sim.rs` fast simulator, snapshots.
  - `gate.rs` gate netlist (AND/OR/XOR/NOT/MUX/DFF/memory ports), stats, fan-in cones, 64-lane gate simulator, load from a fast-sim snapshot.
  - `verilog.rs` emitter, `vparse.rs` strict read-back parser.
  - `wave.rs` waveforms with source locations, VCD and JSON.
  - `equiv.rs` cross-checks and constrained-random stimulus, `fuzz.rs` random designs, `examples.rs` six small designs.
  - `src/bin/quarry.rs` CLI: `list`, `emit <name> <dir>`.
  - Claim C7 is `tested`. Numbers in `results/quarry.json`.

- **M2.**
  - `crates/iss`: reference model (RV32IM, M/U, traps, interrupts, PMP, MPRV, tags, device tags). No dependencies. `tests/directed.rs` asserts on hand-derived expectations.
  - `crates/rvasm`: encoders and a two-pass text assembler with a line map. This is also the assembler for milestone 4.
  - `crates/testprogs`: 19 directed programs (`lib.rs`) and the random program generator with its fixed ROM stub (`random.rs`).
  - `crates/menhir`: `core.rs` (pipeline), `periph.rs` (SYSCTL, TIMER, WDT, OUT, GPIO, SPI0, UART), `lib.rs` (SoC top, `Cfg` with build-time protection switches, `Cfg::baseline()`), `tb.rs` (harness, retire records), `pins.rs` (serial and SPI pin models).
  - Tests: `tests/directed.rs` (lockstep on the directed programs), `tests/random.rs` (10 million instruction campaign, coverage asserts, saved seeds in `tests/regress/seeds.txt`, baseline build), `tests/devices.rs` (watchdog and safe state to the cycle, UART, RS-485, SPI, GPIO), `tests/soc_backends.rs` (gate cost of tags and PMP, zero cycle cost, SoC at gate level, SoC Verilog round trip).
  - Claim C6 is `tested`. Numbers in `results/menhir.json`.

## Next

Milestone 3, in this order:

1. `crates/plumb`: CDCL SAT solver (two watched literals, first-UIP learning, restarts, clause deletion) that writes a certificate: every learned clause with the IDs of the clauses it was resolved from (D-011).
2. `crates/plumbcheck`: the checker. Tiny, no dependencies, replays unit propagation over the named clauses only.
3. Tseitin encoding of a `quarry::gate::Netlist` transition relation; memories as free inputs at read ports (D-012); cone-of-influence reduction.
4. Bounded model checking and k-induction. A counterexample is replayed on the gate simulator and saved as a waveform.
5. Properties on the real SoC netlist. The memory stage was shaped for this (D-009, D-032): C1 (`mem.ram_we` implies PMP grants write at the effective privilege), C2 (`mem.ram_we`, `mem.mmio_we`, `mem.mmio_re` and `mem.rd_we` are low when the tag check fails), C3 (tag bits written and `mtag`/`devtag` change only at machine privilege), C4 (`wdt.expired` implies `out.pins == out.safe` and `expired` is stable), C5 (locked period and enable cannot change; no kick after expiry).
   Signal names to use are the scoped names in `core.rs` and `periph.rs` (`mem.commit`, `mem.tag_ok`, `mem.pmp_ok`, `mem.eff_m`, `wdt.lock`, ...).
6. Mutation campaign: inject bugs into the netlist (reuse the mutation idea in `quarry/tests/backends.rs`), run proofs and lockstep, publish caught and escaped. Also classify the escaped quarry mutants as equivalent or missed (D-029).
7. State for each result exactly: proven, bounded(N) or tested.

Performance note for later milestones: the fast simulator runs the SoC at about 80 thousand cycles per second in lockstep on this laptop. That is enough for milestone 3. The live demo and long firmware runs will want the Rust-generating back end (D-031).

## Broken or blocked

Nothing.

## Known gaps, recorded honestly

- Escaped mutants in the quarry teeth tests are not yet classified as equivalent or missed. Do it with the solver in M3 (D-029).
- The emitted Verilog has never been read by an external tool.
- The lockstep teeth check is shallow: it only shows that a model built without tags or PMP is caught. Real mutation testing of the pipeline is milestone 3.
- Instruction fetch has no bypass from a store in flight: code that writes code must execute `FENCE.I` (D-034). The random programs never write to code.
- SPI MISO is sampled without a synchroniser.

## Pending by design

FPGA synthesis and clock speed, a physical board, KiCad ERC/DRC, the official RISC-V compliance suite. See architecture section 18.

## Commands

```
scripts/check.sh                 # everything, full sizes, rewrites results/ and doc numbers
scripts/check.sh --fast          # short, changes no files
py -3.12 scripts/checkdocs.py    # documents only
py -3.12 scripts/numbers.py      # copy results/ values into the doc number markers
cargo test --offline -j 2 -p quarry
cargo test --offline -j 2 -p iss
cargo test --offline -j 2 -p menhir --test directed -- --nocapture
OBELISK_FAST=1 cargo test --offline -j 2 -p menhir --test random -- --nocapture   # short campaign
cargo test --offline -j 2 -p menhir --test random -- --nocapture                  # 10 million instructions, about 5 minutes
cargo run --offline -j 2 -p quarry -- list
cargo run --offline -j 2 -p quarry -- emit uart_tx target/emit_demo
```

Rust builds always use `cargo --offline -j 2`.

## Machine rules (short form)

No installs. No Docker. One heavy job at a time, under 2 GB RAM. Commit as lumidren, small commits, no trailers. Push after each milestone.
