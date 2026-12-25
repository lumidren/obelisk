# OBELISK

**Every layer. No black boxes.**

An industrial controller (PLC) designed from the logic gates up.
Its own RISC-V processor. Its own compiler. Its own secure boot, kernel, control language, circuit board, and a water plant to run.
One repo. No vendor IP, no borrowed cores, no external crates.

> **Status: milestones 1 and 2 of 8 are built.** The hardware language works and the processor runs. Everything above them is still **planned**.
> This README describes the whole design. A row only changes when its tests pass and its evidence file exists.
> Hero board render: **planned** (milestone 7). It will be a path-traced render, labelled as a render. No photos exist because no board exists.

---

## The demo everything serves

A water plant runs live on the simulated OBELISK. A valve moves. You click it.
The microscope follows that one command down through every layer, using only data recorded from that run.

```
 PLANT        valve V-101 opens                       plant time, flow, level
   |
 CONTROL      the Structured Text line that decided   source file : line
   |
 MACHINE      the instruction that stored the value   pc, opcode, operands
   |
 PIPELINE     the clock cycle it passed each stage    cycle number, stage, hazards
   |
 GATES        the flip-flop that latched the bit      register, fan-in cone, HDL line
   |
 PIN          the package ball that changed level     FPGA pin, module pin
   |
 COPPER       the trace that carried it off the board net, segments, terminal
```

