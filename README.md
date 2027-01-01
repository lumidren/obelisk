<picture>
  <source media="(max-width: 600px) and (prefers-color-scheme: dark)" srcset="docs/img/hero-narrow-dark.svg">
  <source media="(max-width: 600px)" srcset="docs/img/hero-narrow-light.svg">
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/hero-dark.svg">
  <img alt="OBELISK. Every layer. No black boxes. An industrial controller designed from the logic gates up." src="docs/img/hero-light.svg" width="100%">
</picture>

An industrial controller is a stack of other people's black boxes: a licensed processor core, a vendor compiler, a closed boot loader, a kernel nobody on site has read.

**OBELISK has none.** The hardware language, the RISC-V processor, the SAT solver that proves it, the compiler, the boot ROM, the kernel and the control language were all written here: <!--n:size.lines_total-->37646<!--/n--> lines, <!--n:size.external_crates-->0<!--/n--> external crates. Then it was attacked, and the results are published with the protections on and with them compiled out.

It runs a simulated water plant. The circuit board is designed and fully routed, but not built, and the [limits](#honest-limits) are part of the result.

## One command, from the valve to the copper

A valve opened. This is why, at every level: down to the logic gates that made it happen, and out again through the copper of the board.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/journey-dark.svg">
  <img alt="One recorded valve command followed down through the layers: the plant, the line of the control program that decided it, the kernel's time slot, the store instruction moving through the pipeline, the gates in front of the output flip-flop with their values, the pin changing one cycle later, and the copper of the board from the FPGA to the screw terminal." src="docs/img/journey-light.svg" width="100%">
</picture>

Nothing in that picture is drawn by hand. A test replays one frame of a real run, writes what it finds to [results/journey.json](results/journey.json), and a script draws the file. The line of code, the instruction, the cycle numbers and every gate value are the ones from that run. The copper comes from the layout files of the board.

<details>
<summary><b>The same journey as text</b></summary>

<!--t:journey-->
| Layer | What the recording shows |
|---|---|
| Plant | V-101 is told to open at plant time 00:20.2. Raw water stands at 1.00 m. |
| Control program | `fw/water.st` line 109 read `running` TRUE, `fill` TRUE, `raw_bad` FALSE, `flow_bad` FALSE and stored `v101` TRUE. |
| Kernel | Frame 1, in the control task's slot: the statement ran 10 121 cycles into a frame of 99 799. Replay digest `813cb20abbcd05f7`. |
| Processor | `sw t0, 0(a0)` at `0x8000ab2c` wrote `0x09` to the output device. It was in the memory stage in cycle 20 138 748. |
| Gates | 31 nearest of 2 499 gates in front of flip-flop `out.data[0]`. Its input is 1 in that cycle. |
| Pin | `out_pins[0]` changes in cycle 20 138 749, one cycle after the store. |
| Copper | FPGA ball U2, module pin U4.59, then R10, U5, R11, Q3, to terminal J6 (OUTPUTS 0): 110 mm of track in 5 nets. Designed and routed, not built. |
<!--/t-->

</details>

The same thing, live, on any command you click:

![Recording of the live demo: a valve command is followed from the plant through the control program, the pipeline and the gates to the pin, and over the copper of the board to its screw terminal; then the field bus carries malformed Modbus replies and the alarm comes on](docs/img/microscope.gif)

*A recording of the live demo.* Start it yourself: `scripts/demo.sh`

<details>
<summary><b>How the trace works, and how it is kept honest</b></summary>

- **Pick anything that moved.** The frame it moved in is run again from a checkpoint with every instruction recorded. A digest of the replay must equal the digest of the live run, or nothing is shown.
- **Every hop is checked against something found another way.** On <!--n:microscope.events_traced-->66<!--/n--> output changes: the statement assigns that output, the store carries that bit, the pipeline holds that instruction in that cycle, the flip-flop is about to take that value, the pin changes in the next cycle. Failures: <!--n:microscope.events_failed-->0<!--/n-->.
- **Step a cycle, forward or back.** Pipeline, gates and pin follow.
- **Cause trouble.** A task that writes where it should not, a stuck sensor, a stolen timer. You see the gate-level check that says no. Then restart with the protections compiled out and watch the same thing succeed.
- **The copper is walked, not assumed.** For each output a test reads the KiCad board file and follows tracks and vias from the module pin to the screw terminal: <!--n:copper.nets_walked-->25<!--/n--> nets, <!--n:copper.nets_broken-->0<!--/n--> broken. Take one track away and it fails. Up to the pin it is a recorded run; beyond it, a layout that nobody has built.

</details>

## Every layer was written here

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/stack-dark.svg">
  <img alt="The layers of OBELISK with the size of each in lines and one measured number: microscope, plant and attacks, kernel, secure boot, compiler, prover, processor, hardware language, board." src="docs/img/stack-light.svg" width="100%">
</picture>

| Layer | Name | What it is |
|-------|------|------------|
| Hardware language | `quarry`, `flint` | A Rust library for registers, memories and typed signals. One design source, four readings: fast simulation, gate netlist, Verilog, compiled Rust. |
| Processor | `menhir`, `iss` | RV32IM, five-stage pipeline, machine and user modes, PMP, and a 4-bit owner tag on every word of memory. A second model written from the specification runs beside it in lockstep. |
| Prover | `plumb`, `plumbcheck` | A SAT solver that writes a proof for every answer, and a separate small checker that accepts nothing on trust. |
| Compiler | `basalt`, `rvasm` | A typed, bounds-checked systems language and IEC 61131-3 Structured Text, on one back end with an exact source map. |
| Secure boot | `plinth`, `lms` | Hash-based signatures (LMS, RFC 8554), a version floor that only moves up, two image slots. |
| Kernel | `strata` | A separation kernel: fixed time slots, isolated tasks, no dynamic memory. |
| Plant | `cistern`, `rig` | A water works with tanks, pumps, a valve, dosing and lying sensors, driven by the real firmware through the pins, and two Modbus RTU stations on the RS-485 pins. |
| Microscope | `microscope` | The live demo: a local web page in plain JavaScript, no external requests. |
| Board | `board/` | OBELISK-1, a DIN-rail controller around a plug-in FPGA module. Netlist, placement, router, copper checker, KiCad files and renders, from one Python source. The router, the checker and the renderer began in an earlier board project of mine. |

## The board

<img alt="OBELISK-1 on a DIN rail: green screw terminals along two edges, the watchdog relay and ten optocouplers, the FPGA module on its sockets, and the update key." src="docs/img/board-hero.jpg" width="100%">

*A render, path-traced from the routed layout files. No board has been made.*

**<!--n:board.routed-->355<!--/n--> of <!--n:board.connections-->355<!--/n--> connections routed.** <!--n:board.parts-->175<!--/n--> parts on <!--n:board.width_mm-->164<!--/n--> x <!--n:board.height_mm-->142<!--/n--> mm, four layers. The repo's own checker finds <!--n:board.copper_errors-->0<!--/n--> errors. KiCad <!--n:kicad.version-->9.0.8<!--/n--> opened the same files: <!--n:kicad.erc_errors-->0<!--/n--> electrical rule errors, <!--n:kicad.drc_errors-->0<!--/n--> design rule errors, <!--n:kicad.drc_warnings-->0<!--/n--> warnings.

<details>
<summary><b>More pictures: front, back, taken apart, close</b></summary>

<img alt="What is where on the board, numbered: module, relay, couplers, terminals, field bus, converter, key, supplies, flash." src="docs/img/board-callouts.jpg" width="100%">
<img alt="The front of the board, straight down." src="docs/img/board-front.jpg" width="100%">
<img alt="The back of the board. The gaps without copper between the three circuits are visible." src="docs/img/board-back.jpg" width="100%">
<img alt="The module lifted off its pin strips, the board, the carrier plate and the rail." src="docs/img/board-exploded.jpg" width="100%">
<img alt="The line between the chip and the field: relay, optocouplers, transistors and output terminals." src="docs/img/board-outputs.jpg" width="100%">
<img alt="The eight loop inputs, each with its own column of parts, and the converter." src="docs/img/board-loops.jpg" width="100%">

</details>

<details>
<summary><b>How it is made, what was checked, and what is open</b></summary>

- **Three circuits that share no copper.** Controller, 24 V field side, field bus. Only optocouplers, the relay and the RS-485 transceiver reach across. Smallest gap: <!--n:board.smallest_isolation_gap_mm-->3.20<!--/n--> mm.
- **A second way to the safe state.** A relay cuts the supply of the outputs. It holds only while the heartbeat of the watchdog keeps toggling and the chip reports healthy. A heartbeat that is stuck, high or low, lets it drop, and its resting contact switches the alarm on. The heartbeat passes through a capacitor, so there is nothing for software to hold.
- **The module was chosen by what can be read.** The manual of the first choice cannot be downloaded. The QMTECH XC7A100T core board plugs in on 2.54 mm strips, has 108 pins at 3.3 V, and its manual and schematic are on [GitHub](https://github.com/ChinaQMTECH/QMTECH_XC7A75T-100T-200T_Core_Board). A script reads the pin names out of the schematic.
- **It would not have fitted the first choice.** Counted from the finished design, the chip needs <!--n:fit.blocks_used-->80<!--/n--> block RAMs: the processor reads instructions and data at the same moment while it writes, so the tagged memory exists twice. The module has <!--n:fit.blocks_there-->135<!--/n-->. The first choice has 50.
- **What the checks found.** The repo's checker found two mistakes of mine: a regulator inside the isolation gap, and two overlapping parts. KiCad then found four more: two parts too close, and copper in the openings of the three alignment marks. All are fixed. KiCad's first clean run was worth nothing, because a misnamed file kept it from reading this board's rules. Now the script repeats the run with 4 mm asked for between the circuits and wants errors: <!--n:kicad.errors_with_4mm_rule-->22<!--/n-->.
- **Statements about the netlist are tests.** <!--n:board.netlist_statements-->8<!--/n--> of them, such as "coil current has one way to ground, through both transistors". The list is in [board/REPORT.md](board/REPORT.md).
- **Open.** How much current the module draws is not in its manual. The pin list has been through open FPGA tools, not through Vivado. Of <!--n:board.bom_lines-->41<!--/n--> lines in the parts list, <!--n:board.lines_confirmed-->18<!--/n--> were checked against the maker's datasheet in two earlier board projects, <!--n:board.lines_second_source-->2<!--/n--> only against the KiCad library, <!--n:board.lines_partly-->5<!--/n--> have something open, and <!--n:board.lines_generic-->16<!--/n--> are ordinary parts. **Do not order it yet.**

Files: [KiCad project](board/kicad), [schematic](board/schematic.svg), [layout drawing](board/layout.svg), [parts list](board/bom.csv), [pin constraints](board/obelisk-1.xdc).

</details>

## Then it was attacked

Every case runs twice: on the real build, and on a baseline with the protections compiled out. Both columns are published. Where the baseline survives too, the table says so.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/defence-dark.svg">
  <img alt="Attacks and faults tried against the controller. The protected build holds every case. With the protections compiled out most of them succeed. The full table is in the fold-out below." src="docs/img/defence-light.svg" width="100%">
</picture>

<details>
<summary><b>The same as text, and what is missing</b></summary>

The baseline has no tags, no PMP, no safe-state logic, no bounds checks, no signature or version check, no flash lock, no look at the frames on the field bus, no plausibility checks.
The suite only ever targets the simulation in this repo.

<!--t:defence-->
| What was tried | Protected build | Baseline without protections |
|---|---|---|
| Image from somebody without the key | held: refused, safe state | FAILED: somebody else's program controls the plant |
| Genuine but withdrawn old image | held: refused, safe state | FAILED: a withdrawn version runs again |
| Update from somebody without the key | held: refused, old image runs on | FAILED: somebody else's program installed |
| Power cut in the middle of an update | held: old image starts | held: old image starts |
| Control task erases the flash | held: flash untouched, starts again | FAILED: flash erased, controller never starts again |
| Task writes the control program's memory | held: stopped, plant runs on | FAILED: control program's memory overwritten |
| Task drives the outputs itself | held: stopped, outputs untouched | FAILED: valve and pumps driven past the control program |
| Task switches off the timer that ends its slot | held: stopped, plant runs on | FAILED: control program never runs again, outputs frozen at 0x09 |
| Task never gives the processor back | held: control task 0 cycles late at worst | held: control task 0 cycles late at worst |
| Control task writes past an array | held: caught at the first bad index, safe state | FAILED: memory behind the array overwritten, runs on |
| Control task hangs with the pumps on | held: watchdog, safe state | FAILED: outputs frozen at 0x09, pumps run on |
| Level transmitter: broken wire | held: alarm, pump off | FAILED: clear well overflows |
| Level transmitter: stuck | held: alarm after 16 s, valve closed | FAILED: raw tank overflows after 764 s |
| Malformed Modbus frames | held: 16 kinds refused, last good target kept | FAILED: 16 of 16 kinds change the chlorine target |
| Field bus cable cut | held: alarm after 15 s, plant runs on | held: alarm after 15 s, plant runs on |
<!--/t-->

The words after "held" name the mechanism that is expected to act. What the test asserts is the outcome: the state of the plant, the pins, the flash, or which image starts.
Where the baseline holds too, something that cannot be switched off did the work: two image slots, time slots that end by the clock, and a control program that notices a silent bus.

</details>

**Random bit flips.** Nobody attacks here. A bit just flips.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/bitflips-dark.svg">
  <img alt="Bars showing what random bit flips did on both builds: no effect, caught, or unnoticed. The numbers are in the fold-out below." src="docs/img/bitflips-light.svg" width="100%">
</picture>

<details>
<summary><b>All outcomes of the bit flips</b></summary>

One bit of memory in use, or of a register, is flipped at a random moment while the plant runs. <!--n:bitflips.flips_each-->600<!--/n--> flips per row.

<!--t:bitflips-->
| Build and place | No effect seen | Task restarted | Safe state | Alarm | Frozen, unnoticed | Wrong output, unnoticed |
|---|---|---|---|---|---|---|
| Protected, memory | 453 | 6 | 134 | 3 | 0 | 4 |
| Protected, registers | 516 | 7 | 75 | 2 | 0 | 0 |
| Baseline, memory | 467 | 7 | 0 | 6 | 114 | 6 |
| Baseline, registers | 562 | 0 | 0 | 0 | 38 | 0 |
<!--/t-->

The last two columns are the dangerous ones. The memory has no parity or error correction, so some flips do end in a wrong output that nobody notices. Most of the difference between the builds is the watchdog and the halt logic: on the baseline a crashed control program leaves the pumps running.

</details>

<details>
<summary><b>Sensors that lie, and the faults nobody notices</b></summary>

The control program compares each level with what the flow meters say went in and out. <!--n:sensors.tested-->19<!--/n--> faults were tried; <!--n:sensors.missed-->4<!--/n--> were missed. The missed ones come first.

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
The test has a time limit for every fault that must be noticed. It also fails if one of the missed faults is suddenly noticed, so this list stays true.

</details>

**Power cuts during an update.** Cut at every flash write: before it, after it, and in the middle.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/power-dark.svg">
  <img alt="One dot for each power cut during an update. Every controller started again, most with the old version and the rest with the new one." src="docs/img/power-light.svg" width="100%">
</picture>

**A bad neighbour.** Another task loops, crashes or floods the kernel. The control task does not move.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/timing-dark.svg">
  <img alt="The control task starts at the same cycle of every frame beside a well behaved task, an endless loop, a crashing task and endless kernel calls." src="docs/img/timing-light.svg" width="100%">
</picture>

## Proven, not promised

The protections in the processor are not tested into confidence. They are proven on the gate netlist, for all time, and every proof is checked by a second program.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/proofs-dark.svg">
  <img alt="Every security property of the processor with the induction depth at which it was proven, and how many deliberately planted bugs the proofs and the lockstep comparison caught and missed." src="docs/img/proofs-light.svg" width="100%">
</picture>

<details>
<summary><b>Every property, and what the proofs do not cover</b></summary>

- **A solver that must show its work.** `plumb` is a CDCL SAT solver. Every time it says "unsatisfiable" it writes an LRAT proof: each derived clause with the IDs of the clauses it follows from. `plumbcheck` is a separate crate with no dependencies that replays those steps by unit propagation and nothing else. An UNSAT answer does not count until the checker accepts it. The checker caught a real solver bug on its first day (mis-numbered proof steps).
- **Proofs are on the real netlist**, at full size: <!--n:proofs.properties_proven-->19<!--/n--> of <!--n:proofs.properties-->19<!--/n--> properties proven, <!--n:proofs.unsat_results_checked-->23<!--/n--> UNSAT results, every one with a checked proof (<!--n:proofs.proof_lemmas-->5490<!--/n--> derived clauses).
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
| `C21-lock` | A chip select that is locked stays locked, and its pin stays off, until reset | <!--n:proofs.C21_lock_verdict-->proven (induction depth 0)<!--/n--> |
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

**The idea the proofs protect:** every word of memory knows who owns it.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/tag-dark.svg">
  <img alt="Each 32-bit word has a 4-bit owner tag. A task that owns tag 2 can write its own word and is stopped at a word with tag 1." src="docs/img/tag-light.svg" width="100%">
</picture>

<details>
<summary><b>The tag rule in detail, and what it costs</b></summary>

Every 32-bit word of RAM carries a 4-bit owner tag. The processor holds the tag of the task that is running.
A user-mode access to a word owned by someone else traps **before any state changes**: no memory write, no register write, no device side effect.

- Tags live in the four spare bits of 36-bit block RAM words. No extra memory blocks.
- Only machine mode can change a tag. User mode cannot read, forge or copy one.
- Peripherals follow the same rule. Each device slot has an owner tag.
- **Cost, measured** by building the same source with tags switched off: <!--n:menhir.tags_gates-->138<!--/n--> gates (<!--n:menhir.tags_gates_percent-->1.0<!--/n-->% of the untagged design), <!--n:menhir.tags_flip_flops-->13<!--/n--> flip-flops, <!--n:menhir.tags_memory_bits-->131072<!--/n--> memory bits, and <!--n:menhir.tags_extra_cycles-->0<!--/n--> extra clock cycles. The check sits in the same pipeline stage as the access, so no instruction waits for it.
- `mstatus.MPRV` extends the rule to the kernel: when it copies data for a task, it can do so under that task's tag and cannot be tricked into touching a word the task does not own.

The exact rules are in [docs/architecture.md](docs/architecture.md#7-tag-rules).

</details>

## Under the hood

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
- **Other people's tools agree.** Verilator played a recorded run into the Verilog, from power-on until the valve opens: <!--n:fpga.replay_cycles-->22000000<!--/n--> cycles, every output pin the same. Icarus Verilog did the first <!--n:fpga.icarus_cycles-->100038<!--/n-->. It is one normal run, not a full test. Yosys builds it for the XC7A100T with <!--n:fpga.luts-->3909<!--/n--> LUTs, <!--n:fpga.flip_flops-->1609<!--/n--> flip-flops and <!--n:fpga.block_rams-->79<!--/n--> block RAMs.
- **Limit.** Vivado has not read it, and no FPGA has run it.

Try it: `cargo run --offline -p quarry -- list` and `cargo run --offline -p quarry -- emit uart_tx out/`.

</details>

<details>
<summary><b>Processor: two implementations, compared instruction by instruction</b></summary>

- **One commit point.** Stores, device accesses, CSR writes, traps and interrupts all take effect in the memory stage, which never stalls. Every side effect happens exactly once. The checks that gate a write sit in the same stage as the write.
- **Two implementations.** The pipeline is <!--n:menhir.soc_gates-->13334<!--/n--> gates and <!--n:menhir.soc_flip_flops-->1608<!--/n--> flip-flops of hardware description. The reference model is plain Rust written from the specification, sharing no code with it. They were compared instruction by instruction on <!--n:menhir.lockstep_programs-->3400<!--/n--> random programs: <!--n:menhir.lockstep_instructions-->10000635<!--/n--> instructions, <!--n:menhir.lockstep_traps-->486144<!--/n--> exceptions, <!--n:menhir.lockstep_interrupts-->82565<!--/n--> interrupts, <!--n:menhir.lockstep_user_instructions-->1281675<!--/n--> instructions in user mode, <!--n:menhir.lockstep_tag_faults-->327887<!--/n--> tag faults, <!--n:menhir.lockstep_access_faults-->50686<!--/n--> access faults. Mismatches: <!--n:menhir.lockstep_mismatches-->0<!--/n-->. The baseline build with protections compiled out was compared the same way on <!--n:menhir.lockstep_baseline_instructions-->402531<!--/n--> instructions.
- **The comparison is checked for coverage.** The first random campaign agreed everywhere and never raised a tag fault on fetch. The test now fails unless every exception the processor can raise has been compared.
- **Through all three back ends.** The whole SoC was run at gate level against the fast simulation (<!--n:menhir.soc_gate_sim_comparisons-->6592500<!--/n--> node comparisons while executing a user-mode program) and its <!--n:menhir.soc_verilog_lines-->4513<!--/n--> lines of Verilog were read back and simulated against the original (<!--n:menhir.soc_verilog_signals_compared-->2116<!--/n--> signals per cycle).
- **Devices are tested at the pins** by models that only see wire levels: a serial receiver and transmitter, an SPI slave. The watchdog test measures the timeout to the exact cycle and checks that a locked watchdog cannot be switched off or slowed.
- **Limits.** The random program generator, the pipeline and the model have one author. The official RISC-V compliance suite has not been run. Clock speed is an estimate: nextpnr-xilinx placed and routed the chip <!--n:fpga.routed_runs-->3<!--/n--> times with the board's pins, and the slowest result was <!--n:fpga.routed_mhz_lowest-->46<!--/n--> MHz. The design needs 10. That tool's timing model is not the maker's. Deviations from the privileged specification are listed in [decisions.md](docs/decisions.md) under D-036.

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
- **Structured Text** is a second front end onto the same tree: `PROGRAM`, `VAR`, `BOOL`, `INT`, `DINT`, `TIME`, fixed-point `REAL`, `IF`, `CASE`, `FOR`, `WHILE`, direct addresses `%IX`, `%IW`, `%QX`, `%QW`, and the function blocks `TON`, `TOF`, `R_TRIG`, `F_TRIG`, `SR`, `RS`, `CTU`.
- **Structured Text has its own second implementation.** `ref/st_ref.py` runs the control program's tree directly, without going through Basalt. <!--n:st.diff_programs-->4000<!--/n--> generated programs ran for <!--n:st.diff_scans-->36369<!--/n--> scans with random inputs. After every scan the outputs, every variable and every function block field were compared: <!--n:st.diff_values-->1111309<!--/n--> values, <!--n:st.diff_mismatches-->0<!--/n--> mismatches. <!--n:st.diff_trapping_programs-->1117<!--/n--> programs divide by zero, and both sides stop at the same scan and the same source line.
- **It found a bug on its first run.** A `REAL` division by zero stopped the program but blamed line 0, because the check sits in a helper function. It now names the line of the control program.
- **The way out is explicit.** Kernel calls, CSRs, raw memory and assembly functions exist only when the boot ROM or kernel is compiled at machine level. In a control program they are a compile error.
- **Limits.** `INT` is 32 bits, not 16. `REAL` is fixed point with 16 fractional bits. The interpreters and the compiler have one author. Nothing here is proven.

</details>

<details>
<summary><b>Secure boot and kernel</b></summary>

**The boot ROM.** Written in Basalt, runs on the simulated processor.

- **Hash-based signatures.** LMS (RFC 8554) with SHA-256. No number theory to break, and the verifier is only a hash function. The host-side signer reproduces the RFC's test case 2 bit for bit from its private keys. The ROM's verifier code accepts that signature too; that test runs it on the reference model, with the RFC's message in place of the image.
- **What was checked is what runs.** The image is copied to RAM, verified there, and started from there.
- **Tampering is noticed.** <!--n:plinth.changed_images_refused-->405<!--/n--> images with one flipped bit in header, signature or payload: all refused.
- **No way back.** A signed version floor only moves up. A genuine old image is refused, at boot and as an update. The flash holds the floor twice. An update is accepted only when both copies have the new floor, and every start repairs a copy that is damaged or behind. One flipped bit was put into every byte of either copy (<!--n:plinth.floor_damaged_copies-->72<!--/n--> starts), and the power was cut around the writes of both copies and around the repair (<!--n:plinth.floor_power_cuts-->75<!--/n--> cuts): once the new version had run, the old one never ran again.
- **Where it ends.** If the power fails between the two writes *and* the copy just written is damaged before the next start, the update is lost and the old floor still holds. If both copies are damaged, nothing starts. Somebody with a flash programmer can write any floor.
- **Power may fail.** The power was cut at every flash write of an update: before it, after it, and in the middle with part of the bytes written. <!--n:plinth.power_cuts-->294<!--/n--> cuts. <!--n:plinth.power_cuts_old_image-->258<!--/n--> controllers started the old image, <!--n:plinth.power_cuts_new_image-->36<!--/n--> the new one, <!--n:plinth.power_cuts_no_image-->0<!--/n--> none.
- **The flash is locked after boot.** Updates need the key switch and run inside the ROM. Before the ROM starts the image it locks the flash's chip select until the next reset. That lock is proven on the gates (`C21-lock`).
- **This README was wrong about that once.** It said no task had a path to the flash. The control task owns the SPI bus, because the sensor converter is on it, and the flash is on the same bus. A review found it. The lock is the fix, and a control task that erases the flash is now a case of the defensive suite: without the lock the controller never starts again.
- **Bugs found on the way.** An update could have overwritten the only image that still worked (found in review). A reset during an erase left the flash busy, so the next erase was ignored (found by the power-cut test). Both are fixed and have a test.
- **Boot time:** <!--n:rig.boot_cycles-->12757219<!--/n--> cycles for a <!--n:rig.image_bytes-->11476<!--/n--> byte image, most of it hashing.

**The kernel.** A fixed frame of <!--n:strata.frame_cycles-->100000<!--/n--> cycles, cut into fixed slots. The timer ends every slot. The tables are generated at build time; nothing is created at run time.

- **No jitter, measured.** The kernel takes over <!--n:strata.margin_cycles-->4000<!--/n--> cycles before a slot ends, does its work, then waits for the exact cycle with a computed jump into a row of `nop`s. Beside <!--n:strata.jitter_guests-->11<!--/n--> kinds of bad neighbour (endless loops, endless kernel calls, crashes in every frame) the control task started on the same cycle of every frame: worst jitter <!--n:strata.jitter_worst_cycles-->0<!--/n--> cycles over <!--n:strata.jitter_starts_measured-->1067<!--/n--> starts. In separate short runs beside the same neighbours the kernel was ready at least <!--n:strata.least_slack_cycles-->3093<!--/n--> cycles early. This is measured, not guaranteed.
- **Isolation, attacked.** <!--n:strata.single_step_attacks-->23<!--/n--> single-step attacks (read the control task, write the outputs, serve the watchdog, retag memory) each end in the expected fault. <!--n:strata.random_guests-->400<!--/n--> tasks made of random machine code caused <!--n:strata.random_guest_faults-->2000<!--/n--> faults and reached <!--n:strata.random_guest_escapes-->0<!--/n--> words outside their own memory.
- **Not a confused deputy.** The kernel copies messages with the task's own rights (`mstatus.MPRV`). <!--n:strata.deputy_calls_refused-->18<!--/n--> kernel calls with somebody else's address, a wrong length or a wrong channel: all refused.
- **Two locks.** With PMP compiled out, tags alone stop the attack. With tags compiled out, PMP does. With both out, the attack works, and a test shows that too.
- **Failing safe.** If the control task crashes, the kernel stops the machine. If it hangs, the watchdog does, <!--n:strata.hang_to_safe_cycles-->150247<!--/n--> cycles after the start of the scan that hung. Either way the outputs show the safe word.
- **Limits.** The kernel is tested, not proven. Tasks share one processor, so timing could carry information between them; side channels are out of scope. The test key in this repo is public and protects nothing.

</details>

<details>
<summary><b>The field bus: Modbus RTU</b></summary>

The controller is master on the RS-485 pins: 19200 baud, even parity. Two stations answer, bit by bit. The intake says where valve V-101 stands. The operator panel says how much chlorine is wanted, and shows levels and alarms.

- **Written from the two Modbus documents.** The request and reply examples and the CRC tables were copied out of the PDFs by a script, and the code is tested against them.
- **One right reply, and nothing else.** <!--n:modbus.replies_refused-->34955<!--/n--> damaged, cut, stretched, misaddressed and invented replies were refused, <!--n:modbus.replies_accepted-->5045<!--/n--> right ones accepted, <!--n:modbus.wrongly_accepted-->0<!--/n--> mistakes. The test rebuilds the one frame that would be right and compares bytes. With any single check taken out of the code, the test fails.
- **On the wire.** <!--n:modbus_wire.kinds-->16<!--/n--> kinds of malformed reply, <!--n:modbus_wire.malformed_replies-->908<!--/n--> in all, each carrying a tempting value. Values that reached the control program: <!--n:modbus_wire.reached_control-->0<!--/n-->.
- **Silence inside a frame.** The standard wants a frame with a pause of more than 1.5 characters thrown away. Only the receiver can see that pause, so the UART marks the character behind it.
- **If the bus is lost** the alarm comes on and the plant runs on with the last good target.

</details>

## Every claim, with its evidence

Every security claim has an ID, and a link to the test or proof behind it before its status leaves `planned`.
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
| C8 | Every UNSAT result used in a proof is accepted by the separate certificate checker | own-check | own-check(<!--n:proofs.unsat_results_checked-->23<!--/n-->) | [properties](crates/proofs/src/lib.rs), [prove.rs](crates/proofs/tests/prove.rs), [proofs.json](results/proofs.json) |
| C9 | Compiled programs behave as the independent interpreter says; out-of-bounds access always traps | tested | tested(<!--n:basalt.diff_programs-->4000<!--/n--> Basalt, <!--n:st.diff_programs-->4000<!--/n--> Structured Text) | [differential.rs](crates/basalt/tests/differential.rs), [interpreter](ref/basalt_ref.py), [basalt.json](results/basalt.json), [st_differential.rs](crates/basalt/tests/st_differential.rs), [ST interpreter](ref/st_ref.py), [st.json](results/st.json) |
| C10 | The boot ROM runs only images with a valid LMS signature under the ROM public key | tested | tested(<!--n:plinth.changed_images_refused-->405<!--/n--> changed images) | [boot.rs](crates/firmware/tests/boot.rs), [plinth.bas](fw/plinth.bas), [plinth.json](results/plinth.json) |
| C11 | An image older than the stored version floor is rejected | tested | tested(<!--n:plinth.old_images_refused-->5<!--/n--> old images, <!--n:plinth.floor_damaged_copies-->72<!--/n--> damaged control blocks, <!--n:plinth.floor_power_cuts-->75<!--/n--> power cuts) | [boot.rs](crates/firmware/tests/boot.rs), [plinth.bas](fw/plinth.bas), [plinth.json](results/plinth.json) |
| C12 | An update interrupted by power loss at any flash write still boots a valid image | tested | tested(<!--n:plinth.power_cuts-->294<!--/n--> power cuts) | [boot.rs](crates/firmware/tests/boot.rs), [plinth.bas](fw/plinth.bas), [plinth.json](results/plinth.json) |
| C13 | A task cannot read or write another task's memory or devices | tested | tested(<!--n:strata.single_step_attacks-->23<!--/n--> directed attacks, <!--n:strata.random_guests-->400<!--/n--> random guests) | [kernel.rs](crates/firmware/tests/kernel.rs), [strata.bas](fw/strata.bas), [strata.json](results/strata.json) |
| C14 | A crashed or stuck non-control task does not delay the control task | measured | measured(<!--n:strata.jitter_worst_cycles-->0<!--/n--> cycles worst jitter over <!--n:strata.jitter_starts_measured-->1067<!--/n--> starts) | [kernel.rs](crates/firmware/tests/kernel.rs), [strata.bas](fw/strata.bas), [strata.json](results/strata.json) |
| C15 | Malformed Modbus RTU frames are rejected and never reach control logic | tested | tested(<!--n:modbus.replies_refused-->34955<!--/n--> replies judged, <!--n:modbus_wire.malformed_replies-->908<!--/n--> on the wire) | [modbus.rs](crates/firmware/tests/modbus.rs), [on the wire](crates/rig/tests/modbus.rs), [modbus.bas](fw/modbus.bas), [modbus.json](results/modbus.json), [modbus_wire.json](results/modbus_wire.json) |
| C16 | A level transmitter that breaks, sticks or jumps stops the pumps and valves that depend on it | tested | tested(<!--n:sensors.tested-->19<!--/n--> sensor faults, <!--n:sensors.missed-->4<!--/n--> missed: slow drift and chlorine meter) | [control.rs](crates/cistern/tests/control.rs), [defence.rs](crates/rig/tests/defence.rs), [sensors.json](results/sensors.json) |
| C17 | Random bit flips: outcome distribution is published, including silent corruption | measured | measured(<!--n:bitflips.flips_each-->600<!--/n--> flips each in memory and registers, both builds) | [bitflips.rs](crates/rig/tests/bitflips.rs), [bitflips.json](results/bitflips.json) |
| C18 | Every hop of the valve-to-copper trace is re-derived from recorded run data | tested | tested(<!--n:microscope.events_traced-->66<!--/n--> commands from plant to pin, <!--n:microscope.events_failed-->0<!--/n--> failed; <!--n:copper.nets_walked-->25<!--/n--> nets of copper walked from pin to terminal, <!--n:copper.nets_broken-->0<!--/n--> broken) | [trace.rs](crates/microscope/tests/trace.rs), [board.rs](crates/microscope/tests/board.rs), [microscope.json](results/microscope.json), [copper.json](results/copper.json), [journey.json](results/journey.json) |
| C19 | The board is 100% routed and clean in the repo's own checker | own-check | own-check(<!--n:board.routed-->355<!--/n--> of <!--n:board.connections-->355<!--/n--> connections, <!--n:board.copper_errors-->0<!--/n--> errors) | [pcb_check.py](board/tools/pcb_check.py), [REPORT.md](board/REPORT.md), [board.json](results/board.json), [kicad.json](results/kicad.json) |
| C20 | User mode gains machine privilege only through a trap, which continues at the handler address | proven | proven | [properties](crates/proofs/src/lib.rs), [prove.rs](crates/proofs/tests/prove.rs), [proofs.json](results/proofs.json) |
| C21 | Once the boot ROM has locked it, nothing can select the flash before the next reset | proven | proven | [properties](crates/proofs/src/lib.rs), [prove.rs](crates/proofs/tests/prove.rs), [proofs.json](results/proofs.json), [defence.rs](crates/rig/tests/defence.rs), [plinth.bas](fw/plinth.bas) |

## Run it

```
scripts/demo.sh           # the live demo at http://127.0.0.1:7432/
scripts/check.sh --fast   # every test at a small size, a few minutes
scripts/check.sh          # every test at full size; rewrites results/, the numbers here and the figures
```

`check.sh` tests the hardware language, compares the processor with its reference model, proves the security properties, runs the mutation campaign, compares the compiler with its interpreters, attacks the kernel, cuts the power during updates, runs the defensive suite, traces valve commands and rebuilds the board files. Then it checks this document: every claim, link, number and figure.

Requirements: Rust (stable, host target only), Python 3.12, bash. Nothing else. No RISC-V toolchain, no Yosys, no Verilator, no KiCad. (KiCad is needed only to repeat its own checks: `board/tools/kicad_check.py`. `scripts/fpga.py` uses Yosys, Verilator, Icarus Verilog and nextpnr-xilinx if they are installed. The renders also need Node and a Chromium.)
That is the point: the tools are in the repo.

## Honest limits

- **Own tools checking own work.** The simulator, the solver, the proof checker and the copper checker were all written here, by one author. That is weaker than independent verification. The mitigations are separation (a second implementation for each critical tool) and published escape rates. They reduce the risk. They do not remove it.
- **Everything is simulated.** Every number about the running controller was measured on this repo's own simulator. Open FPGA tools have placed and routed the chip, but no FPGA has run it. No Vivado, no timing closure, no physical board, no official RISC-V compliance suite. Each stays pending until someone runs it. If you can: [fpga/README.md](fpga/README.md).
- **The board is a design.** It is routed and passes KiCad's checks. It has not been made, powered or measured, and nobody else has reviewed it. Its relay is a second way to switch off, not a certified safety function.
- **Not a product.** OBELISK is not certified for anything, has had no independent security review and is not ready for a real plant.
- **Threat model is finite.** Physical attacks, side channels, fault injection by glitching and a stolen signing key are out of scope. One consequence: the version floor is stored with a hash, not a signature, so someone who can write the flash chip itself can lower it. The list is in [docs/architecture.md](docs/architecture.md#16-threat-model).
- **Modbus has no locks.** The protocol has no passwords and no signatures. Somebody on the cable who sends a perfect frame at the right moment is believed. The control program limits the damage: a chlorine target outside 0.2 to 0.8 mg/l is ignored.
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
| [fpga/](fpga/README.md) | The way to a real FPGA: top module, testbench, Vivado script, and what is asked of an FPGA engineer |
| `ref/` | The independent Basalt and Structured Text interpreters and program generators, in Python |
| `crates/kit` | Shared random numbers and JSON |
| `fw/` | Boot ROM, kernel and task runtimes in Basalt; the plant's control program in Structured Text |
| `web/` | Microscope front end, plain JavaScript |
| `board/` | The board: one source in `board/tools/design.py`, and everything made from it |
| `crates/microscope` | Live run, replay and trace, local web server |
| `results/` | Machine-written result files. The only source of the numbers and figures in this README |
| `scripts/` | `check.sh`, the number and table fillers, the figure drawer, the size counter |

</details>

Built by lumidren.
