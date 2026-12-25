# Progress

Exact state of the build. Read this first in every session. Update it in the same commit as the work.

Last updated: 2026-12-25

## Milestones

| # | Milestone | State |
|---|-----------|-------|
| 0 | README and architecture | done |
| 1 | Hardware language and simulator (`quarry`) | next |
| 2 | Processor (`menhir`, `iss`) | not started |
| 3 | Proofs (`plumb`, `plumbcheck`) | not started |
| 4 | Compiler (`basalt`, `st`) | not started |
| 5 | Secure boot and kernel (`plinth`, `strata`) | not started |
| 6 | Plant and safety tests (`cistern`) | not started |
| 7 | Board (`OBELISK-1`) | not started |
| 8 | Microscope | not started |

## Done

- M0: README with every part marked planned, architecture, decisions D-001 to D-020, document checker.

## Next

Milestone 1, in this order:

1. Cargo workspace with the single optimized profile (D-002).
2. `quarry` IR: typed signals, registers, memories, module scopes, source location on every node.
3. Fast cycle-accurate simulator.
4. Gate netlist lowering and gate simulator.
5. Verilog emitter, then the parser that reads it back, then the comparison.
6. Waveform recording with source locations.
7. Tests on small designs (counter, FIFO, ALU, memory) run through all three back ends. Result file `results/quarry.json`. Claim C7 moves to tested.

## Broken or blocked

Nothing.

## Pending by design

FPGA synthesis and clock speed, a physical board, KiCad ERC/DRC, the official RISC-V compliance suite. See architecture section 18.

## Commands

```
scripts/check.sh            # everything
scripts/check.sh --fast     # short
py -3.12 scripts/checkdocs.py   # documents only
py -3.12 scripts/numbers.py     # copy results/ values into README markers
```

Rust builds always use `cargo --offline -j 2`.

## Machine rules (short form)

No installs. No Docker. One heavy job at a time, under 2 GB RAM. Commit as lumidren, small commits, no trailers. Push after each milestone.
