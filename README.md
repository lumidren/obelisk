<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/hero-dark.svg">
  <img alt="OBELISK. Every layer, no black boxes. One valve command on its way through seven layers: plant, control program, kernel, processor, gates, pin and copper. The copper layer is not built yet." src="docs/img/hero-light.svg" width="100%">
</picture>

The kind of computer that runs pumps and valves in a factory (a PLC), with everything in it made here: hardware language, RISC-V processor, proofs, compiler, secure boot, kernel, control language.
**No borrowed cores. No external crates.** Everything runs in simulation; there is no physical board.

## Click a valve. Follow it to the pin.

![Recording of the live demo: a valve command is followed from the plant through the control program, the pipeline and the gates; then a task tries to drive the outputs and the memory tag check stops it](docs/img/microscope.gif)

*The live demo, recorded in real time from a simulated run.* Start it yourself: `scripts/demo.sh`

<details>
<summary><b>How the trace works</b></summary>

- **Pick anything that moved.** The frame it moved in is run again from a checkpoint with every instruction recorded. A digest of the replay must equal the digest of the live run, or nothing is shown.
- **Every hop was checked** on <!--n:microscope.events_traced-->66<!--/n--> output changes: the statement assigns that output, the store carries that bit, the pipeline holds that instruction in that cycle, the flip-flop is about to take that value, the pin changes in the next cycle. Failures: <!--n:microscope.events_failed-->0<!--/n-->.
- **Step a cycle, forward or back.** Pipeline, gates and pin follow.
- **Cause trouble.** A task that writes where it should not, a stuck sensor, a stolen timer. You see the gate-level check that says no. Then restart with the protections compiled out and watch the same thing succeed.

</details>

## Attack it

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/defence-dark.svg">
  <img alt="Twelve attacks and faults. The protected build holds all of them. With the protections compiled out most succeed. The full table is in the fold-out below." src="docs/img/defence-light.svg" width="100%">
</picture>

<details>
<summary><b>The same as text, and what is missing</b></summary>

The defensive suite runs twice: once on the real build, once on a baseline build with the protections compiled out: no tags, no PMP, no safe-state logic, no bounds checks, no signature or version check, no plausibility checks.
It only ever targets the simulation in this repo. Everything below is simulated.

<!--t:defence-->
| What was tried | Protected build | Baseline without protections |
|---|---|---|
| Image from somebody without the key | held: refused, safe state | FAILED: somebody else's program controls the plant |
| Genuine but withdrawn old image | held: refused, safe state | FAILED: a withdrawn version runs again |
| Update from somebody without the key | held: refused, old image runs on | FAILED: somebody else's program installed |
| Power cut in the middle of an update | held: old image starts | held: old image starts |
| Task writes the control program's memory | held: stopped, plant runs on | FAILED: control program's memory overwritten |
| Task drives the outputs itself | held: stopped, outputs untouched | FAILED: valve and pumps driven past the control program |
| Task switches off the timer that ends its slot | held: stopped, plant runs on | FAILED: control program never runs again, outputs frozen at 0x09 |
| Task never gives the processor back | held: control task 0 cycles late at worst | held: control task 0 cycles late at worst |
| Control task writes past an array | held: caught at the first bad index, safe state | FAILED: memory behind the array overwritten, runs on |
| Control task hangs with the pumps on | held: watchdog, safe state | FAILED: outputs frozen at 0x09, pumps run on |
| Level transmitter: broken wire | held: alarm, pump off | FAILED: clear well overflows |
| Level transmitter: stuck | held: alarm after 16 s, valve closed | FAILED: raw tank overflows after 765 s |
<!--/t-->

Where the baseline holds too, something that cannot be switched off did the work: two image slots, and time slots that end by the clock. Malformed Modbus frames are missing: the bus is not built yet.

</details>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/bitflips-dark.svg">
  <img alt="Bars showing what random bit flips did on both builds: no effect, caught, or unnoticed. The numbers are in the fold-out below." src="docs/img/bitflips-light.svg" width="100%">
</picture>

<details>
<summary><b>All outcomes of the bit flips</b></summary>

**Random bit flips.** One bit of memory in use, or of a register, is flipped at a random moment while the plant runs. <!--n:bitflips.flips_each-->600<!--/n--> flips per row, watched for eight frames.

<!--t:bitflips-->
| Build and place | No effect seen | Task restarted | Safe state | Alarm | Frozen, unnoticed | Wrong output, unnoticed |
|---|---|---|---|---|---|---|
| Protected, memory | 385 | 12 | 186 | 6 | 1 | 10 |
| Protected, registers | 504 | 12 | 79 | 0 | 0 | 5 |
| Baseline, memory | 438 | 4 | 0 | 1 | 139 | 18 |
| Baseline, registers | 566 | 0 | 0 | 0 | 34 | 0 |
<!--/t-->

The last two columns are the dangerous ones. The memory has no parity or error correction, so some flips do end in a wrong output that nobody notices. Most of the difference between the builds is the watchdog and the halt logic: on the baseline a crashed control program leaves the pumps running.

</details>

<details>
<summary><b>Sensors that lie, and the four faults nobody notices</b></summary>

**Lying sensors.** The control program compares each level with what the flow meters say went in and out. The worst rows come first.

