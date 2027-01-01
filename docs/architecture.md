# OBELISK architecture

This is the contract every layer is built against. It was written before any code.
Where the implementation later differs, this file is changed in the same commit and the reason goes in [decisions.md](decisions.md).

Status words used here: **planned** (not built), **built** (exists and its tests pass). At milestone 0 everything is planned.

---

## 1. Principles

1. **One source per fact.** The hardware has one design source. The board has one design source. Numbers come from result files. Nothing is entered twice.
2. **Every artifact carries its origin.** A signal knows the source line that created it. An instruction knows the control line it came from. A trace segment knows its net. The demo is a chain of these lookups.
3. **Second implementations for critical tools.** The processor has an independent reference model. The compiler has an independent interpreter. The solver has an independent checker.
4. **Strength is stated exactly.** proven, bounded(N), tested(n), measured, own-check. Defined in [section 17](#17-claims).
5. **Protections are removable at build time, never at run time.** The baseline for comparison is a different build of the same source, not a switch an attacker could reach.
6. **No dependencies.** Rust standard library only. Python standard library only. Plain JavaScript.

---

## 2. Layer stack

| Layer | Name | Written in | Consumes | Produces |
|-------|------|-----------|----------|----------|
| Hardware language | `quarry` | Rust | Design description (Rust code) | Design IR, fast simulator, gate netlist, Verilog, waveforms, Rust source of the design |
| Compiled simulator | `flint` | Rust, generated | The `menhir` design | The SoC as native code |
| Processor and SoC | `menhir` | Rust on `quarry` | Parameters (tags on/off, PMP on/off, sizes) | A `quarry` design |
| Reference model | `iss` | Rust, no shared code with `menhir` | Memory image | Retire trace |
| Proofs | `plumb`, `plumbcheck` | Rust | Gate netlist, property | Verdict, certificate, counterexample waveform |
| Compiler | `basalt` (+ `st` front end) | Rust | Basalt or Structured Text source | Linked image, source map, listing |
| Reference interpreter | `ref/` | Python | The same source text | Expected outputs |
| Boot ROM | `plinth` | Basalt | Flash contents | Verified image in RAM, or halt |
| Kernel | `strata` | Basalt, small assembly entry stubs | Task table | Scheduled, isolated tasks |
| Plant | `cistern` | Rust | Pin and bus activity of the SoC | Sensor values, valve events |
| Board | `OBELISK-1` | Python generators | One board design source | Schematic, layout, BOM, KiCad files, renders, pin map |
| Microscope | `microscope` | Rust server, plain JavaScript | All of the above | The demo |

---

## 3. Interfaces between layers

Each interface is a data format with one writer. Formats are plain and versioned.

| Interface | Writer | Readers | Content |
|-----------|--------|---------|---------|
| Design IR | `quarry` | simulators, netlist builder, Verilog emitter | Typed word-level nodes, registers, memories, ports. Every node has a name, a module path and a source location (file, line, column) |
| Gate netlist | `quarry` | gate simulator, `plumb`, microscope | AND, OR, XOR, NOT, MUX, constant, flip-flop, memory port. Every gate links back to the IR node it came from |
| Verilog | `quarry` | `quarry` parser (round trip), Verilator, Icarus Verilog, Yosys | Synthesizable Verilog-2001 subset, one flat module, one operator per `assign`, explicit widths |
| Waveform | simulators | microscope, tests | Per cycle values for selected signals, with source locations |
| Retire trace | `menhir` simulation and `iss` | lockstep comparer, microscope | Per retired instruction: cycle, pc, instruction word, register write, memory access, trap |
| Image | `basalt` linker | boot ROM, simulators, signing tool | Header, code, data, entry point |
| Source map | `basalt` | microscope, tests | Instruction address to source file, line, column and statement kind |
| Signed image | signing tool | boot ROM | Image header, payload hash, LMS signature |
| Pin map | board generator | microscope, Verilog constraints | SoC port to FPGA pin to module pin to board net |
| Layout | board generator | checker, renderer, microscope | Nets, pads, routed segments, vias, layers |
| Result files | every test runner | `scripts/numbers.py` | JSON in `results/`, one file per runner |

---

## 4. The SoC

```
                +--------------------------------------------------+
                |                     menhir                       |
   clk, rst --> |  IF -> ID -> EX -> MEM -> WB      CSRs  PMP  TAG  |
                +-----+----------------------+---------------------+
                      | fetch port           | data port
          +-----------+-----+      +---------+----------------------------+
          | ROM 32 x N      |      | RAM 36 x N  (32 data + 4 tag bits)   |
          +-----------------+      +--------------------------------------+
                                             |
     +--------+-------+-------+------+-------+------+--------+---------+
     | SYSCTL | UART0 | TIMER | WDT  | GPIO  | SPI0 | RS485  | OUT     |
     +--------+-------+-------+--+---+-------+------+--------+----+----+
                                 | expired                         |
                                 +---------> safe-state latch ---->+--> output pins
```

### 4.1 Memory map

| Range | Size | Region | Notes |
|-------|------|--------|-------|
| `0x0000_0000` to `0x0000_FFFF` | 64 KiB reserved | Boot ROM | Read and execute. Tag is the constant 0 (kernel). Real size reported by the build |
| `0x1000_0000` to `0x1000_00FF` | 256 B | SYSCTL | Identification, status (safe state, key switch), device owner tags and their lock, HALT latch |
| `0x1000_0100` to `0x1000_01FF` | 256 B | UART0 | Console, with transmit and receive FIFOs |
| `0x1000_0200` to `0x1000_02FF` | 256 B | TIMER | 64-bit `mtime`, `mtimecmp` |
| `0x1000_0300` to `0x1000_03FF` | 256 B | WDT | Watchdog, lockable |
| `0x1000_0400` to `0x1000_04FF` | 256 B | GPIO | Digital inputs, status LEDs |
| `0x1000_0500` to `0x1000_05FF` | 256 B | SPI0 | Flash and ADC, separate chip selects |
| `0x1000_0600` to `0x1000_06FF` | 256 B | RS485 | UART with 256-character FIFOs, parity, driver enable, a frame-gap flag and a mark on torn frames |
| `0x1000_0700` to `0x1000_07FF` | 256 B | OUT | Safe output block |
| `0x8000_0000` to `0x8001_FFFF` | 128 KiB | RAM | Tagged. Size is a build parameter and must fit the block RAM of the chosen FPGA module |

Any other address raises an access fault. Device registers are 32 bits wide and word aligned; a byte or half-word access to a device is an access fault. Register layouts are in the comments of `crates/menhir/src/periph.rs` and exercised by `crates/menhir/tests/devices.rs`.

### 4.2 Clock

One clock, one synchronous reset. `CLK_HZ` is a build parameter. Simulation uses 10 MHz as a placeholder.
The module has 50 MHz; `fpga/obelisk_top.v` makes 10 MHz of them and releases the reset cleanly. nextpnr-xilinx estimates <!--n:fpga.routed_mhz_lowest-->46<!--/n--> MHz at least. Vivado's answer is **pending**.

---

## 5. Instruction set

- **RV32I** base integer set, all 32-bit encodings. `FENCE` executes as a no-op.
- **M** extension: `MUL MULH MULHSU MULHU DIV DIVU REM REMU`, with the results the specification defines for division by zero and overflow.
- **Zicsr**: `CSRRW CSRRS CSRRC CSRRWI CSRRSI CSRRCI`.
- **Privileged**: `MRET`, `WFI`, `ECALL`, `EBREAK`. Machine and user modes. No supervisor mode.
- Not implemented: compressed instructions, atomics, floating point, vectored interrupts, debug mode.

### 5.1 CSRs

| Address | Name | Notes |
|---------|------|-------|
| `0x300` | `mstatus` | `MIE`, `MPIE`, `MPP` (only M and U are legal), `MPRV`; `TW` reads 1 |
| `0x301` | `misa` | Read only: RV32IM plus the user-mode bit |
| `0x304` | `mie` | `MTIE`, `MEIE` |
| `0x305` | `mtvec` | Direct mode only |
| `0x340` | `mscratch` | |
| `0x341` | `mepc` | |
| `0x342` | `mcause` | |
| `0x343` | `mtval` | Faulting address or instruction |
| `0x344` | `mip` | `MTIP`, `MEIP`, read only |
| `0x3A0` | `pmpcfg0` | Four PMP entries |
| `0x3B0` to `0x3B3` | `pmpaddr0..3` | |
| `0xB00`, `0xB80` | `mcycle`, `mcycleh` | Writes are ignored |
| `0xB02`, `0xB82` | `minstret`, `minstreth` | Writes are ignored |
| `0xF11` to `0xF14` | vendor, arch, imp, hart IDs | Read as zero |
| `0x7C0` | `mtag` | Custom. See [section 7](#7-tag-rules) |

A CSR access from user mode, or to an unimplemented CSR, is an illegal instruction. The deviations from the privileged specification are listed in decision D-036.

### 5.2 Traps

| Cause | Meaning |
|-------|---------|
| 0 | Instruction address misaligned |
| 1 | Instruction access fault (PMP or unmapped) |
| 2 | Illegal instruction |
| 3 | Breakpoint |
| 4 | Load address misaligned |
| 5 | Load access fault |
| 6 | Store address misaligned |
| 7 | Store access fault |
| 8 | Environment call from user mode |
| 11 | Environment call from machine mode |
| 24 | **Tag fault on fetch** (custom) |
| 25 | **Tag fault on load** (custom) |
| 26 | **Tag fault on store** (custom) |
| interrupt 7 | Machine timer |
| interrupt 11 | Machine external (UART0 and RS485 receive, each off by default) |

Traps are precise. When two faults apply to one access the order is: misaligned, then access fault, then tag fault.

---

## 6. Pipeline

Five stages: fetch, decode, execute, memory, write-back.

- Memories are synchronous-read, as FPGA block RAM is. The fetch address is presented one cycle before decode. The data address is presented in execute and the word, with its tag, arrives in memory stage.
- Full forwarding into execute. One stall cycle for load-use.
- Branches and jumps resolve in execute. A taken branch costs two cycles.
- Multiply and divide run in a shared sequential unit and stall the pipeline while busy.
- Stores write in the memory stage. The tag and PMP verdict for the same word is known in that stage, so the write enable is gated in the same cycle. This is what makes C1 and C2 provable as properties of one stage.
- Traps are taken from the memory stage. Younger instructions are squashed before they can write anything.
- The memory stage never stalls and is the only place anything commits. A CSR instruction or a `FENCE` commits there and then restarts the pipeline behind it.
- Code that writes code must execute `FENCE.I` before running it.

Cycle counts per instruction class are measured, not assumed, and published by the lockstep runner.

---

## 7. Tag rules

`T(w)` is the 4-bit tag of a word. `O` is the current owner, held in `mtag[3:0]`.

| Rule | Statement |
|------|-----------|
| T1 | Every RAM word has a tag. ROM words have the constant tag 0. Each device slot has a tag held in SYSCTL |
| T2 | Tag 0 is the kernel. Tags 1 to 14 are tasks. Tag 15 is shared read-only |
| T3 | Machine mode is not tag checked, unless `mstatus.MPRV` selects user privilege for data accesses; then rules T4 and T5 apply to the kernel too |
| T4 | User-mode load: allowed if `T(w) == O` and `T(w)` is a task tag (1 to 14), or if `T(w) == 15` |
| T5 | User-mode store: allowed only if `T(w) == O` and `T(w)` is a task tag (1 to 14) |
| T6 | User-mode fetch: as for a load |
| T6a | Tags 0 and 15 are never owned: an owner register holding 0 or 15 grants user mode nothing beyond reading shared words |
| T7 | A violation raises cause 24, 25 or 26 with the address in `mtval`. Nothing commits: no RAM write, no register write, no device side effect |
| T8 | Tags change only by a store at machine privilege while `mtag.RETAG` is set. The stored word gets tag `mtag.STAG`. Any other store keeps the tag |
| T9 | User mode cannot read or write `mtag`, cannot write SYSCTL device tags, and has no instruction that reads a tag. SYSCTL's own slot tag is the constant 0 |
| T10 | Checks are per 32-bit word. A byte or half-word access is checked against the tag of the word that contains it |

`mtag` layout: bits 3:0 `OWNER`, bits 7:4 `STAG`, bit 8 `RETAG`. Other bits read zero.

Tags complement PMP. PMP gives each task coarse regions with read, write and execute permissions. Tags give per-word ownership that follows the data, at no cost in PMP entries.

**Cost.** Measured as the netlist difference between the tagged and untagged builds: <!--n:menhir.tags_gates-->138<!--/n--> gates, <!--n:menhir.tags_flip_flops-->13<!--/n--> flip-flops, <!--n:menhir.tags_memory_bits-->131072<!--/n--> memory bits. Extra clock cycles: <!--n:menhir.tags_extra_cycles-->0<!--/n-->, checked by running the same programs on both builds.

**Limits.** Tags are not capabilities. They stop a task touching words it does not own. They do not stop a task misusing words it does own. Sixteen tag values means at most fourteen isolated tasks.

---

## 8. PMP

Four entries, following the RISC-V privileged specification: `OFF`, `TOR`, `NA4`, `NAPOT`, with `R`, `W`, `X` and lock bits.
Machine mode passes unless an entry is locked. User mode needs a matching entry. Granularity is 4 bytes.

---

## 9. Watchdog and safe output block

- **WDT.** A down counter clocked by the system clock. Software reloads it by writing a key value. A lock bit freezes the period and the enable until reset. On reaching zero it sets `expired`, which is sticky until reset. Every accepted reload toggles a heartbeat pin for the external hardware watchdog.
- **OUT.** Holds the digital output word and a safe-state word. The pins show the output word while the system is healthy, and the safe-state word from the clock edge at which `expired` or the HALT latch is set. The safe-state word is written once and locked.
- **On the board** an external hardware watchdog and a relay give a second, independent path to the safe state that does not depend on the FPGA at all.

---

## 10. Boot chain

1. Reset enters the boot ROM in machine mode.
2. The ROM reads two copies of the boot control block from SPI flash. Each has a sequence number and a checksum. The newest valid copy wins. If the other copy is damaged or older it is rewritten from the winner before anything else happens, so that a version floor is never held by one copy alone while an image runs.
3. The ROM picks the active slot, reads the image header, checks its version against the floor in the control block, copies the payload to RAM and verifies the LMS signature (RFC 8554, SHA-256) over header and payload there, against the public key built into the ROM.
4. On failure it tries the other slot. If both fail it halts with outputs in the safe state. The halt code names the reason for each slot.
5. On success it jumps to the kernel, which sets the tags and locks what must be locked.

An update happens inside the ROM, only with the key switch on, over the console. No task can write the flash: the control task owns the SPI bus that the flash shares with the sensor converter, so the ROM locks the flash's chip select before it starts the image, until the next reset (claim C21). The ROM writes the slot that is not in use (or the active one if that is damaged), verifies it from flash, then replaces the older copy of the boot control block, and after it the other copy. Only then is the update accepted. The new image must be newer than the active one. Its signed header may raise the version floor; nothing lowers it. Power loss at any single flash write leaves at least one valid block and one valid slot. That is tested by cutting power at every write of the update in simulation.

**Limit.** If the power fails between the two control block writes and the copy just written is also damaged before the next start, the update is lost and the old floor still holds: the new version has not run yet at that point. If both copies are damaged nothing starts.

The version floor lives in SPI flash. It resists the update channel. It does not resist someone with a flash programmer and physical access, which is out of scope.

---

## 11. Kernel

- A separation kernel in machine mode. Tasks run in user mode, each with its own tag and PMP view.
- A fixed major frame split into fixed slots, compiled into a table. The timer interrupt ends every slot whether or not the task is done.
- Message passing through fixed-size mailboxes copied by the kernel. No shared writable memory. No dynamic memory. No task creation at run time.
- Tasks: control (the Structured Text program), comm (Modbus RTU master), diagnostics.
- The kernel takes over a fixed margin before each slot ends. It then waits for the exact start cycle of the next slot, so the varying length of its own work does not show.
- A crashed task starts again from its entry point in its next slot. A crashed control task stops the machine in the safe state.
- Kernel calls: yield, send, receive, info. A message replaces the one before it; nobody waits for anybody.
- The kernel services the watchdog only when the control task finished its scan inside its slot.
- Control-loop jitter is published as the worst observed value in clock cycles. It is **measured**, never guaranteed.

---

## 12. Languages

**Basalt.** Statically typed. Integers `u32`, `i32`, `u8`, booleans, fixed-size arrays, functions; arrays are passed as slices that exist only as parameters. Arithmetic wraps and that is defined. Every array index is bounds checked. Division by zero traps. Every variable starts at zero. Memory-mapped registers are declared, not cast from integers. No undefined behaviour means every program has exactly one meaning, and the reference interpreter implements that meaning independently. Structs are not implemented. Kernel calls, CSRs, raw memory and assembly functions exist only at a level chosen when compiling: tasks may make kernel calls, the boot ROM and the kernel may use all of it. The rules are the header of `crates/basalt/src/check.rs`.

**Structured Text.** A subset of IEC 61131-3: `PROGRAM`, `VAR` blocks, `BOOL`, `INT` and `DINT` (both 32 bits), `TIME`, `REAL` as fixed point with 16 fractional bits, `IF`, `CASE`, `FOR`, `WHILE`, the function blocks `TON`, `TOF`, `R_TRIG`, `F_TRIG`, `SR`, `RS`, `CTU`, and direct I/O addresses. It is lowered onto the Basalt syntax tree and compiles through the same checker and back end.

**Scan semantics.** Inputs are sampled at the start of a scan. The program writes an output image in its own memory. Outputs are committed once at the end of the scan.

---

## 13. Plant and fieldbus

A small water treatment train: raw water intake, a dosing stage, a clear well, distribution.
Tanks obey mass balance. Pumps follow a pump curve against head. Valves have travel time. Sensors have range, noise and lag.

The controller is meant to reach the plant two ways, as a real PLC does. Both are built:

- **Hard-wired I/O** on the board: digital outputs, digital inputs, 4-20 mA inputs through an SPI ADC.
- **Modbus RTU** over RS-485, 19200 baud, even parity, to two stations inside the plant simulation. The controller is the master. Frames travel bit by bit through the simulated UART pins.

| Station | Registers | Content |
|---------|-----------|---------|
| 1, intake | input 0, 1 | position of V-101 in thousandths, river level in mm |
| 2, operator panel | holding 0 | wanted chlorine in 0.01 mg/l |
| | holding 16 to 20 | display: both levels, chlorine, outputs, what is wrong |

The communication task asks one question at a time, looks at the bus once per frame and never waits for it. A reply reaches the control task only after every check in `fw/modbus.bas`: receiver errors, length, CRC, station, function, byte count or echo. Three unanswered questions in a row mark a station as lost.

Plant time is compressed ten to one: the control program counts 100 ms per 10 ms frame, so that a tank fills while you watch. The factor is `SCAN_MS` against `FRAME` in `crates/firmware/src/product.rs`.

The analog converter is modelled as an MCP3208 on SPI, 21.9 mA at full scale: the 3.000 V reference of the board across 137 ohm. Transmitters send 4-20 mA; less than 3.6 or more than 21 mA counts as a broken wire or a short circuit.

---

## 14. Board

OBELISK-1, 164 x 142 mm, four layers, on a carrier for DIN rail. Designed and routed, not built. One source: `board/tools/design.py`.

| Part of it | How |
|------------|-----|
| Chip | QMTECH XC7A100T core board, plugged in on two 2 x 32 strips. 50 MHz oscillator, 3.3 V pins. Chosen from its manual and schematic, decision D-099 |
| Block RAM | <!--n:fit.blocks_used-->80<!--/n--> of <!--n:fit.blocks_there-->135<!--/n--> blocks: two copies of the tagged memory, one for instructions and one for data, and the ROM |
| Supply | 24 V, fuse, surge clamp, series diode; one 5 V converter for the module, one for the rest; 3.3 V for the peripherals |
| Outputs | six, isolated, 100 mA to 0 V. `out_pins[0..3]` valve and pumps, `[4]` alarm, `[5]` spare |
| Inputs | four, isolated, 24 V. `gpio_in[0]` start, `[1]` reset |
| Loops | eight, 4 to 20 mA across 137 ohm, not isolated, MCP3208 against 3.000 V |
| Field bus | RS-485, isolated, termination by jumper, receiver off while sending |
| Safe state | relay in the supply of the outputs, held by the edges of `wdt_heartbeat` and by `healthy`; its resting contact switches the alarm on |
| Flash, key, console | SPI flash, key switch on `key`, 3.3 V serial header |

Three circuits share no copper: LOGIC, FIELD and BUS. The gap is at least 3 mm.
For every part the source of its pinout is in `board/bom.csv`, with what is still open.

---

## 15. Trace model

The demo follows one valve event down seven hops. Each hop is a lookup, and the table names the artifact it reads.

| Hop | From | To | Looked up in |
|-----|------|----|--------------|
| 1 | Valve event in the plant | The pin or bus frame that commanded it | Plant event log |
| 2 | Pin change | The register bit that drives the pin, and the cycle it changed | Waveform, pin map |
| 3 | Register write | The instruction that wrote it | Retire trace |
| 4 | That instruction's data | The earlier stores the value was computed from | Dataflow shadow (below) |
| 5 | The originating store | The Structured Text line | Source map |
| 6 | The instruction and cycle | Its path through the pipeline, and the flip-flop and fan-in cone that latched the bit | Waveform of a replayed window, gate netlist |
| 7 | The pin | The module pin, the net and its copper segments | Pin map, layout |

**Dataflow shadow.** Beside the simulator runs a recorder that is not part of the hardware. For each register it remembers which memory words its value was loaded or computed from. For each store it records an event: cycle, pc, address, value and those source events. Walking these events backwards from a device write leads to the control statement that produced the value.

**Replay.** The live run keeps periodic checkpoints. The cycle-level and gate-level views of a past event are rebuilt by replaying from the nearest checkpoint with full tracing. The simulation is deterministic, and a test asserts that a replay reproduces the original retire trace exactly.

---

## 16. Threat model

**Assets.** Correct control of the plant outputs. The ability to reach the safe state. The integrity of the firmware.

**Attackers and faults in scope**

| ID | Capability |
|----|------------|
| A1 | Sends arbitrary bytes on the RS-485 bus, including malformed, oversized and replayed Modbus frames |
| A2 | Supplies update images, including modified images and genuine old images, without the signing key |
| A3 | Runs arbitrary user-mode code inside a non-control task and tries to reach the control task or the kernel: writes outside its memory, never yields, crashes |
| A4 | Environment: power loss at any moment, a sensor stuck or reporting false values, random single-bit flips in RAM and registers |

**Out of scope**

- Physical access: probing, a flash programmer, glitching, removing the module.
- Side channels of every kind, including timing.
- A stolen or leaked signing key. Only marked test keys exist here.
- Trojans in the FPGA, its bitstream tools or the module.
- Bugs in machine-mode code beyond what the tests reach. The kernel is trusted, small and tested. It is not proven.
- Jamming the bus. It is detected as a communication loss. It cannot be prevented.
- Forged frames that are perfect: right station, function, length, CRC and moment. Modbus RTU has no authentication. The control program limits what such a frame can do: a chlorine target outside 0.2 to 0.8 mg/l is ignored.
- Functional-safety or security certification of any kind.

**Self-verification risk.** The tools that check the design were written alongside the design. A shared misunderstanding could pass both. Independent reference models and published mutation scores reduce this. Only outside review removes it.

---

## 17. Claims

Strength vocabulary:

- **proven**: true in every reachable state for all time. Shown by induction on the gate netlist. The UNSAT results are accepted by the separate checker.
- **bounded(N)**: true for the first N cycles from reset. Certificate checked.
- **tested(n)**: held on n cases. Not a proof.
- **measured**: an observed value. Not a guarantee.
- **own-check**: checked only by a tool in this repo.

Proofs abstract memories. RAM is modelled by one word at an arbitrary address, whose contents follow the write ports exactly; every other read returns an unconstrained value. Both are over-approximations, so a proof on the abstraction is a proof on the design. The properties, restated from sections 7 and 8 at the interfaces of the design, are in `crates/proofs/src/lib.rs`. Each is proven by induction; most hold from any state at all.

| ID | Claim | Target strength | Status | Evidence |
|----|-------|-----------------|--------|----------|
| C1 | User mode cannot write memory that PMP does not grant write access to | proven | proven | [properties](../crates/proofs/src/lib.rs), [prove.rs](../crates/proofs/tests/prove.rs), [proofs.json](../results/proofs.json) |
| C2 | A tag-violating access never commits: no RAM write, no register write, no device side effect | proven | proven | [properties](../crates/proofs/src/lib.rs), [prove.rs](../crates/proofs/tests/prove.rs), [proofs.json](../results/proofs.json) |
| C3 | User mode cannot change any memory tag, the owner register or a device owner tag | proven | proven | [properties](../crates/proofs/src/lib.rs), [prove.rs](../crates/proofs/tests/prove.rs), [proofs.json](../results/proofs.json) |
| C4 | After a watchdog timeout the outputs equal the safe state on the next clock edge and stay there until reset | proven | proven | [properties](../crates/proofs/src/lib.rs), [prove.rs](../crates/proofs/tests/prove.rs), [proofs.json](../results/proofs.json) |
| C5 | Once locked, the watchdog cannot be stopped, slowed or reloaded with a longer period before reset | proven | proven | [properties](../crates/proofs/src/lib.rs), [prove.rs](../crates/proofs/tests/prove.rs), [proofs.json](../results/proofs.json) |
| C6 | The pipeline executes RV32IM and the privileged subset exactly as the reference model does | tested | tested(<!--n:menhir.lockstep_instructions-->10000635<!--/n-->) | [random.rs](../crates/menhir/tests/random.rs), [directed.rs](../crates/menhir/tests/directed.rs), [menhir.json](../results/menhir.json) |
| C7 | Fast simulation, gate netlist and re-parsed Verilog are the same design | tested | tested(<!--n:quarry.fuzz_designs-->3000<!--/n-->) | [backends.rs](../crates/quarry/tests/backends.rs), [quarry.json](../results/quarry.json) |
| C8 | Every UNSAT result used in a proof is accepted by the separate certificate checker | own-check | own-check(<!--n:proofs.unsat_results_checked-->23<!--/n-->) | [properties](../crates/proofs/src/lib.rs), [prove.rs](../crates/proofs/tests/prove.rs), [proofs.json](../results/proofs.json) |
| C9 | Compiled programs behave as the independent interpreter says; out-of-bounds access always traps | tested | tested(<!--n:basalt.diff_programs-->4000<!--/n--> Basalt, <!--n:st.diff_programs-->4000<!--/n--> Structured Text) | [differential.rs](../crates/basalt/tests/differential.rs), [interpreter](../ref/basalt_ref.py), [basalt.json](../results/basalt.json), [st_differential.rs](../crates/basalt/tests/st_differential.rs), [ST interpreter](../ref/st_ref.py), [st.json](../results/st.json) |
| C10 | The boot ROM runs only images with a valid LMS signature under the ROM public key | tested | tested(<!--n:plinth.changed_images_refused-->405<!--/n--> changed images) | [boot.rs](../crates/firmware/tests/boot.rs), [plinth.bas](../fw/plinth.bas), [plinth.json](../results/plinth.json) |
| C11 | An image older than the stored version floor is rejected | tested | tested(<!--n:plinth.old_images_refused-->5<!--/n--> old images, <!--n:plinth.floor_damaged_copies-->72<!--/n--> damaged control blocks, <!--n:plinth.floor_power_cuts-->75<!--/n--> power cuts) | [boot.rs](../crates/firmware/tests/boot.rs), [plinth.bas](../fw/plinth.bas), [plinth.json](../results/plinth.json) |
| C12 | An update interrupted by power loss at any flash write still boots a valid image | tested | tested(<!--n:plinth.power_cuts-->294<!--/n--> power cuts) | [boot.rs](../crates/firmware/tests/boot.rs), [plinth.bas](../fw/plinth.bas), [plinth.json](../results/plinth.json) |
| C13 | A task cannot read or write another task's memory or devices | tested | tested(<!--n:strata.single_step_attacks-->23<!--/n--> directed attacks, <!--n:strata.random_guests-->400<!--/n--> random guests) | [kernel.rs](../crates/firmware/tests/kernel.rs), [strata.bas](../fw/strata.bas), [strata.json](../results/strata.json) |
| C14 | A crashed or stuck non-control task does not delay the control task | measured | measured(<!--n:strata.jitter_worst_cycles-->0<!--/n--> cycles worst jitter over <!--n:strata.jitter_starts_measured-->1067<!--/n--> starts) | [kernel.rs](../crates/firmware/tests/kernel.rs), [strata.bas](../fw/strata.bas), [strata.json](../results/strata.json) |
| C15 | Malformed Modbus RTU frames are rejected and never reach control logic | tested | tested(<!--n:modbus.replies_refused-->34955<!--/n--> replies judged, <!--n:modbus_wire.malformed_replies-->908<!--/n--> on the wire) | [modbus.rs](../crates/firmware/tests/modbus.rs), [on the wire](../crates/rig/tests/modbus.rs), [modbus.bas](../fw/modbus.bas), [modbus.json](../results/modbus.json), [modbus_wire.json](../results/modbus_wire.json) |
| C16 | A level transmitter that breaks, sticks or jumps stops the pumps and valves that depend on it | tested | tested(<!--n:sensors.tested-->19<!--/n--> sensor faults, <!--n:sensors.missed-->4<!--/n--> missed: slow drift and chlorine meter) | [control.rs](../crates/cistern/tests/control.rs), [defence.rs](../crates/rig/tests/defence.rs), [sensors.json](../results/sensors.json) |
| C17 | Random bit flips: outcome distribution is published, including silent corruption | measured | measured(<!--n:bitflips.flips_each-->600<!--/n--> flips each in memory and registers, both builds) | [bitflips.rs](../crates/rig/tests/bitflips.rs), [bitflips.json](../results/bitflips.json) |
| C18 | Every hop of the valve-to-copper trace is re-derived from recorded run data | tested | tested(<!--n:microscope.events_traced-->66<!--/n--> commands from plant to pin, <!--n:microscope.events_failed-->0<!--/n--> failed; <!--n:copper.nets_walked-->25<!--/n--> nets of copper walked from pin to terminal, <!--n:copper.nets_broken-->0<!--/n--> broken) | [trace.rs](../crates/microscope/tests/trace.rs), [board.rs](../crates/microscope/tests/board.rs), [microscope.json](../results/microscope.json), [copper.json](../results/copper.json), [journey.json](../results/journey.json) |
| C19 | The board is 100% routed and clean in the repo's own checker | own-check | own-check(<!--n:board.routed-->355<!--/n--> of <!--n:board.connections-->355<!--/n--> connections, <!--n:board.copper_errors-->0<!--/n--> errors) | [pcb_check.py](../board/tools/pcb_check.py), [REPORT.md](../board/REPORT.md), [board.json](../results/board.json), [kicad.json](../results/kicad.json) |
| C20 | User mode gains machine privilege only through a trap, which continues at the handler address | proven | proven | [properties](../crates/proofs/src/lib.rs), [prove.rs](../crates/proofs/tests/prove.rs), [proofs.json](../results/proofs.json) |
| C21 | Once the boot ROM has locked it, nothing can select the flash before the next reset | proven | proven | [properties](../crates/proofs/src/lib.rs), [prove.rs](../crates/proofs/tests/prove.rs), [proofs.json](../results/proofs.json), [defence.rs](../crates/rig/tests/defence.rs), [plinth.bas](../fw/plinth.bas) |

This table and the one in the README are the same table. `scripts/check.sh` fails if they differ, or if a claim that is no longer `planned` lacks an evidence link to a file that exists.

---

## 18. Pending by design

These stay marked pending until someone does them:

- Synthesis and timing with the FPGA maker's own tool, and a run on a real FPGA.
- A manufactured, assembled and measured board.
- The official RISC-V architectural compliance suite.
- Any independent review.