Nothing in that chain is scripted. Each hop is a lookup in an artifact the build or the run produced:
the source map, the retire trace, the waveform, the netlist, the pin map, the routed layout.
Status: **planned** (milestone 8). The trace model is specified in [docs/architecture.md](docs/architecture.md#15-trace-model).

---

## The layers

| # | Layer | Name | What it is | Status |
|---|-------|------|------------|--------|
| 1 | Hardware language | `quarry` | Rust library for registers, memories, modules and typed signals. One design source, three outputs: fast cycle simulation, gate-level netlist simulation, Verilog. Emitted Verilog is read back by its own parser and compared. <!--n:quarry.fuzz_designs-->3000<!--/n--> random designs, <!--n:quarry.fuzz_comparisons-->238513522<!--/n--> signal comparisons, <!--n:quarry.fuzz_mismatches-->0<!--/n--> mismatches. | **built** |
| 2 | Processor | `menhir` | RV32IM, five-stage pipeline, machine and user modes, traps, timer, PMP. Hardware memory tags: every word has an owner. UART, RS-485, SPI, GPIO, watchdog, safe output block. <!--n:menhir.soc_gates-->13255<!--/n--> gates, <!--n:menhir.soc_flip_flops-->1604<!--/n--> flip-flops. | **built** |
| 2 | Reference model | `iss` | Separate instruction-level model written from the RISC-V specification. Runs in lockstep with the pipeline: <!--n:menhir.lockstep_instructions-->10000635<!--/n--> instructions compared, <!--n:menhir.lockstep_mismatches-->0<!--/n--> mismatches. | **built** |
| 3 | Proofs | `plumb` | Own SAT solver with proof certificates. Separate small checker. Bounded model checking and induction on the real netlist. | planned |
| 4 | Compiler | `basalt` | Typed systems language, bounds checked, no undefined behaviour. Own compiler, assembler and linker to RV32IM. | planned |
| 4 | Control language | `st` | A practical subset of IEC 61131-3 Structured Text on the same backend, with a full source map. | planned |
| 5 | Secure boot | `plinth` | Boot ROM. LMS hash-based signatures (RFC 8554). Anti-rollback. A/B updates that survive power loss at any write. | planned |
| 5 | Kernel | `strata` | Separation kernel. Fixed time slots, isolated tasks, message passing, no dynamic memory. | planned |
| 6 | Plant | `cistern` | Water treatment simulation: tanks, pumps, valves, dosing, sensors. Driven over real Modbus RTU frames. Defensive test suite. | planned |
| 7 | Board | `OBELISK-1` | DIN-rail controller around a plug-in FPGA module. Schematic, layout, BOM and KiCad files from one design source. | planned |
| 8 | Microscope | `microscope` | Local web app. Plant, code, kernel timeline, pipeline, gates, board. One selected event across all views. | planned |

Each row gets one real number when it is built. Numbers are written by `scripts/numbers.py` from files in `results/`. No number in this README is typed by hand.

### Layer 1 in detail: `quarry`

A design is ordinary Rust that runs once. Every operator records the source line that called it.

```rust
let d = build("counter", || {
    let en = input("en", 1);
    let count = reg("count", 8, 0);
    count.when(en, *count + 1);
    output("count", *count);
});
```

- **Three outputs, no shared code below the IR.** The fast simulator evaluates words. The netlist is two-input gates, inverters, multiplexers and flip-flops: ripple adders, barrel shifters, borrow-chain comparators. The Verilog is one operator per `assign` with explicit widths.
- **Sizes are real.** The example 32-bit ALU lowers to <!--n:quarry.alu_gates-->1134<!--/n--> gates with a logic depth of <!--n:quarry.alu_depth-->77<!--/n-->. "Gates" always means gates of this netlist, not FPGA LUTs.
- **The round trip is checked.** The emitted Verilog is parsed back by a separate recursive-descent parser and simulated against the original. Every signal the file declares is compared in every cycle, not only the ports.
- **Source lines survive every step.** Waveforms, gates and the re-parsed Verilog all point at the Rust line that created the signal.
- **The checks have teeth.** <!--n:quarry.gate_mutants-->300<!--/n--> single-gate bugs were injected into the netlists: <!--n:quarry.gate_mutants_caught-->279<!--/n--> caught, <!--n:quarry.gate_mutants_escaped-->21<!--/n--> escaped. <!--n:quarry.verilog_mutants-->300<!--/n--> operator swaps were injected into the Verilog text: <!--n:quarry.verilog_mutants_caught-->291<!--/n--> caught, <!--n:quarry.verilog_mutants_escaped-->9<!--/n--> escaped. Some escapes are provably harmless (an OR swapped for an XOR in a carry chain whose inputs are never both 1). They are not yet separated from real misses. That needs the solver from milestone 3.
- **Limit.** The Verilog has only ever been read by this repo's own parser. No external simulator or synthesis tool has seen it.

Try it: `cargo run --offline -p quarry -- list` and `cargo run --offline -p quarry -- emit uart_tx out/`.

### Layer 2 in detail: `menhir` and `iss`

- **One commit point.** Stores, device accesses, CSR writes, traps and interrupts all take effect in the memory stage, which never stalls. Every side effect happens exactly once. The checks that gate a write sit in the same stage as the write.
- **Two implementations.** The pipeline is <!--n:menhir.soc_gates-->13255<!--/n--> gates of hardware description. The reference model is a few hundred lines of plain Rust written from the specification, sharing no code with it. They were compared instruction by instruction on <!--n:menhir.lockstep_programs-->3400<!--/n--> random programs: <!--n:menhir.lockstep_instructions-->10000635<!--/n--> instructions, <!--n:menhir.lockstep_traps-->486144<!--/n--> exceptions, <!--n:menhir.lockstep_interrupts-->82565<!--/n--> interrupts, <!--n:menhir.lockstep_user_instructions-->1281675<!--/n--> instructions in user mode, <!--n:menhir.lockstep_tag_faults-->327887<!--/n--> tag faults, <!--n:menhir.lockstep_access_faults-->50686<!--/n--> access faults. Mismatches: <!--n:menhir.lockstep_mismatches-->0<!--/n-->. The baseline build with protections compiled out was compared the same way on <!--n:menhir.lockstep_baseline_instructions-->402531<!--/n--> instructions.
- **The comparison is checked for coverage.** The first random campaign agreed everywhere and never raised a tag fault on fetch. The test now fails unless every exception the processor can raise has been compared.
- **Through all three back ends.** The whole SoC was run at gate level against the fast simulation (<!--n:menhir.soc_gate_sim_comparisons-->6490000<!--/n--> node comparisons while executing a user-mode program) and its <!--n:menhir.soc_verilog_lines-->4436<!--/n--> lines of Verilog were read back and simulated against the original (<!--n:menhir.soc_verilog_signals_compared-->2079<!--/n--> signals per cycle).
- **Devices are tested at the pins** by models that only see wire levels: a serial receiver and transmitter, an SPI slave. The watchdog test measures the timeout to the exact cycle and checks that a locked watchdog cannot be switched off or slowed.
- **Limits.** The random program generator, the pipeline and the model have one author. The official RISC-V compliance suite has not been run. No synthesis: clock speed is unknown. Deviations from the privileged specification are listed in [decisions.md](docs/decisions.md) under D-036.

---

## The signature feature: memory that knows its owner

Every 32-bit word of RAM carries a 4-bit owner tag. The processor holds the tag of the task that is running.
A user-mode access to a word owned by someone else traps **before any state changes**: no memory write, no register write, no device side effect.

- Tags live in the four spare bits of 36-bit block RAM words. No extra memory blocks.
- Only machine mode can change a tag. User mode cannot read, forge or copy one.
- Peripherals follow the same rule. Each device slot has an owner tag.
- **Cost, measured** by building the same source with tags switched off: <!--n:menhir.tags_gates-->137<!--/n--> gates (<!--n:menhir.tags_gates_percent-->1.0<!--/n-->% of the untagged design), <!--n:menhir.tags_flip_flops-->13<!--/n--> flip-flops, <!--n:menhir.tags_memory_bits-->131072<!--/n--> memory bits, and <!--n:menhir.tags_extra_cycles-->0<!--/n--> extra clock cycles. The check sits in the same pipeline stage as the access, so no instruction waits for it.
- `mstatus.MPRV` extends the rule to the kernel: when it copies data for a task, it can do so under that task's tag and cannot be tricked into touching a word the task does not own.

The exact rules are in [docs/architecture.md](docs/architecture.md#7-tag-rules).

---

## Claims and evidence

Every security claim has an ID. Each one must link to the test or proof behind it before its status leaves `planned`.
Strength is stated in one of five words and they are never mixed:

- **proven**: holds for all time, by induction on the netlist, certificate checked.
- **bounded(N)**: holds for the first N clock cycles from reset, certificate checked.
- **tested(n)**: held on n generated or directed cases. Not a proof.
- **measured**: an observed value on this simulator. Not a guarantee.
- **own-check**: checked only by a tool in this repo.

| ID | Claim | Target strength | Status | Evidence |
|----|-------|-----------------|--------|----------|
| C1 | User mode cannot write memory that PMP does not grant write access to | proven | planned | planned (M3) |
| C2 | A tag-violating access never commits: no RAM write, no register write, no device side effect | proven | planned | planned (M3) |
| C3 | User mode cannot change any memory tag, the owner register or a device owner tag | proven | planned | planned (M3) |
| C4 | After a watchdog timeout the outputs equal the safe state on the next clock edge and stay there until reset | proven | planned | planned (M3) |
| C5 | Once locked, the watchdog cannot be stopped, slowed or reloaded with a longer period before reset | proven | planned | planned (M3) |
| C6 | The pipeline executes RV32IM and the privileged subset exactly as the reference model does | tested | tested(<!--n:menhir.lockstep_instructions-->10000635<!--/n-->) | [random.rs](crates/menhir/tests/random.rs), [directed.rs](crates/menhir/tests/directed.rs), [menhir.json](results/menhir.json) |
| C7 | Fast simulation, gate netlist and re-parsed Verilog are the same design | tested | tested(<!--n:quarry.fuzz_designs-->3000<!--/n-->) | [backends.rs](crates/quarry/tests/backends.rs), [quarry.json](results/quarry.json) |
| C8 | Every UNSAT result used in a proof is accepted by the separate certificate checker | own-check | planned | planned (M3) |
| C9 | Compiled programs behave as the independent interpreter says; out-of-bounds access always traps | tested | planned | planned (M4) |
| C10 | The boot ROM runs only images with a valid LMS signature under the ROM public key | tested | planned | planned (M5) |
| C11 | An image older than the stored rollback counter is rejected | tested | planned | planned (M5) |
| C12 | An update interrupted by power loss at any flash write still boots a valid image | tested | planned | planned (M5) |
| C13 | A task cannot read or write another task's memory or devices | tested | planned | planned (M5) |
| C14 | A crashed or stuck non-control task does not delay the control task | measured | planned | planned (M5) |
| C15 | Malformed Modbus RTU frames are rejected and never reach control logic | tested | planned | planned (M6) |
| C16 | A stuck or implausible sensor drives the affected outputs to the safe state | tested | planned | planned (M6) |
| C17 | Random bit flips: outcome distribution is published, including silent corruption | measured | planned | planned (M6) |
| C18 | Every hop of the valve-to-copper trace is re-derived from recorded run data | tested | planned | planned (M8) |
| C19 | The board is 100% routed and clean in the repo's own checker | own-check | planned | planned (M7) |

Proofs get teeth-checked: deliberate bugs are injected into the design and the score of caught versus escaped is published. Status: **planned** (milestone 3).

---

## Results with and without protections

The defensive test suite runs twice: once on the real build, once on a baseline build with the protections compiled out.
Both tables are published, including the tests the protected build fails.
Status: **planned** (milestone 6). The suite only ever targets the simulation in this repo.

---

## Run it

```
scripts/check.sh          # verify everything this machine can verify
scripts/check.sh --fast   # the short version
scripts/demo.sh           # open the live microscope (planned, milestone 8)
```

Today `check.sh` verifies the documents (claim IDs, evidence links, number markers, wording rules), tests the hardware language and compares the processor with its reference model. The full run takes several minutes; `--fast` takes seconds.
It grows with every milestone.

Requirements: Rust (stable, host target only), Python 3.12, bash. Nothing else. No RISC-V toolchain, no Yosys, no Verilator, no KiCad.
That is the point: the tools are in the repo.

---

## Honest limits

- **Own tools checking own work.** The simulator, the solver, the checker and the board checker were all written here. That is weaker than independent verification. The mitigations are separation (a second implementation for each critical tool) and published escape rates. They reduce the risk. They do not remove it.
- **Pending, and impossible on this machine:** FPGA synthesis, timing closure and clock speed, a physical board, KiCad ERC/DRC, the official RISC-V compliance suite. Each stays marked pending until someone runs it.
- **Board: do not order yet.** That stays until KiCad has opened the generated files and passed ERC and DRC.
- **Not a product.** OBELISK is not certified for anything, has had no independent security review and is not ready for a real plant.
- **Threat model is finite.** Physical attacks, side channels, fault injection by glitching and a stolen signing key are out of scope. The list is in [docs/architecture.md](docs/architecture.md#16-threat-model).
- **Test keys only.** Every signing key in this repo is a marked test key.

---

## Map

| Path | Contents |
|------|----------|
| [docs/architecture.md](docs/architecture.md) | Layers, interfaces, memory map, instruction set, tag rules, threat model, claims |
| [docs/decisions.md](docs/decisions.md) | Every design decision, with the reason |
| [docs/PROGRESS.md](docs/PROGRESS.md) | Exact state: done, next, broken, commands |
| `crates/quarry` | The hardware language: IR, fast simulator, gate netlist, Verilog out and back, waveforms |
| `crates/menhir` | The processor and SoC: core, devices, pin models, lockstep and device tests |
| `crates/iss` | The reference model, written from the specification |
| `crates/rvasm` | The assembler |
| `crates/testprogs` | Directed and random test programs |
| `crates/kit` | Shared random numbers and JSON |
| `crates/` | One crate per layer; the rest are planned |
| `fw/` | Boot ROM, kernel and control programs in Basalt and Structured Text (planned) |
| `board/` | Board design source and generators (planned) |
| `web/` | Microscope front end, plain JavaScript (planned) |
| `results/` | Machine-written result files. The only source of README numbers |
| `scripts/` | `check.sh` and helpers |

Built by lumidren.
