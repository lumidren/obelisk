# Decisions

Every choice made without asking, with the reason. Newest at the bottom. A decision is changed by adding a new entry that names the one it replaces.

## Milestone 0

**D-001. Zero external crates.**
Rust standard library only, in every crate. The tagline is "no black boxes", and an offline machine with a fixed crate cache is a fragile base. SHA-256, the HTTP server, JSON writing and random number generation are written here.

**D-002. One optimized build profile.**
The dev and test profiles are set to `opt-level = 2`, no debug info, no incremental data. One profile keeps the `target` folder small and makes simulation-heavy tests fast. Builds always use `cargo --offline -j 2`.

**D-003. Names.**
`quarry` hardware language, `menhir` processor, `iss` reference model, `plumb` solver, `plumbcheck` checker, `basalt` systems language, `st` Structured Text front end, `plinth` boot ROM, `strata` kernel, `cistern` plant, `OBELISK-1` board, `microscope` web app. Stone-working names, none of them an existing hardware or RISC-V project in the same field as far as I know.

**D-004. Tags are 4 bits per 32-bit word, stored in 36-bit block RAM words.**
FPGA block RAM commonly offers 36-bit words (32 plus 4 spare). Using the spare bits makes the tag store free in memory blocks. It caps the design at fourteen tasks, which is far more than a small PLC needs. The FPGA module must offer 36-bit block RAM. That is a hard requirement for milestone 7.

**D-005. Machine mode is not tag checked.**
The kernel must copy messages between tasks and load images. Checking machine mode would need an escape hatch, and an escape hatch is the bug. The kernel is small and trusted instead, and that trust is listed as a limit.

**D-006. Machine-mode stores keep tags unless `RETAG` is set.**
The alternative (every machine-mode store retags to a store-tag register) turns a forgotten register write into silent ownership theft. Keep-by-default means the kernel has to ask to change ownership.

**D-007. Devices follow the tag rule.**
Each device slot has an owner tag in SYSCTL. A task reaches a device only if it owns it. This avoids spending PMP entries on device windows and gives one rule to prove instead of two.

**D-008. Protections are removed at build time for the baseline, never at run time.**
A run-time disable bit would be an attack surface inside the thing being measured. The baseline is the same source built with tags, PMP, safe state, signature check and bounds checks compiled out.

**D-009. Store commit and its checks share the memory stage.**
The pipeline is shaped so that the RAM write enable and the tag and PMP verdict for the same word exist in one stage. C1 and C2 then reduce to properties of one stage, which induction can reach. Performance was traded for provability.

**D-010. Sequential multiply and divide.**
One shared shift-and-add unit that stalls the pipeline. Small, simple to verify, no dependence on FPGA multiplier blocks. Control code is not multiply bound. The cycle cost is published.

**D-011. Certificates carry resolution hints.**
The solver writes each learned clause with the IDs of the clauses it was derived from. The checker then only has to replay unit propagation over the named clauses. That keeps the checker tiny, which is the property that matters, at the cost of a larger certificate and more bookkeeping in the solver.

**D-012. Proofs treat RAM contents as free inputs.**
Modelling 128 KiB of memory in SAT is not feasible here. The chosen properties constrain what the logic does with any value read, so free read data is a sound over-approximation. Properties that depend on memory contents are tested, not proven, and are labelled so.

**D-013. Reference interpreters are in Python with their own parser.**
A second implementation in the same language by the same hand shares habits. A different language with a separately written parser shares fewer. It is still the same author, and the README says so.

**D-014. Outputs commit at end of scan, and the trace follows data, not just instructions.**
PLC scan semantics mean the instruction that writes the output device is in the runtime epilogue, not in the control program. To reach the control line the demo needs to know where the stored value came from. A dataflow shadow beside the simulator records, for every store, which earlier stores its value was computed from. It observes the retire trace. It is not part of the hardware.

