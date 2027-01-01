# Progress

Exact state of the build. Read this first in every session. Update it in the same commit as the work.

Last updated: 2027-01-01

## Milestones

| # | Milestone | State |
|---|-----------|-------|
| 0 | README and architecture | done, pushed |
| 1 | Hardware language and simulator (`quarry`) | done, pushed |
| 2 | Processor (`menhir`, `iss`) | done, pushed |
| 3 | Proofs (`plumb`, `plumbcheck`) | done, pushed |
| 4 | Compiler (`basalt`, `st`) | done, pushed |
| 5 | Secure boot and kernel (`plinth`, `strata`) | done, pushed |
| 6 | Plant and safety tests (`cistern`) | done except the Modbus RTU link (claim C15), which waits for the specification |
| 7 | Board (`OBELISK-1`) | not started |
| 8 | Microscope | built from the plant to the pin; the copper hop waits for milestone 7 |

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

- **M4.**
  - `crates/basalt`: `parse.rs` (lexer, parser), `ast.rs`, `check.rs` (type checker to a typed tree), `gen.rs` (RV32IM assembly, bounds and divide checks, source positions per line), `lib.rs` (`compile`: entry stub, globals laid out in RAM with a data image copied at start, source map `addr -> line, col`).
  - `ref/basalt_ref.py`: the independent interpreter (own tokenizer and parser) and the random program generator. `python3 ref/basalt_ref.py run FILE`, `... gen SEED COUNT OUT`.
  - Tests: `crates/basalt/tests/run.rs` (semantics on the reference model, SHA-256 of "abc" against FIPS 180-4, compile errors, source map), `tests/differential.rs` (4000 generated programs against the Python interpreter, plus a teeth check). Numbers in `results/basalt.json`.
  - Language rules are the doc comment at the top of `check.rs`. `trace(x)` writes to device address `0x1000_0014`; `halt(code)` and a failed run-time check write the HALT register (`kind << 12 | line`).

  - `crates/basalt/src/st.rs`: Structured Text front end (`lower`), `basalt::compile_st(src, dt_ms, scans, opt)` with a test runtime that traces `__out[0]` and `__out[1]` after each scan.
  - `ref/st_ref.py`: independent Structured Text interpreter and generator. `crates/basalt/tests/st_differential.rs` compares the whole state after every scan and checks that wrong translations are noticed. Numbers in `results/st.json`.
  - `Options.level` (`Plain`, `Task`, `Machine`) unlocks `ecall`, CSRs, raw memory and `extern fn`; `Options.asm` holds the assembly bodies. Table in the header of `check.rs`.

- **M5.**
  - `crates/flint`: compiled simulator. `flint::soc(&cfg, rom)` returns the usual `Soc`; use `step()` and `last_out(port)`. Only the default configuration and its baseline.
  - `fw/plinth.bas` (boot ROM, formats in its header), `fw/sha256.bas`, `fw/strata.bas` and `fw/strata.s` (kernel), `fw/task.bas` (kernel calls for tasks).
  - `crates/lms`: host signer and verifier, RFC vectors in `tests/rfc8554.txt`.
  - `crates/firmware`: `System` describes tasks, slots, devices and channels; `build` makes the image; `boot.rs` makes the ROM, signs images, lays out flash and plays the host in an update. Tests: `kernel.rs`, `boot.rs`.
  - `crates/menhir/src/flash.rs`: flash chip with power cuts, by byte or on wires. `crates/rig`: SoC plus flash plus console on the pins.
  - Claims C10 to C14.