<!--t:sensors-->
| Fault | Alarm after | Harm with checks | Harm without checks |
|---|---|---|---|
| LT-101 drifts down 0.1 mm/s | **missed** | none | none |
| LT-201 drifts down 0.1 mm/s | **missed** | none | none |
| AT-201 stuck | **missed** | none | none |
| AT-201 reads 0.3 mg/l low | **missed** | chlorine up to 0.64 mg/l | chlorine up to 0.64 mg/l |
| LT-101 wire broken | 0 s | none | 38.99 m³ spilled |
| LT-101 short circuit | 0 s | none | pump dry for 4819 s |
| LT-101 stuck | 423 s | none | pump dry for 4819 s |
| LT-101 reads 0.5 m low | 43 s | none | none |
| LT-101 reads 0.5 m high | 43 s | none | none |
| LT-101 drifts down 1 mm/s | 103 s | none | 27.62 m³ spilled |
| LT-201 wire broken | 0 s | none | 32.83 m³ spilled |
| LT-201 short circuit | 0 s | none | pump dry for 4174 s |
| LT-201 stuck | 103 s | none | 21.07 m³ spilled, pump dry for 3907 s |
| LT-201 reads 0.5 m low | 43 s | none | none |
| LT-201 reads 0.5 m high | 43 s | none | none |
| LT-201 drifts down 1 mm/s | 103 s | none | 23.95 m³ spilled |
| FT-101 stuck | 884 s | none | none |
| FT-100 wire broken | 0 s | none | none |
| AT-201 wire broken | 0 s | none | chlorine up to 1.35 mg/l |
<!--/t-->

A level that drifts slowly, and a chlorine meter that sticks or reads low, go unnoticed. There is only one chlorine meter, so nothing contradicts it.

</details>

## Cut the power

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/power-dark.svg">
  <img alt="One dot for each power cut during an update. Every controller started again." src="docs/img/power-light.svg" width="100%">
</picture>

## Give it a bad neighbour

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/timing-dark.svg">
  <img alt="The control task starts at the same cycle of every frame beside a well behaved task, an endless loop, a crashing task and endless kernel calls." src="docs/img/timing-light.svg" width="100%">
</picture>

## Memory that knows its owner

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/tag-dark.svg">
  <img alt="Each 32-bit word has a 4-bit owner tag. A task that owns tag 2 can write its own word and is stopped at a word with tag 1." src="docs/img/tag-light.svg" width="100%">
</picture>

<details>
<summary><b>The rule in detail, and what it costs</b></summary>

Every 32-bit word of RAM carries a 4-bit owner tag. The processor holds the tag of the task that is running.
A user-mode access to a word owned by someone else traps **before any state changes**: no memory write, no register write, no device side effect.

- Tags live in the four spare bits of 36-bit block RAM words. No extra memory blocks.
- Only machine mode can change a tag. User mode cannot read, forge or copy one.
- Peripherals follow the same rule. Each device slot has an owner tag.
- **Cost, measured** by building the same source with tags switched off: <!--n:menhir.tags_gates-->138<!--/n--> gates (<!--n:menhir.tags_gates_percent-->1.0<!--/n-->% of the untagged design), <!--n:menhir.tags_flip_flops-->13<!--/n--> flip-flops, <!--n:menhir.tags_memory_bits-->131072<!--/n--> memory bits, and <!--n:menhir.tags_extra_cycles-->0<!--/n--> extra clock cycles. The check sits in the same pipeline stage as the access, so no instruction waits for it.
- `mstatus.MPRV` extends the rule to the kernel: when it copies data for a task, it can do so under that task's tag and cannot be tricked into touching a word the task does not own.