**D-015. History by checkpoint and deterministic replay.**
Recording every signal of every cycle is too much data. The live run keeps checkpoints. Cycle and gate views of a past event are rebuilt by replay from the nearest one. A test asserts replay reproduces the retire trace exactly.

**D-016. LMS verification runs on the simulated processor.**
The boot ROM is Basalt compiled for `menhir`, not a host-side shortcut. A host-side Rust implementation exists as well, for signing and as a cross-check. Both are run against the RFC 8554 test vectors.

**D-017. The rollback counter is in SPI flash.**
There is no one-time-programmable memory in a generic FPGA module. The counter therefore resists the update channel and not a flash programmer. Physical access is out of scope and this is listed as a limit.

**D-018. The FPGA module is chosen in milestone 7, from its datasheet.**
Fixing it now would mean trusting remembered specifications. Until then RAM size and clock frequency are build parameters with placeholders (128 KiB, 10 MHz).

**D-019. No licence file yet.**
The repository is private. A licence is a decision for the owner.

**D-020. Documents are checked by a script from the first commit.**
`scripts/check.sh` fails if the README and architecture claim tables differ, if a non-planned claim has no evidence file, if a README number marker has no backing result, or if a forbidden boast appears. The rule exists before there is anything to boast about.

## Milestone 1

**D-021. Signals are at most 64 bits wide.**
Every value fits one machine word, which keeps both simulators simple and fast. The processor needs 32 bits, with 64 for the timer. Wider buses are built from several signals.

**D-022. Widths are checked when the design is built, not by the Rust type system.**
Const-generic widths cannot express concatenation or slicing on stable Rust. Instead every operator checks its operand widths as the description runs and panics with the source location of the offending line. There are no implicit extensions.

**D-023. Source locations come from `#[track_caller]`.**
Each operator in the description language records the file, line and column of its caller. No macros, no build step, and the location is the real line in the real file.

**D-024. Module scopes, flat output.**
Modules are scopes in the IR: a path on every node. The Verilog is one flat module with the path folded into each name. Synthesis tools flatten anyway, and a flat module keeps the round-trip parser small.

**D-025. The gate set includes OR.**
The architecture first listed AND, XOR, NOT and MUX. Building OR from AND and NOT triples the gate count of every OR and makes the netlist less readable in the microscope. OR is now a primitive. Architecture updated.

**D-026. Verilog is emitted as one operator per assign with explicit widths.**
Verilog's expression sizing and signedness rules are a known source of silent bugs. Emitting only expressions whose meaning does not depend on those rules makes the file's meaning unambiguous and lets the read-back parser reject anything else instead of guessing.

**D-027. The read-back parser is strict.**
It rejects width mismatches, mixed signed and unsigned comparisons and anything outside the subset. A lenient parser could agree with the emitter by accident.

**D-028. Comparison stimulus is constrained-random, per run.**
Uniform noise on every input was measurably weak: it cleared the example counter so often that eight of twelve injected gate bugs in it escaped. Each input now gets a behaviour for the whole run (uniform, held, mostly low, mostly high), drawn per lane and per seed.

**D-029. Mutation scores are published raw.**
Some escaped mutants are equivalent to the original (an OR to XOR swap in a carry chain). Separating equivalent mutants from real misses needs an equivalence prover, which is milestone 3. Until then the raw caught and escaped counts are shown and the README says they are raw.

**D-030. Result files are written only by full runs.**
`check.sh --fast` uses small test sizes and must not overwrite published numbers with smaller ones. Tests write `results/` only when `OBELISK_FAST` is not set. Wall-clock measurements will go in separate files so that a full run stays reproducible.

**D-031. The compiled-code simulator is deferred to milestone 2.**
The fast simulator is an interpreter over a flat instruction list. A back end that generates Rust for the design would be faster, but its value can only be measured on the processor. It is planned as an optimisation there, behind the same interface.

## Milestone 2