- **M6, without Modbus.**
  - `crates/cistern`: plant physics with water and chlorine balances, transmitters with faults. `tests/plant.rs`.
  - `fw/water.st`: the control program. `crates/cistern/tests/control.rs` runs it on the reference model, connected directly to the plant, and measures 19 sensor faults with and without its plausibility checks (`results/sensors.json`).
  - Not noticed by the control program, and to be published as such: a level drifting by 0.1 mm/s, a stuck chlorine meter, a chlorine meter that reads 0.3 mg/l low.
  - `crates/firmware/src/product.rs`: the plant firmware (`fw/water.st` in `fw/control.bas`, diagnostics in `fw/diag.bas`) and its baseline. `boot::rom_without_checks` is the baseline ROM.
  - `crates/rig/src/works.rs`: controller plus plant. Tests: `works.rs` (whole stack), `defence.rs` (13 cases, both builds; `OBELISK_CASE=word` runs a subset and publishes nothing), `bitflips.rs`.
  - `scripts/tables.py` renders the README tables from `results/`, `scripts/figures.py` the figures, `scripts/size.py` counts lines and outside packages into `results/size.json`.

- **M8, without the board.**
  - `crates/microscope`: `machine.rs` (address to program, line, variable), `live.rs` (run, events, a checkpoint per frame, troubles), `trace.rs` (replay, dataflow, pipeline, gate cone), `server.rs`. Page in `web/`, compiled in. `tests/trace.rs` checks every hop and writes one whole command to `results/journey.json`, which the README's journey picture is drawn from.
  - `crates/rvasm/src/dis.rs`: disassembler.
  - Looked at in Chromium at 1440 and 390 pixels: no console errors.

## Next

### Milestone 6: what is missing

- Modbus RTU over the RS-485 pins: a comm task as master, stations in the plant, malformed frames in the defensive suite, claim C15.

### Milestone 7: board

- DIN-rail controller around a plug-in or castellated FPGA module, picked from its datasheet (needs 36-bit block RAM).
- 24 V input with protection, isolated digital I/O, 4-20 mA inputs, isolated RS-485, hardware watchdog and safe-state relay, key switch, LEDs.
- Schematic, layout, BOM and KiCad files from one source. Fully routed and clean in the repo's checker. Path-traced renders: front, back, hero, close-ups, exploded.

### Milestone 8: what is missing

- The copper hop: net, module pin and segments of the selected output, from the board's layout. Claim C18 stays planned until then.

### Notes for the next step

- Time scale: the compiled simulator does 3 to 5 million cycles per second on this laptop (`results/speed.json` has the last measurement), so 10 MHz plant time runs at a third to a half of real time.
- The baseline build needs a ROM without the signature check as well as `tags: false, pmp: false, bounds_checks: false`.
- Modbus RTU needs the official documents (serial line guide V1.02, application protocol V1.1b3). modbus.org refuses automated downloads, so they have to be downloaded by hand. No frame code is written until then.

## Broken or blocked

- Modbus RTU: waiting for the specification, see the notes above.
- Board (milestone 7): one document is missing, the reference manual of the FPGA module (Digilent Cmod A7). digilent.com refuses automated downloads. Needed from it: power pins, row spacing and outline, block RAM of the 35T version.
  - The FPGA pin behind each module pin is known from Digilent's own constraint file, https://github.com/Digilent/digilent-xdc, `Cmod-A7-Master.xdc`. It has no entries for module pins 24 and 25.
  - The other parts can come from the catalogues of the two earlier board projects, which record the datasheet and what was compared: 24 V input (fuse 0451001, SMBJ33A, SS16, R-78HB5.0-0.5, AP2114H-3.3), isolated RS-485 (ADM2587E, SM712), optocouplers (LTV-817S), converter (MCP3208), relay (G5V-2-H1), key switch (SK12BG13), terminals (MSTBA), drivers (MMBTA06).
  - Idea for the external watchdog without a new part: couple the heartbeat pin through a capacitor into a rectifier (BAV99) that holds the relay driver. A steady level of either kind lets the relay drop.
- The RFC 8554 errata page (errata.rfc-editor.org) was not reachable. All test vectors verify.

## Review of 2027-01-01

A second pass over milestones 4 to 8, by reading and by running. Two sessions worked on it at the same time and pushed to the same branch; the other one fixed the version floor (D-084) and made the sensor test assert (D-085). Fetch before every push. Fixed here:

- The control task could reach the flash over the shared SPI bus, and three documents said it could not. Now a hardware lock set by the ROM, proven (`C21-lock`), with an attack case (D-086).
- An event in the live demo could only be followed for about six seconds (D-087).
- The comparison build's page showed the protected control program, and one line of the page was decided by the build flag instead of by the run (D-091).
- `old_images_refused` was a typed number; it is counted now. The boot cases of the defensive suite now fail if the ROM neither starts an image nor halts, and if the power cut did not happen.
- `kit::write_results` merges under a lock.
- After the merge the full check ran once in full: all passed. It showed that the flash attack had become half an attack. Both copies of the control block are valid now, the ROM repairs one from the other, and the attack erased only the first because it never waited for the flash. It waits now, and the case fails if the attack does only half of its work.

Found and left, see the gaps below.

## Known gaps, recorded honestly

- The words after "held" in the defence table name the expected mechanism. Several cases assert only the outcome (running flag, pins, boot result), not the mechanism: the kernel's fault counter is not read, "valve closed" is not checked. The README says so under the table.
- The RFC 8554 vector is verified by the ROM's verifier code on the reference model with the message hashing replaced, not by the unmodified ROM on the pipeline.
- `least_slack_cycles` comes from separate five-frame runs, not from the jitter runs it is printed beside.
- The version floor's control block is hashed, not signed: someone who can write the flash chip itself can lower it. Physical access is out of scope; the flash lock covers software.
- The microscope server starts a thread per connection without a limit and a panic in the replay would poison its lock. It listens on loopback only.
- Some test loops have no cycle limit and would hang instead of failing (`defence.rs` stuck-sensor case, `kernel.rs`, `boot.rs`, `control.rs`).
- The trace's "roots" can be incomplete: conditions of `IF` are not followed.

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
python3 scripts/checkdocs.py    # documents only
python3 scripts/numbers.py      # copy results/ values into the doc number markers
python3 scripts/size.py         # count lines and outside packages into results/size.json
python3 scripts/figures.py      # redraw docs/img from results/
cargo test --offline -j 2 -p quarry
cargo test --offline -j 2 -p iss
cargo test --offline -j 2 -p plumb -p plumbcheck
cargo test --offline -j 2 -p basalt -- --nocapture                        # compiler tests and the 4000-program differential run
python3 ref/basalt_ref.py gen 1 5 target/five.jsonl                       # five random Basalt programs with expected behaviour
python3 ref/st_ref.py gen 1 5 target/five_st.jsonl                         # five random Structured Text programs
cargo test --offline -j 2 -p proofs --test prove -- --nocapture            # the proofs, under a second
OBELISK_ONLY=C2 cargo test --offline -j 2 -p proofs --test prove -- --nocapture   # a subset
cargo test --offline -j 2 -p proofs --test mutation -- --nocapture         # mutation campaign, minutes
cargo test --offline -j 2 -p firmware --test kernel -- --nocapture         # the kernel beside hostile tasks
cargo test --offline -j 2 -p firmware --test boot -- --nocapture           # boot ROM; about two minutes on four cores
cargo test --offline -j 2 -p rig -- --nocapture                            # whole chain, plant, defensive suite, bit flips; about seven minutes
cargo test --offline -j 2 -p microscope -- --nocapture                     # every hop of the trace
scripts/demo.sh                                                            # the live demo
OBELISK_CASE=flash cargo test --offline -j 2 -p rig --test defence -- --nocapture   # one case of the defensive suite
cargo test --offline -j 2 -p menhir --test directed -- --nocapture
OBELISK_FAST=1 cargo test --offline -j 2 -p menhir --test random -- --nocapture   # short campaign
cargo test --offline -j 2 -p menhir --test random -- --nocapture                  # 10 million instructions, about 5 minutes
cargo run --offline -j 2 -p quarry -- list
cargo run --offline -j 2 -p quarry -- emit uart_tx target/emit_demo
```

Rust builds always use `cargo --offline -j 2`. On Windows use `py -3.12` for `python3`.

## Machine rules (short form)

No installs. No Docker. One heavy job at a time, under 2 GB RAM. Commit only as lumidren with the existing git identity: small commits, one short plain subject, no body, no trailers, no other names. Push after each step that passes.
