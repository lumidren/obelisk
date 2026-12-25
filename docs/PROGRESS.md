# Progress

Exact state of the build. Read this first in every session. Update it in the same commit as the work.

Last updated: 2026-12-25

## Milestones

| # | Milestone | State |
|---|-----------|-------|
| 0 | README and architecture | done, pushed |
| 1 | Hardware language and simulator (`quarry`) | done, pushed |
| 2 | Processor (`menhir`, `iss`) | done, pushed |
| 3 | Proofs (`plumb`, `plumbcheck`) | done, pushed |
| 4 | Compiler (`basalt`, `st`) | next |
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

- **M3.**
  - `crates/plumbcheck`: LRAT checker, no dependencies.
  - `crates/plumb`: `solver.rs` (CDCL, LRAT proof with hints, conflict budget), `unroll.rs` (netlist over time, cone of influence, memory abstractions `Free` and `Word`, structural sharing), `mc.rs` (`Problem`, `bmc`, `prove` by k-induction, `Verdict`), `lib.rs` (`solve_checked`: nothing counts unchecked).
  - `crates/proofs`: `src/lib.rs` (the properties; `proofs::all()`), `tests/prove.rs` (proves them on the full-size SoC, writes `results/proofs.json`), `tests/mutation.rs` (mutation campaign through proofs and lockstep, writes `results/mutation.json` and `results/mutation_escaped.txt`).
  - Hardware hardened as a result (D-044, D-048).
  - Claims C1 to C5 and C20 are `proven`, C8 is `own-check`.

## Next

Milestone 4, in this order:

1. `crates/basalt`: lexer, parser, type checker for the systems language (fixed-width integers, bool, fixed arrays, structs, functions, `while`, `if`, declared memory-mapped registers; wrapping arithmetic; bounds checks that trap; no undefined behaviour).
2. A small IR, then RV32IM code generation using `rvasm::enc`. Keep it simple: stack slots for locals, registers for expression temporaries. Correctness before speed.
3. A linker step: sections at fixed addresses (ROM image, RAM image), entry stub, symbol table. `rvasm` already assembles and keeps a line map.
4. Source map: instruction address to source file, line, column, statement kind.
5. The Structured Text front end onto the same IR: `PROGRAM`, `VAR`, `BOOL`/`INT`/`DINT`/fixed-point `REAL`, `IF`, `CASE`, `FOR`, `WHILE`, `TON`, `TOF`, `R_TRIG`, `SR`, direct I/O addresses.
6. `ref/`: reference interpreters in Python with their own parsers (D-013).
7. A generator of random programs; compile, run on `iss` (fast), compare with the Python interpreter on thousands of programs. Run a sample on the pipeline too. Claim C9.

Notes for whoever continues:

- To run compiled code quickly use `iss::Machine` with an `Io` that implements a console and the HALT register. Standalone device models for the model do not exist yet; write them as needed (transaction level).
- The fast simulator runs the SoC at about 80 thousand cycles per second. The live demo and boot-time signature checks will want the Rust-generating back end (D-031).

## Broken or blocked

Nothing.

## Known gaps, recorded honestly

- Escaped mutants (quarry back-end tests and the SoC mutation campaign) are not classified as equivalent or missed. It needs a miter of two netlists in `plumb`; not built yet (D-029).
- Fetch consistency (the word decode sees is the word memory holds at that address) is tested, not proven. A proof needs the one-word abstraction on the fetch port plus the fact that tags do not change while user-mode instructions are in flight.
- C4's time bound is a hand argument on top of the proven `C4-countdown`.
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
cargo test --offline -j 2 -p plumb -p plumbcheck
cargo test --offline -j 2 -p proofs --test prove -- --nocapture            # the proofs, under a second
OBELISK_ONLY=C2 cargo test --offline -j 2 -p proofs --test prove -- --nocapture   # a subset
cargo test --offline -j 2 -p proofs --test mutation -- --nocapture         # mutation campaign, minutes
cargo test --offline -j 2 -p menhir --test directed -- --nocapture
OBELISK_FAST=1 cargo test --offline -j 2 -p menhir --test random -- --nocapture   # short campaign
cargo test --offline -j 2 -p menhir --test random -- --nocapture                  # 10 million instructions, about 5 minutes
cargo run --offline -j 2 -p quarry -- list
cargo run --offline -j 2 -p quarry -- emit uart_tx target/emit_demo
```

Rust builds always use `cargo --offline -j 2`.

## Machine rules (short form)

No installs. No Docker. One heavy job at a time, under 2 GB RAM. Commit as lumidren, small commits, no trailers. Push after each milestone.