**D-032. The memory stage is the single commit point.**
Stores, device accesses, CSR writes, `mret`, exceptions and interrupts all take effect in the memory stage, and that stage never stalls. Every instruction is there for exactly one cycle, so every side effect happens exactly once and device strobes need no handshake.

**D-033. Stores read, merge and write whole words.**
A store reads its word (and tag) in execute like a load, merges its bytes in the memory stage and writes all 36 bits back. No byte enables are needed, the tag is in hand for the check, and a store costs nothing extra. One bypass register covers a load that follows a store to the same word.

**D-034. Every CSR instruction and every FENCE restarts the pipeline.**
A CSR write can change the privilege view, PMP or the owner tag under which younger instructions were already fetched and checked. Refetching after every CSR instruction makes that impossible by construction. It costs three cycles per CSR instruction. `FENCE` and `FENCE.I` use the same path, which gives the standard rule: after writing code, execute `FENCE.I` before running it.

**D-035. `mstatus.MPRV` is implemented.**
With it the kernel can touch task memory under the task's own PMP view and owner tag. A kernel that copies a message for a task cannot then be tricked into reading or writing a word that task does not own. This is the standard defence against confused-deputy bugs and it costs one flip-flop and a multiplexer. Rule T3 becomes: machine mode is not tag checked unless MPRV selects user privilege.

**D-036. Small deviations from the privileged specification, all listed.**
`mcycle` and `minstret` ignore writes. The user-level counters and `mcounteren` do not exist; reading them is an illegal instruction. `mstatus.TW` is hard-wired to 1: `WFI` is a no-op in machine mode and illegal in user mode. `pmpcfg` with W set and R clear is stored with W cleared. `mtval` holds the instruction word on an illegal instruction and zero on `ecall` and `ebreak`. None of these has been run against the official compliance suite, which stays pending.

**D-037. SYSCTL cannot be given away.**
Device slot 0 holds the owner tags of all the other slots. Its own tag is not stored: it is the constant 0. No sequence of writes can hand the tag table to a task.

**D-038. A HALT latch in SYSCTL.**
Writing it latches a 16-bit code and forces the safe state, like a watchdog timeout. The boot ROM uses it when no image verifies. Test programs use it to end a run. It is real hardware with a real purpose, not a simulation back door.

**D-039. The watchdog has no warning interrupt.**
The architecture first listed one. A warning that fires in the control task's slot would be exactly the kind of interference the kernel exists to prevent, and the kernel knows the time anyway. Architecture updated.

**D-040. The serial ports have FIFOs as deep as a whole frame.**
RS-485 gets 256 characters each way, the longest Modbus RTU frame. The comm task can send or collect a complete frame inside its own time slot, so the port needs no interrupt and cannot disturb the control task. The receiver also raises a flag when the line has been idle for a programmable number of bit times, which is how Modbus RTU marks the end of a frame.

**D-041. The model is told three things it cannot know.**
In lockstep the reference model takes device read values, the cycle counter and the arrival time of interrupts from the pipeline. For an interrupt it still checks, in its own state, that one is pending and enabled at that point and that none is being ignored. Everything else it computes itself.

**D-042. Random programs are checked for coverage, not only for agreement.**
The first random campaign agreed on every instruction and never once raised a tag fault on fetch, because all its code was tagged shared. The test now fails unless every exception cause the processor can raise was compared at least once, and unless a meaningful share of instructions ran in user mode.

**D-043. The device models at the pins are independent of the devices.**
The serial receiver, serial transmitter and SPI slave used by the tests see only wire levels per clock cycle. A UART that could only talk to itself would prove little.

**D-044. Tags 0 and 15 are never owned.**
Found while planning the proofs of C3. The first rule compared a word's tag with the owner register and nothing else. A kernel that entered user mode with the owner register still at 0 would have given that task the kernel's words and SYSCTL; at 15 it would have made shared words writable. The hardware now refuses to treat 0 or 15 as an owned tag. C3 then holds whatever the kernel writes into the owner register. Rule T6a.