The exact rules are in [docs/architecture.md](docs/architecture.md#7-tag-rules).

</details>

## What is built

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/status-dark.svg">
  <img alt="Eight milestones. Five are finished, the plant lacks its Modbus link, the board is next, the live demo works down to the pin." src="docs/img/status-light.svg" width="100%">
</picture>

<details>
<summary><b>Every layer in one line</b></summary>

| # | Layer | Name | What it is | Status |
|---|-------|------|------------|--------|
| 1 | Hardware language | `quarry`, `flint` | Rust library for registers, memories, modules and typed signals. One design source, three outputs: fast cycle simulation, gate-level netlist simulation, Verilog. Emitted Verilog is read back by its own parser and compared. <!--n:quarry.fuzz_designs-->3000<!--/n--> random designs, <!--n:quarry.fuzz_comparisons-->238513522<!--/n--> signal comparisons, <!--n:quarry.fuzz_mismatches-->0<!--/n--> mismatches. | **built** |
| 2 | Processor | `menhir` | RV32IM, five-stage pipeline, machine and user modes, traps, timer, PMP. Hardware memory tags: every word has an owner. UART, RS-485, SPI, GPIO, watchdog, safe output block. <!--n:menhir.soc_gates-->13291<!--/n--> gates, <!--n:menhir.soc_flip_flops-->1604<!--/n--> flip-flops. | **built** |
| 2 | Reference model | `iss` | Separate instruction-level model written from the RISC-V specification. Runs in lockstep with the pipeline: <!--n:menhir.lockstep_instructions-->10000635<!--/n--> instructions compared, <!--n:menhir.lockstep_mismatches-->0<!--/n--> mismatches. | **built** |
| 3 | Proofs | `plumb` | Own SAT solver that writes LRAT proofs. Separate small checker. Bounded model checking and induction on the real netlist. <!--n:proofs.properties_proven-->18<!--/n--> properties proven for all time, <!--n:proofs.unsat_results_checked-->22<!--/n--> proofs checked. | **built** |
| 4 | Compiler | `basalt` | Typed systems language, bounds checked, no undefined behaviour. Own compiler and assembler to RV32IM. <!--n:basalt.diff_programs-->4000<!--/n--> generated programs agree with an independent interpreter. | **built** |
| 4 | Control language | `st` | A practical subset of IEC 61131-3 Structured Text on the same back end, with a full source map. <!--n:st.diff_programs-->4000<!--/n--> generated control programs match an independent interpreter after every scan. | **built** |
| 5 | Secure boot | `plinth` | Boot ROM. LMS hash-based signatures (RFC 8554). Anti-rollback. A/B updates: power cut at every flash write, <!--n:plinth.power_cuts-->294<!--/n--> times, <!--n:plinth.power_cuts_no_image-->0<!--/n--> controllers left without an image. | **built** |
| 5 | Kernel | `strata` | Separation kernel. Fixed time slots, isolated tasks, message passing, no dynamic memory. Worst measured control-loop jitter beside hostile tasks: <!--n:strata.jitter_worst_cycles-->0<!--/n--> cycles. | **built** |
| 6 | Plant | `cistern`, `rig` | Water treatment simulation: tanks, pumps, valves, dosing, sensors, run by the real firmware through the pins. Defensive suite: protected build holds <!--n:defence.protected_held-->12<!--/n--> of <!--n:defence.cases-->12<!--/n--> cases, baseline <!--n:defence.baseline_held-->2<!--/n-->. | **built**; Modbus RTU link planned |
| 7 | Board | `OBELISK-1` | DIN-rail controller around a plug-in FPGA module. Schematic, layout, BOM and KiCad files from one design source. | planned |
| 8 | Microscope | `microscope` | Local web app from a Rust server, plain JavaScript. Plant, code, kernel timeline, pipeline, gates, pin. One selected event across all views. | **built** to the pin; board view planned |

Each row gets one real number when it is built. Numbers are written by `scripts/numbers.py` from files in `results/`. No number in this README is typed by hand.

</details>

<details>
<summary><b>Hardware language: one design, four ways to run it</b></summary>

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
- **The checks have teeth.** <!--n:quarry.gate_mutants-->300<!--/n--> single-gate bugs were injected into the netlists: <!--n:quarry.gate_mutants_caught-->279<!--/n--> caught, <!--n:quarry.gate_mutants_escaped-->21<!--/n--> escaped. <!--n:quarry.verilog_mutants-->300<!--/n--> operator swaps were injected into the Verilog text: <!--n:quarry.verilog_mutants_caught-->291<!--/n--> caught, <!--n:quarry.verilog_mutants_escaped-->9<!--/n--> escaped. Some escapes are provably harmless (an OR swapped for an XOR in a carry chain whose inputs are never both 1). They are not yet separated from real misses: that needs an equivalence check of two netlists, which the prover does not do yet.
- **A fourth reading for speed.** `flint` turns the same design into Rust source at build time and compiles it. The whole SoC then runs at about <!--n:speed.compiled_cycles_per_second-->4500000<!--/n--> clock cycles per second, against <!--n:speed.interpreted_cycles_per_second-->190000<!--/n--> interpreted. Both were compared on <!--n:flint.outputs_compared-->44550000<!--/n--> output values: <!--n:flint.mismatches-->0<!--/n--> mismatches. The speed depends on the machine.
- **Limit.** The Verilog has only ever been read by this repo's own parser. No external simulator or synthesis tool has seen it.

Try it: `cargo run --offline -p quarry -- list` and `cargo run --offline -p quarry -- emit uart_tx out/`.

</details>

<details>
<summary><b>Processor: ten million instructions against a second model</b></summary>

- **One commit point.** Stores, device accesses, CSR writes, traps and interrupts all take effect in the memory stage, which never stalls. Every side effect happens exactly once. The checks that gate a write sit in the same stage as the write.
- **Two implementations.** The pipeline is <!--n:menhir.soc_gates-->13291<!--/n--> gates of hardware description. The reference model is a few hundred lines of plain Rust written from the specification, sharing no code with it. They were compared instruction by instruction on <!--n:menhir.lockstep_programs-->3400<!--/n--> random programs: <!--n:menhir.lockstep_instructions-->10000635<!--/n--> instructions, <!--n:menhir.lockstep_traps-->486144<!--/n--> exceptions, <!--n:menhir.lockstep_interrupts-->82565<!--/n--> interrupts, <!--n:menhir.lockstep_user_instructions-->1281675<!--/n--> instructions in user mode, <!--n:menhir.lockstep_tag_faults-->327887<!--/n--> tag faults, <!--n:menhir.lockstep_access_faults-->50686<!--/n--> access faults. Mismatches: <!--n:menhir.lockstep_mismatches-->0<!--/n-->. The baseline build with protections compiled out was compared the same way on <!--n:menhir.lockstep_baseline_instructions-->402531<!--/n--> instructions.
- **The comparison is checked for coverage.** The first random campaign agreed everywhere and never raised a tag fault on fetch. The test now fails unless every exception the processor can raise has been compared.
- **Through all three back ends.** The whole SoC was run at gate level against the fast simulation (<!--n:menhir.soc_gate_sim_comparisons-->6510000<!--/n--> node comparisons while executing a user-mode program) and its <!--n:menhir.soc_verilog_lines-->4452<!--/n--> lines of Verilog were read back and simulated against the original (<!--n:menhir.soc_verilog_signals_compared-->2087<!--/n--> signals per cycle).
- **Devices are tested at the pins** by models that only see wire levels: a serial receiver and transmitter, an SPI slave. The watchdog test measures the timeout to the exact cycle and checks that a locked watchdog cannot be switched off or slowed.
- **Limits.** The random program generator, the pipeline and the model have one author. The official RISC-V compliance suite has not been run. No synthesis: clock speed is unknown. Deviations from the privileged specification are listed in [decisions.md](docs/decisions.md) under D-036.

</details>

<details>
<summary><b>Proofs: every property, and what they do not cover</b></summary>

- **A solver that must show its work.** `plumb` is a CDCL SAT solver. Every time it says "unsatisfiable" it writes an LRAT proof: each derived clause with the IDs of the clauses it follows from. `plumbcheck` is a separate crate with no dependencies that replays those steps by unit propagation and nothing else. An UNSAT answer does not count until the checker accepts it. The checker caught a real solver bug on its first day (mis-numbered proof steps).
- **Proofs are on the real netlist**, at full size: <!--n:proofs.properties_proven-->18<!--/n--> of <!--n:proofs.properties-->18<!--/n--> properties proven, <!--n:proofs.unsat_results_checked-->22<!--/n--> UNSAT results, every one with a checked proof (<!--n:proofs.proof_lemmas-->5482<!--/n--> derived clauses).
- **The rules are stated twice.** The tag rule and the PMP rule are written out again in `crates/proofs`, from the architecture document, at the interfaces: the RAM as a store of words, the registers that define privilege, the bus strobes, the pins. A property never just repeats the design's own "allowed" signal.
- **All of RAM at once.** Memory is modelled by one word `W` at an arbitrary address. Whatever is proven about `W` holds for every word.
- **Proving changed the hardware.** The first run failed on states where pipeline control bits were inconsistent (a register marked both load and store, a CSR write in the pipeline while in user mode). Such states are unreachable. The design was hardened anyway so that the protections hold from **any** state: privilege is re-checked at the commit point, a store is always judged as a store, and the address that is checked is by construction the address that is written. Thinking about C3 also showed that an owner register left at 0 would have handed a task the kernel's words; tags 0 and 15 can now never be owned.

| Property | Statement | Result |
|----------|-----------|--------|
| `C1-store` | The RAM write enable is high only if PMP grants write access to the address on the port | <!--n:proofs.C1_store_verdict-->proven (induction depth 0)<!--/n--> |
| `C1-load` | A load commits only if PMP grants read access to its address | <!--n:proofs.C1_load_verdict-->proven (induction depth 0)<!--/n--> |
| `C1-fetch` | Decode marks an instruction as faulting unless its address is mapped and PMP grants execute | <!--n:proofs.C1_fetch_verdict-->proven (induction depth 0)<!--/n--> |
| `C2-store` | A RAM word changes only if the writer has machine privilege or owns the word | <!--n:proofs.C2_store_verdict-->proven (induction depth 1)<!--/n--> |
| `C2-load` | A load from RAM commits only if the tag rule allows the read | <!--n:proofs.C2_load_verdict-->proven (induction depth 1)<!--/n--> |
| `C2-fetch` | In user mode, decode marks an instruction as faulting unless the tag of its word is owned or shared | <!--n:proofs.C2_fetch_verdict-->proven (induction depth 0)<!--/n--> |
| `C2-carry` | A fault found in decode stays with its instruction and traps at the commit point | <!--n:proofs.C2_carry_verdict-->proven (induction depth 0)<!--/n--> |
| `C2-device` | A device read or write strobe is raised only if the tag rule allows it | <!--n:proofs.C2_device_verdict-->proven (induction depth 0)<!--/n--> |
| `C2-trap` | A trapping instruction writes no register or memory and strobes no device | <!--n:proofs.C2_trap_verdict-->proven (induction depth 0)<!--/n--> |
| `C3-tag` | A tag changes only by a machine-privilege store with RETAG set, and then to the store tag | <!--n:proofs.C3_tag_verdict-->proven (induction depth 1)<!--/n--> |
| `C3-registers` | The owner register, PMP registers, device tags and trap vector change only in machine mode | <!--n:proofs.C3_registers_verdict-->proven (induction depth 0)<!--/n--> |
| `C4-pins` | While the watchdog is expired or the system halted, the output pins equal the safe word | <!--n:proofs.C4_pins_verdict-->proven (induction depth 0)<!--/n--> |
| `C4-sticky` | Expiry and halt never clear; a locked safe word never changes | <!--n:proofs.C4_sticky_verdict-->proven (induction depth 0)<!--/n--> |
| `C4-countdown` | A running watchdog that is not kicked counts down by one per cycle and expires at zero | <!--n:proofs.C4_countdown_verdict-->proven (induction depth 0)<!--/n--> |
| `C5-locked` | Once locked: lock, enable and period never change; the count only falls or reloads the period | <!--n:proofs.C5_locked_verdict-->proven (induction depth 0)<!--/n--> |
| `C20-privilege` | Privilege rises only by a trap, and a trap continues at the handler address in machine mode | <!--n:proofs.C20_privilege_verdict-->proven (induction depth 0)<!--/n--> |
| `T-mcycle` | The cycle counter, which is also the timer, increases by one every cycle | <!--n:proofs.T_mcycle_verdict-->proven (induction depth 0)<!--/n--> |
| `INV-control` | Lemma: no pipeline stage holds an instruction marked as both load and store | <!--n:proofs.INV_control_verdict-->proven (induction depth 1)<!--/n--> |

"Proven" means: holds in every state reachable from reset, for all time, by induction. Most of these hold from any state at all (depth 0).

**Teeth.** Bugs were injected into the design one node at a time and each mutant was put through the proofs and through lockstep.

| Where the bug was injected | Mutants | Caught by proofs | Caught by lockstep | Caught by either | Escaped |
|----------------------------|---------|------------------|--------------------|------------------|---------|
| Logic that decides what may commit | <!--n:mutation.security_mutants-->80<!--/n--> | <!--n:mutation.security_caught_by_proofs-->45<!--/n--> | <!--n:mutation.security_caught_by_lockstep-->50<!--/n--> | <!--n:mutation.security_caught-->72<!--/n--> | <!--n:mutation.security_escaped-->8<!--/n--> |
| Anywhere in the core | <!--n:mutation.core_mutants-->80<!--/n--> | <!--n:mutation.core_caught_by_proofs-->30<!--/n--> | <!--n:mutation.core_caught_by_lockstep-->56<!--/n--> | <!--n:mutation.core_caught-->68<!--/n--> | <!--n:mutation.core_escaped-->12<!--/n--> |

Every escaped mutant is listed in [results/mutation_escaped.txt](results/mutation_escaped.txt). Some are not bugs (an OR of two conditions that are never both true, changed to XOR). Some are real and outside both nets (a device read-back value, which lockstep takes from the pipeline by design). They are not yet separated.

**What the proofs do not cover.**

- The translation from netlist and property to formula is trusted. The mutation score is the evidence for it.
- The fetch path is proven in links: decode faults a forbidden instruction, and the fault travels to the commit point. That the word decode sees is the word memory holds at that address is tested (<!--n:menhir.lockstep_tag_faults-->327887<!--/n--> tag faults in lockstep), not proven.
- C4's time bound (a watchdog that is not kicked expires within its period plus two cycles) follows from `C4-countdown` by a short hand argument, not by the prover.
- Nothing is proven about the kernel, the compiler or the boot ROM. Those claims are tested.
- The proofs are LRAT, a standard format. No external checker has been run on them, because none exists on this machine.

</details>

<details>
<summary><b>Compiler and control language</b></summary>

```
var table: [u32; 8];

fn fill(t: &mut [u32]) {
    var i: u32 = 0;
    while i < len(t) { t[i] = i * i; i = i + 1; }
}
```

- **Every program has one meaning.** Arithmetic wraps. Every array index is checked and a failed check stops the program with the source line in the halt code. Division by zero does the same. Every variable starts at zero. A view of an array exists only as a function parameter, so it cannot outlive the array. There are no pointers and no casts from integers to addresses; device registers are declared.
- **Own tool chain.** Parser, type checker, code generator, assembler and image layout are in this repo. The generated code is deliberately plain: every variable lives in the stack frame, nothing is optimised, and the source map from instruction address to source line and column is exact.
- **Checked against a second implementation.** `ref/basalt_ref.py` is an interpreter written in Python with its own parser. It also generates random well-typed programs. <!--n:basalt.diff_programs-->4000<!--/n--> generated programs were compiled, run on the processor's reference model and compared with what the interpreter said: <!--n:basalt.diff_traced_values-->24894<!--/n--> traced values and every halt code, including <!--n:basalt.diff_trapping_programs-->755<!--/n--> programs that end in a bounds or division trap at a specific source line. Mismatches: <!--n:basalt.diff_mismatches-->0<!--/n-->. Compiling the same programs with bounds checks left out is noticed, as it should be.
- **The comparison improved the language.** It first failed on `(~2) != x`: only a bare literal took its type from the other operand, not a constant expression. The rule was fixed in the compiler and restated in the interpreter.
- **A real workload.** SHA-256 of "abc", written in Basalt, compiled and run, gives the digest in FIPS 180-4.
- **Structured Text** is a second front end onto the same tree: `PROGRAM`, `VAR`, `BOOL`, `INT`, `DINT`, `TIME`, fixed-point `REAL`, `IF`, `CASE`, `FOR`, `WHILE`, direct addresses `%IX`, `%IW`, `%QX`, `%QW`, and the function blocks `TON`, `TOF`, `R_TRIG`, `F_TRIG`, `SR`, `RS`, `CTU`. A tank controller is tested scan by scan, and a store to the output image is traced back to the Structured Text line that made it. That is the first link of the valve-to-copper chain.
- **Structured Text has its own second implementation.** `ref/st_ref.py` runs the control program's tree directly, without going through Basalt. <!--n:st.diff_programs-->4000<!--/n--> generated programs ran for <!--n:st.diff_scans-->36408<!--/n--> scans with random inputs. After every scan the outputs, every variable and every function block field were compared: <!--n:st.diff_values-->821015<!--/n--> values, <!--n:st.diff_mismatches-->0<!--/n--> mismatches. <!--n:st.diff_trapping_programs-->1115<!--/n--> programs divide by zero, and both sides stop at the same scan and the same source line.
- **It found a bug on its first run.** A `REAL` division by zero stopped the program but blamed line 0, because the check sits in a helper function. It now names the line of the control program.
- **The way out is explicit.** Kernel calls, CSRs, raw memory and assembly functions exist only when the boot ROM or kernel is compiled at machine level. In a control program they are a compile error.
- **Limits.** `INT` is 32 bits, not 16. `REAL` is fixed point with 16 fractional bits. The interpreters and the compiler have one author. Nothing here is proven.

</details>

<details>
<summary><b>Secure boot and kernel</b></summary>

**The boot ROM.** Written in Basalt, runs on the simulated processor.

- **Hash-based signatures.** LMS (RFC 8554) with SHA-256, 1024 signatures per key. No number theory to break, and the verifier is only a hash function. The ROM's verifier accepts the signature from the RFC's own test case 2. The host-side signer reproduces that test case bit for bit from its private keys.
- **What was checked is what runs.** The image is copied to RAM, verified there, and started from there.
- **Tampering is noticed.** <!--n:plinth.changed_images_refused-->405<!--/n--> images with one flipped bit in header, signature or payload: all refused.
- **No way back.** A signed version floor only moves up. A genuine old image is refused, at boot and as an update. The flash holds the floor twice. An update is accepted only when both copies have the new floor, and every start repairs a copy that is damaged or behind. One flipped bit was put into every byte of either copy (<!--n:plinth.floor_damaged_copies-->72<!--/n--> starts), and the power was cut around the writes of both copies and around the repair (<!--n:plinth.floor_power_cuts-->75<!--/n--> cuts): once the new version had run, the old one never ran again.
- **Where it ends.** If the power fails between the two writes *and* the copy just written is damaged before the next start, the update is lost and the old floor still holds. If both copies are damaged, nothing starts. Somebody with a flash programmer can write any floor.
- **Power may fail.** The power was cut at every flash write of an update: before it, after it, and in the middle with part of the bytes written. <!--n:plinth.power_cuts-->294<!--/n--> cuts. <!--n:plinth.power_cuts_old_image-->258<!--/n--> controllers started the old image, <!--n:plinth.power_cuts_new_image-->36<!--/n--> the new one, <!--n:plinth.power_cuts_no_image-->0<!--/n--> none.
- **Only the ROM writes the flash.** Updates need the key switch and run inside the ROM. No task has a path to the flash.
- **Two bugs found on the way, one in review and one by the power-cut test.** An update could have overwritten the only image that still worked. And a reset during an erase left the flash busy, so the next erase was ignored. Both are fixed and have a test.
- **Boot time:** <!--n:rig.boot_cycles-->12740500<!--/n--> cycles for a <!--n:rig.image_bytes-->11476<!--/n--> byte image, most of it hashing.

**The kernel.** A fixed frame of <!--n:strata.frame_cycles-->100000<!--/n--> cycles, cut into fixed slots. The timer ends every slot. The tables are generated at build time; nothing is created at run time.

- **Zero jitter, measured.** The kernel takes over <!--n:strata.margin_cycles-->4000<!--/n--> cycles before a slot ends, does its work, then waits for the exact cycle with a computed jump into a row of `nop`s. Beside <!--n:strata.jitter_guests-->11<!--/n--> kinds of bad neighbour (endless loops, endless kernel calls, crashes in every frame) the control task started on the same cycle of every frame: worst jitter <!--n:strata.jitter_worst_cycles-->0<!--/n--> cycles over <!--n:strata.jitter_starts_measured-->1067<!--/n--> starts. The kernel was ready at least <!--n:strata.least_slack_cycles-->3093<!--/n--> cycles early. This is measured, not guaranteed.
- **Isolation, attacked.** <!--n:strata.single_step_attacks-->23<!--/n--> single-step attacks (read the control task, write the outputs, serve the watchdog, retag memory) each end in the expected fault. <!--n:strata.random_guests-->400<!--/n--> tasks made of random machine code caused <!--n:strata.random_guest_faults-->2000<!--/n--> faults and reached <!--n:strata.random_guest_escapes-->0<!--/n--> words outside their own memory.
- **Not a confused deputy.** The kernel copies messages with the task's own rights (`mstatus.MPRV`). <!--n:strata.deputy_calls_refused-->18<!--/n--> kernel calls with somebody else's address, a wrong length or a wrong channel: all refused.
- **Two locks.** With PMP compiled out, tags alone stop the attack. With tags compiled out, PMP does. With both out, the attack works, and a test shows that too.
- **Failing safe.** If the control task crashes, the kernel stops the machine. If it hangs, the watchdog does, <!--n:strata.hang_to_safe_cycles-->150247<!--/n--> cycles after the start of the scan that hung. Either way the outputs show the safe word.
- **Limits.** The kernel is tested, not proven. Tasks share one processor, so timing could carry information between them; side channels are out of scope. The test key in this repo is public and protects nothing.

</details>

<details>
<summary><b>Twenty claims, each with its evidence</b></summary>

Every security claim has an ID. Each one must link to the test or proof behind it before its status leaves `planned`.
Strength is stated in one of five words and they are never mixed:

- **proven**: holds for all time, by induction on the netlist, certificate checked.
- **bounded(N)**: holds for the first N clock cycles from reset, certificate checked.
- **tested(n)**: held on n generated or directed cases. Not a proof.
- **measured**: an observed value on this simulator. Not a guarantee.
- **own-check**: checked only by a tool in this repo.

| ID | Claim | Target strength | Status | Evidence |
|----|-------|-----------------|--------|----------|
| C1 | User mode cannot write memory that PMP does not grant write access to | proven | proven | [properties](crates/proofs/src/lib.rs), [prove.rs](crates/proofs/tests/prove.rs), [proofs.json](results/proofs.json) |
| C2 | A tag-violating access never commits: no RAM write, no register write, no device side effect | proven | proven | [properties](crates/proofs/src/lib.rs), [prove.rs](crates/proofs/tests/prove.rs), [proofs.json](results/proofs.json) |
| C3 | User mode cannot change any memory tag, the owner register or a device owner tag | proven | proven | [properties](crates/proofs/src/lib.rs), [prove.rs](crates/proofs/tests/prove.rs), [proofs.json](results/proofs.json) |
| C4 | After a watchdog timeout the outputs equal the safe state on the next clock edge and stay there until reset | proven | proven | [properties](crates/proofs/src/lib.rs), [prove.rs](crates/proofs/tests/prove.rs), [proofs.json](results/proofs.json) |
| C5 | Once locked, the watchdog cannot be stopped, slowed or reloaded with a longer period before reset | proven | proven | [properties](crates/proofs/src/lib.rs), [prove.rs](crates/proofs/tests/prove.rs), [proofs.json](results/proofs.json) |
| C6 | The pipeline executes RV32IM and the privileged subset exactly as the reference model does | tested | tested(<!--n:menhir.lockstep_instructions-->10000635<!--/n-->) | [random.rs](crates/menhir/tests/random.rs), [directed.rs](crates/menhir/tests/directed.rs), [menhir.json](results/menhir.json) |
| C7 | Fast simulation, gate netlist and re-parsed Verilog are the same design | tested | tested(<!--n:quarry.fuzz_designs-->3000<!--/n-->) | [backends.rs](crates/quarry/tests/backends.rs), [quarry.json](results/quarry.json) |
| C8 | Every UNSAT result used in a proof is accepted by the separate certificate checker | own-check | own-check(<!--n:proofs.unsat_results_checked-->22<!--/n-->) | [properties](crates/proofs/src/lib.rs), [prove.rs](crates/proofs/tests/prove.rs), [proofs.json](results/proofs.json) |
| C9 | Compiled programs behave as the independent interpreter says; out-of-bounds access always traps | tested | tested(<!--n:basalt.diff_programs-->4000<!--/n--> Basalt, <!--n:st.diff_programs-->4000<!--/n--> Structured Text) | [differential.rs](crates/basalt/tests/differential.rs), [interpreter](ref/basalt_ref.py), [basalt.json](results/basalt.json), [st_differential.rs](crates/basalt/tests/st_differential.rs), [ST interpreter](ref/st_ref.py), [st.json](results/st.json) |
| C10 | The boot ROM runs only images with a valid LMS signature under the ROM public key | tested | tested(<!--n:plinth.changed_images_refused-->405<!--/n--> changed images) | [boot.rs](crates/firmware/tests/boot.rs), [plinth.bas](fw/plinth.bas), [plinth.json](results/plinth.json) |
| C11 | An image older than the stored version floor is rejected | tested | tested(<!--n:plinth.old_images_refused-->5<!--/n--> old images, <!--n:plinth.floor_damaged_copies-->72<!--/n--> damaged control blocks, <!--n:plinth.floor_power_cuts-->75<!--/n--> power cuts) | [boot.rs](crates/firmware/tests/boot.rs), [plinth.bas](fw/plinth.bas), [plinth.json](results/plinth.json) |
| C12 | An update interrupted by power loss at any flash write still boots a valid image | tested | tested(<!--n:plinth.power_cuts-->294<!--/n--> power cuts) | [boot.rs](crates/firmware/tests/boot.rs), [plinth.bas](fw/plinth.bas), [plinth.json](results/plinth.json) |
| C13 | A task cannot read or write another task's memory or devices | tested | tested(<!--n:strata.single_step_attacks-->23<!--/n--> directed attacks, <!--n:strata.random_guests-->400<!--/n--> random guests) | [kernel.rs](crates/firmware/tests/kernel.rs), [strata.bas](fw/strata.bas), [strata.json](results/strata.json) |
| C14 | A crashed or stuck non-control task does not delay the control task | measured | measured(<!--n:strata.jitter_worst_cycles-->0<!--/n--> cycles worst jitter over <!--n:strata.jitter_starts_measured-->1067<!--/n--> starts) | [kernel.rs](crates/firmware/tests/kernel.rs), [strata.bas](fw/strata.bas), [strata.json](results/strata.json) |
| C15 | Malformed Modbus RTU frames are rejected and never reach control logic | tested | planned | planned (M6) |
| C16 | A level transmitter that breaks, sticks or jumps stops the pumps and valves that depend on it | tested | tested(<!--n:sensors.tested-->19<!--/n--> sensor faults, <!--n:sensors.missed-->4<!--/n--> missed: slow drift and chlorine meter) | [control.rs](crates/cistern/tests/control.rs), [defence.rs](crates/rig/tests/defence.rs), [sensors.json](results/sensors.json) |
| C17 | Random bit flips: outcome distribution is published, including silent corruption | measured | measured(<!--n:bitflips.flips_each-->600<!--/n--> flips each in memory and registers, both builds) | [bitflips.rs](crates/rig/tests/bitflips.rs), [bitflips.json](results/bitflips.json) |
| C18 | Every hop of the valve-to-copper trace is re-derived from recorded run data | tested | planned | planned (M8) |
| C19 | The board is 100% routed and clean in the repo's own checker | own-check | planned | planned (M7) |
| C20 | User mode gains machine privilege only through a trap, which continues at the handler address | proven | proven | [properties](crates/proofs/src/lib.rs), [prove.rs](crates/proofs/tests/prove.rs), [proofs.json](results/proofs.json) |

Proofs are teeth-checked: deliberate bugs are injected into the design and the score of caught versus escaped is published in the layer 3 section above.

</details>

## Run it

```
scripts/check.sh          # verify everything this machine can verify
scripts/check.sh --fast   # the short version
scripts/demo.sh           # open the live microscope at http://127.0.0.1:7432/
```

Today `check.sh` verifies the documents (claim IDs, evidence links, number markers, wording rules), tests the hardware language, compares the processor with its reference model over ten million instructions, proves the security properties, runs the mutation campaign and compares the compiler with its reference interpreters, attacks the kernel and cuts the power during updates. The full run takes about half an hour on two cores; `--fast` takes a minute or two.
It grows with every milestone.

Requirements: Rust (stable, host target only), Python 3.12, bash. Nothing else. No RISC-V toolchain, no Yosys, no Verilator, no KiCad.
That is the point: the tools are in the repo.

## Honest limits

- **Own tools checking own work.** The simulator, the solver, the checker and the board checker were all written here. That is weaker than independent verification. The mitigations are separation (a second implementation for each critical tool) and published escape rates. They reduce the risk. They do not remove it.
- **Pending, and impossible on this machine:** FPGA synthesis, timing closure and clock speed, a physical board, KiCad ERC/DRC, the official RISC-V compliance suite. Each stays marked pending until someone runs it.
- **Board: do not order yet.** That stays until KiCad has opened the generated files and passed ERC and DRC.
- **Not a product.** OBELISK is not certified for anything, has had no independent security review and is not ready for a real plant.
- **Threat model is finite.** Physical attacks, side channels, fault injection by glitching and a stolen signing key are out of scope. The list is in [docs/architecture.md](docs/architecture.md#16-threat-model).
- **Test keys only.** Every signing key in this repo is a marked test key.

<details>
<summary><b>Where everything is</b></summary>

| Path | Contents |
|------|----------|
| [docs/architecture.md](docs/architecture.md) | Layers, interfaces, memory map, instruction set, tag rules, threat model, claims |
| [docs/decisions.md](docs/decisions.md) | Every design decision, with the reason |
| [docs/PROGRESS.md](docs/PROGRESS.md) | Exact state: done, next, broken, commands |
| `crates/quarry` | The hardware language: IR, fast simulator, gate netlist, Verilog out and back, waveforms |
| `crates/menhir` | The processor and SoC: core, devices, pin models, lockstep and device tests |
| `crates/iss` | The reference model, written from the specification |
| `crates/plumb` | SAT solver with LRAT proofs, netlist unrolling, bounded model checking and induction |
| `crates/plumbcheck` | The proof checker. Small, separate, no dependencies |
| `crates/proofs` | The security properties and the mutation campaign |
| `crates/rvasm` | The assembler |
| `crates/testprogs` | Directed and random test programs |
| `crates/basalt` | The compiler: Basalt and the Structured Text front end |
| `crates/flint` | The SoC as compiled code, generated from the same design |
| `crates/lms` | SHA-256 and LMS signatures on the host |
| `crates/firmware` | Builds the boot ROM and signed system images; boot and kernel tests |
| `crates/cistern` | The simulated water plant |
| `crates/rig` | The SoC with flash, console, converter and plant on its pins; defensive suite, bit flips |
| `ref/` | The independent Basalt and Structured Text interpreters and program generators, in Python |
| `crates/kit` | Shared random numbers and JSON |
| `crates/` | One crate per layer; the rest are planned |
| `fw/` | Boot ROM, kernel and task runtimes in Basalt; the plant's control program in Structured Text |
| `board/` | Board design source and generators (planned) |
| `web/` | Microscope front end, plain JavaScript |
| `crates/microscope` | Live run, replay and trace, local web server |
| `results/` | Machine-written result files. The only source of README numbers |
| `scripts/` | `check.sh` and helpers |

</details>

Built by lumidren.
