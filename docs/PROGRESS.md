# Progress

Exact state of the build. Read this first in every session. Update it in the same commit as the work.

Last updated: 2026-12-25

## Milestones

| # | Milestone | State |
|---|-----------|-------|
| 0 | README and architecture | done, pushed |
| 1 | Hardware language and simulator (`quarry`) | done, pushed |
| 2 | Processor (`menhir`, `iss`) | next |
| 3 | Proofs (`plumb`, `plumbcheck`) | not started |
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

## Next

Milestone 2, in this order:

1. `crates/iss`: instruction-level RV32IM + M/U + traps + PMP + tags model, written from the specification, no shared code with the pipeline. Its own tests first (directed per instruction).
2. `crates/menhir`: the SoC in `quarry`. Start with the core (fetch, decode, execute, memory, write-back, forwarding, stall), then CSRs and traps, then PMP, then tags, then peripherals one at a time (TIMER, UART0, WDT, OUT, GPIO, SPI0, RS485, SYSCTL).
3. A tiny assembler for tests (the real one is milestone 4; this one lives in the test support and only encodes instructions).
4. Lockstep runner: retire trace of the pipeline against the model, directed and random programs, at least 10 million instructions, failing seeds saved under `crates/menhir/tests/regress/`.
5. Build with tags off and report the gate and cycle cost.
6. If simulation speed is too low for 10 million instructions in reasonable time, add the Rust-generating back end to `quarry` (D-031).

Design notes already fixed for M2 (see architecture sections 5 to 9 and decisions D-004 to D-010):
memories are synchronous read; stores read the word (and tag) in execute and write the merged word in memory stage, so no byte enables are needed; a same-address store-then-load needs a bypass because memory reads see old data; sequential multiply and divide.

## Broken or blocked

Nothing.

## Known gaps, recorded honestly

- Escaped mutants in the quarry teeth tests are not yet classified as equivalent or missed. Do it with the solver in M3 (D-029).
- The emitted Verilog has never been read by an external tool.

## Pending by design

FPGA synthesis and clock speed, a physical board, KiCad ERC/DRC, the official RISC-V compliance suite. See architecture section 18.

## Commands

```
scripts/check.sh                 # everything, full sizes, rewrites results/ and doc numbers
scripts/check.sh --fast          # short, changes no files
py -3.12 scripts/checkdocs.py    # documents only
py -3.12 scripts/numbers.py      # copy results/ values into the doc number markers
cargo test --offline -j 2 -p quarry
cargo run --offline -j 2 -p quarry -- list
cargo run --offline -j 2 -p quarry -- emit uart_tx target/emit_demo
```

Rust builds always use `cargo --offline -j 2`.

## Machine rules (short form)

No installs. No Docker. One heavy job at a time, under 2 GB RAM. Commit as lumidren, small commits, no trailers. Push after each milestone.