## Milestone 3

**D-045. Proofs are standard LRAT, checked by a crate with no dependencies.**
The certificate format first sketched in D-011 turned out to be exactly LRAT, so the standard text format is used. Any other LRAT checker can re-check the same files. `plumbcheck` has no dependencies and shares no code with the solver; the solver's answer is discarded unless the checker accepts the proof.

**D-046. RAM is modelled by one word at an arbitrary address.**
D-012 planned to treat every read as a free value. That cannot express "the tag of the word being overwritten". The one-word abstraction can: the address is a free constant, the word's contents follow the write ports exactly, and reads elsewhere stay free. A property proved about that word holds for every word.

**D-047. Properties are stated at interfaces and restate the rules.**
A property that says "the write enable implies the design's own `tag_ok` signal" proves only that an AND gate is an AND gate. The properties in `crates/proofs` recompute the tag rule and the PMP rule from the architecture document and compare them with what happens at the RAM write port, the bus strobes, the privilege registers and the pins.

**D-048. Harden the hardware instead of only proving states unreachable.**
The first induction attempts failed from states with inconsistent pipeline control bits. The usual answer is to prove an invariant that excludes those states. Where it cost a gate or two, the design was changed instead so that the property holds from any state: CSR writes and `mret` re-check the privilege at the commit point, a store is judged as a store even if the load bit is also set, a memory instruction always carries its address forward. The protections then also hold after a bit flip in a pipeline control register. Only one invariant lemma remains (`INV-control`), and it is proven on its own before it is used.

**D-049. The comparator in a property is the netlist's comparator.**
Proving that two differently built 30-bit comparators agree took the solver minutes and produced a proof of more than half a gigabyte. The formula builder now shares identical structure, and the unsigned comparison used in properties is written as the same borrow chain the netlist lowering builds. What a property restates independently is the rule, not the meaning of "less than". The PMP proofs dropped from minutes to milliseconds.

**D-050. Mutants are made in the hardware description, not the netlist.**
One node of the design IR is changed. The mutant can then go through both nets: lowered to gates for the proofs, and simulated for lockstep.

**D-051. A solver call that runs out of budget is an error, never a verdict.**
A mutant can make a property hard. The solver has a conflict budget; exceeding it means "not proven", which for a mutant counts as caught and for the real design fails the test.

**D-052. Claim C20 added.**
"User mode gains machine privilege only through a trap, which continues at the handler address." It was cheap to state and prove, and it is the property an attacker would test first.

## Milestone 4

**D-053. The compiler is plain on purpose.**
Every variable lives in the stack frame, expressions use seven temporaries as a stack, a call saves the live ones, nothing is optimised. The generated code is easy to relate to the source and the source map is exact. One SHA-256 block costs about 33 thousand instructions; that cost is accepted for now.

**D-054. Arrays reach functions only as slices, and slices exist only as parameters.**
A slice is a pointer and a length. Since it cannot be stored, returned or declared, it cannot outlive the array it views. Memory safety for array views comes from that restriction, not from an analysis.

**D-055. Constant expressions take their type from context; casts do not pass a type down.**
The first rule let only a bare literal adopt the other operand's type, so `(~2) != x` or `-5 < y` failed to type-check. Found by the generated-program comparison. Now any expression made only of literals and operators, and any shift of one, is untyped until its context types it. The operand of `as` is typed on its own.

**D-056. `trace(x)` is a store to an unused SYSCTL address.**
`0x1000_0014` has no register behind it. A store there does nothing in hardware and shows up on the retire port and in the model's device log. Test programs report values through it without a UART.

**D-057. Structured Text is lowered onto the Basalt tree, not compiled separately.**
One checker, one code generator, one source map. The Structured Text positions travel on the tree nodes, so an instruction maps straight to a line of the control program. Function blocks are expanded in place over per-instance globals.

**D-058. `INT` is 32 bits and `REAL` is Q16.16 fixed point.**
IEC `INT` is 16 bits; here `INT` and `DINT` are the same 32-bit type. There is no floating-point unit, so `REAL` is fixed point with 16 fractional bits, multiplied and divided by helper functions written in Basalt. Both are deviations and are listed as such.

**D-059. The reference interpreter also generates the programs.**
The generator lives next to the interpreter in Python. A program the compiler rejects is then a finding too: either the generator misreads the language rules or the rules are wrong. It was the rules once (D-055) and the generator once (a variable named `i32`).

**D-060. The Structured Text interpreter runs the program tree and never sees Basalt.**
The compiler lowers Structured Text to Basalt. An interpreter that did the same would share every misreading. `ref/st_ref.py` evaluates statements and function blocks directly, and the comparison covers the whole state after each scan, not only the outputs, so a wrong value is found in the scan that made it.

**D-061. Machine access is a compile level, not a keyword.**
Raw memory and CSRs could have been an `unsafe` block. A level given to the compiler is simpler to audit: the build script of an image says what it may do, and no source file can raise its own level. Assembly enters only through `extern fn`, because saving and restoring a task's registers cannot be written in the language.

## Milestone 5

**D-062. The faster simulator is Rust source made in a build script (carries out D-031).**
`crates/flint/build.rs` builds the design and writes it out as one straight-line function; Cargo compiles it. No extra tool and no second design source. It is attached to the ordinary simulator, so a run can change between fast and fully visible at any cycle. A fingerprint of the design's structure makes it refuse any other design. It is about twenty times faster.

**D-063. LMS with height 10 and W=4.**
1024 signatures per key is plenty for firmware releases. W=4 needs about 600 hashes to verify against about 4400 for W=8, and the signature is 2508 bytes, which flash can afford. A single tree, no hierarchy: HSS adds nothing here.

**D-064. RFC numbers are copied by a script.**
`crates/lms/tests/extract.py` pulls the test cases out of the RFC text and records the hash of the file it read. The errata page of the RFC could not be opened from the build machine. All vectors verify, and test case 2 is reproduced from its private keys.

**D-065. Updates run in the boot ROM, not in a task.**
The first plan had an update task that owned the flash. A task that can write the flash can also write an old control block, which defeats the version floor. In the ROM there is nothing to attack: a task never sees the flash. (That last sentence was wrong until D-086.) The cost is that the plant stands still during an update, which it should.

**D-066. The version floor is a signed field of the image, separate from the version.**
Raising the floor to every new version would forbid falling back to the previous image when the new one is damaged. The vendor decides per release how far the floor moves.

**D-067. The slot that does not verify is the one an update overwrites.**
Normally that is the inactive slot. If the active image is damaged and the controller runs from the other slot, writing the "inactive" slot would destroy the last image that works.

**D-068. The kernel waits for the exact cycle of a slot start.**
A polling loop is as coarse as its own length, which showed up as 17 cycles of jitter. The last 48 cycles are spent in a computed jump into a row of `nop`s. The margin at the end of each slot hides everything that varies before that point.

**D-069. Mailboxes keep only the last message.**
Control loops want the newest value. A queue needs a full or empty case, and somebody would have to wait. The receiver gets the message number and can ask how old it is.

**D-070. SPI flash commands come from the Linux kernel's header for now.**
Read 03, program 02, erase 20, write enable 06, status 05: `include/linux/mtd/spi-nor.h`, Linux 6.12. The datasheet of the actual chip is checked when the board is designed.

## Milestone 6

**D-071. The control program checks its level transmitters against the flow meters.**
A wire break is easy to see. A stuck transmitter is not: the value looks fine. Over each minute the level must change by what went in minus what went out, within 5 cm. The limit is a compromise with meter noise, so a slow drift passes. That gap is measured and published.

**D-072. A distrusted level stays distrusted until an operator resets it.**
A transmitter that sticks and comes back is still a transmitter that sticks. Restarting pumps on its word would be guessing.

**D-073. The plant is wired directly first; Modbus waits for its specification.**
The rule here is that protocol details are checked against the original document. modbus.org refuses automated downloads. All seven transmitters fit on the converter and all actuators on the outputs, so the control loop does not need the bus to be tested.

**D-074. The converter is modelled as an MCP3208.**
Eight channels, 12 bits, three bytes per reading. The protocol is taken from the Linux driver `mcp320x.c` (6.12). The datasheet is checked with the board.

**D-075. The dosing pump works in strokes.**
There is no analog output. A full stroke per scan or none, spread so that the average is the wanted rate, is how solenoid dosing pumps are driven anyway.

**D-076. The baseline removes everything that can be compiled out, and nothing else.**
It keeps the fixed slots and the two image slots, because those are the structure of the system and not a check. Two attacks therefore fail on the baseline as well, and the table says so.

**D-077. A frozen output is not "no effect".**
The first bit-flip count compared outputs only. A crashed control program leaves them at their last value, which looks like nothing happened. The count now also asks whether the control program is still scanning.

**D-078. "Task halts the machine" was taken out of the defensive suite.**
On the baseline the safe-state logic is compiled out, so writing the halt register sets a flag and stops nothing. The table called that a failure of the baseline, which was wrong. The case was replaced by one with a real effect: a task that switches off the timer which ends its slot.

## Milestone 8

**D-079. The microscope is built before the board.**
The datasheets for the board cannot be reached from the build environment yet. Six of the seven hops do not need it. The seventh is shown as missing.

**D-080. A checkpoint per frame, and a second machine to replay on.**
Recording everything live would slow the run down many times. A checkpoint costs about 400 kB, and a frame replays in about 30 milliseconds. The live run hashes what it retires; a replay with another hash is an error, not a picture.

**D-081. A bit is followed through the output image by its value.**
Each output statement reads the whole output word, changes one bit and writes it back. Walking back along these writes, the statement that decided a bit is the one where the bit changes. That is read from the recorded values, not guessed from the program text.

**D-082. The server is for this computer only.**
It listens on the loopback address, refuses other host names, and takes commands only with a header that a foreign page cannot send without permission. The page loads nothing from elsewhere.

**D-083. The README is pictures first, text in fold-outs.**
`scripts/figures.py` draws the figures from `results/` and the milestone table, in a light and a dark version, and the document check fails if one is stale. The only picture that is not drawn from files is the recording of the live demo, `docs/img/microscope.gif`; it was captured from the running page with a browser.

## After the review

**D-084. Both control blocks carry the version floor before an update counts.**
The first version replaced only the older copy. That survives a power cut, but the other copy kept the old floor, and one flipped bit in the newer one brought it back into force: with floor 8, version 7 ran. Now the update writes both copies, and each start repairs the copy that is damaged or behind. A start therefore writes the flash, but only when there is something to repair. The older copy is still written first, so a power cut at any write leaves a valid block.

**D-085. The sensor test states what must be noticed, and when.**
It used to print and publish its measurements without judging them, so a control program without a working level check passed. Each fault now has a time limit, and the four faults that are known to be missed are listed as missed. Noticing one of those fails the test too, so that the list stays true.

**D-086. The flash chip select is locked by the ROM, in hardware, until reset.**
A review of the finished boot chain found that D-065 was not true. The control task owns the SPI bus, because the converter for the sensors is on it, and the flash is on the same bus with its own chip select. A control task that was taken over could erase the flash or write an old control block. The SPI block now has a lock register: a chip select that is locked stays off until the next reset. The ROM locks the flash before it starts an image. The lock is property `C21-lock`, proven on the netlist, and "Control task erases the flash" is a case of the defensive suite: on the baseline the controller never starts again. Other ways considered: a second SPI block for the flash (more gates, and the same lock would still be wanted), or the kernel keeping the bus and reading the converter for the task (a kernel call in every scan, and the kernel would then hold the right that is dangerous).

**D-087. Frames in which something notable happened are kept longer.**
The live demo kept the last 240 frames, about six seconds of real time. A valve command in the list could no longer be followed after that, and a plant at rest issues no new ones. A frame in which a valve, a pump or the alarm changed, a task was stopped or the outputs went safe now moves to a second store of 64 frames when it leaves the first. Dosing strokes do not count: there are too many.

**D-088. The journey picture is drawn from one recorded command.**
A test replays the first valve command of a run with a fixed seed and writes the whole trace to `results/journey.json`: the statement and its variables, the instruction, who ran when in the frame, the pipeline around the store, the nearest gates with their values, the pin. `scripts/figures.py` draws that file and nothing else. The hero no longer tries to be this picture; it is the name, the tagline and four numbers.

**D-089. Sizes are measured by a script.**
`scripts/size.py` counts the non-blank lines of the files git tracks, layer by layer, and the packages in `Cargo.lock` that come from outside. The README's size figures come from `results/size.json`. The full check rewrites it; the fast check does not compare it, because it changes with every edit.

**D-090. Figure colours are checked, not chosen by eye.**
Blue and orange as the two series colours, red only with a cross beside it. The pair was run through a colour-blindness and contrast check on both backgrounds. Figure text is never in a series colour.

**D-091. The demo shows the program that runs, and counts what it says.**
The comparison build runs a control program without plausibility checks; the page showed the protected one. The server now sends the text of the program of the machine that is running. The line under the trouble buttons said "Nothing stops it" whenever the comparison build was chosen; it now shows the kernel's own count of stopped tasks, whatever the build.

## Modbus

**D-092. The Modbus documents open from the cloud machine (replaces D-073).**
Specification V1.1b3 and serial line guide V1.02 were read as PDF from modbus.org. `crates/firmware/tests/extract_modbus.py` copies the examples and CRC tables and records the hash of both files.

**D-093. What goes over the bus is useful but not vital.**
The valve position and the operator's chlorine target. The level, flow and chlorine loops stay on wires. A plant that stops because somebody cut a data cable would be a worse plant.

**D-094. A small piece of hardware for torn frames.**
The serial line guide wants frames with a silence of more than 1.5 characters dropped. The task looks at the bus once in 10 ms and cannot see such a silence. The receiver now marks the character behind it, and also a character that arrives behind a complete frame which nobody has collected yet. Without the second rule two halves, 5 characters apart, would have looked like one good frame. It is off by default and costs a flip-flop and a comparison.

**D-095. The reply is judged against the request.**
`judge` gets both frames. Length, station, function and count all follow from what was asked, so there is no table of allowed replies. The three questions have replies that differ in station, function or length, so a late reply to one cannot pass for an answer to another.

**D-096. The test rebuilds the right frame.**
The Basalt code checks field by field. The test makes the only acceptable frame from the request and compares bytes. Two ways to the same verdict, and a missing check shows up as a difference.

**D-097. Process images have 16 words.**
Eight were full. Changed in the compiler and in the reference interpreter.

**D-098. The communication task is the third task.**
It lives in the top 32 KiB of RAM. Its data shares addresses with the boot ROM's working memory, which is finished by then. The task could read what the ROM left there: image headers and signatures, nothing secret.

## Milestone 7

**D-099. The module is the QMTECH XC7A100T core board (carries out D-018).**
The manual of the first choice, the Digilent Cmod A7, cannot be downloaded from either machine. Looked for: plug-in or castellated, 36-bit block RAM, enough 3.3 V pins, and pinout, size and supply in documents that open. The QMTECH board has two 2 x 32 headers on 2.54 mm, 108 pins at 3.3 V and 4860 Kbit of block RAM. Opened and read: the hardware manual V01 (size, figure 2-1; 5 V supply, section 2.2.1) and the schematic V01-20210109 (headers U2 and U4, page 2), both in https://github.com/ChinaQMTECH/QMTECH_XC7A75T-100T-200T_Core_Board. Trenz and Micro-Nova modules were not reachable. `board/tools/read_module.py` reads the pin names from the schematic's text.

**D-100. The memory exists twice, and that decides the module.**
The processor reads an instruction and a data word in the same cycle in which it writes another word. A block RAM has two ports. So the 128 KiB of tagged memory need two copies, 64 blocks, and with the ROM 80. The Cmod A7 has 50: the design would not have fitted. `crates/menhir/tests/fit.rs` counts this from the finished design. A design with one copy would need an arbiter and stalls.

**D-101. The module lies turned by half a turn.**
Its supply pins then face the converters, and the header with the spare bank faces the optocouplers. Each signal takes the free pin of the outer row that is closest to where it is going; the FPGA does not care which pin it is.

**D-102. A converter for the module alone.**
The manual asks for 5 V and does not say how much current. The 24 V converter that was checked against its datasheet takes 72 V, well above what the surge clamp lets through, but gives 0.5 A. Two of them keep the unknown load apart from the rest. The type with 2 A stands only 32 V, less than the clamp lets through.

**D-103. The relay listens to changes, not levels.**
The heartbeat goes through a capacitor and two diodes into the gate of a transistor. Only edges carry charge across. A second transistor in series wants the chip to report healthy. The resting contact of the relay switches the alarm output on, so that a dead controller is a visible one.

**D-104. Three circuits; the inner layers belong to one.**
Ground and 3.3 V fill the inner layers under the controller and stop 1.7 mm before the line to the field side. The isolated circuits have copper on the outside only. The checker and the KiCad rules both ask for 3 mm.

**D-105. The converter counts to 21.9 mA.**
A 3.000 V reference across 137 ohm, a standard value. `fw/control.bas` and the converter model use the same number. Before the board there was only a round 22 mA.

**D-106. Tools from an earlier board, changed where this one needed it.**
Router, copper checker, KiCad writer, schematic kit and path tracer come from an earlier project of mine; none of its boards do. New here: zones and planes per circuit, track ends that lead nowhere are cut off, no copper in the openings of alignment marks, legend broken at pads, and names for open pins as KiCad gives them.

**D-107. KiCad checks the board, but the check script does not need KiCad.**
KiCad 9.0.8 was installed in a cloud machine. `board/tools/kicad_check.py` fills the zones in a copy and runs ERC, DRC and the comparison with the schematic; the counts are in `results/kicad.json`. The first clean run had not read the board's own rules, because the project file had the wrong name. The script now refuses to run without them, and repeats the run with a gap of 4 mm, which has to give errors. `scripts/check.sh` runs only the repo's own checks, so a fresh clone still needs nothing but Rust and Python.

**D-108. The last hop is looked up, and checked against the KiCad file.**
Up to the pin the trace is a replayed run. On the board there is nothing to replay: the hop is the way of a net through the layout. `board/scope.json` carries it to the page. The test does not trust that file: it parses the KiCad board, the constraint file and the module's pin table, and walks the copper from pad to pad.

## The way to an FPGA

**D-109. Other tools read the Verilog, and the check script does not need them.**
Verilator, Icarus Verilog, Yosys and nextpnr-xilinx were installed in a cloud machine; `scripts/fpga.py` uses those it finds and writes `results/fpga.json`. `scripts/check.sh` writes the files at a small size, compares the ports with the constraints, and replays only if Icarus Verilog is there. Yosys needs 79 block RAMs where our own count says 80.

**D-110. The recording is taken at the pins of the board.**
Not inside the chip: then the same file serves another simulator, a netlist and a logic analyser. A line is written only when a pin changes. An empty or short recording is a failure; the first version of the testbench called it a pass.

**D-111. The generated Verilog is not in the repository.**
It is made by one command from the source. A copy would be edited by somebody one day, or be old.
