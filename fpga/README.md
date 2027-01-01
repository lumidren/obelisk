# To the FPGA engineer

OBELISK is a RISC-V controller written from scratch. Everything you see it do happens in simulation. It has never run on an FPGA. This folder is everything you need to change that.

The FPGA is an XC7A100T-1FGG676C on a [QMTECH core board](https://github.com/ChinaQMTECH/QMTECH_XC7A75T-100T-200T_Core_Board).

## Start

You need [Rust](https://rustup.rs) and Python 3. Nothing is downloaded during the build.

```
python3 scripts/fpga.py --export
```

This writes `fpga/build`:

| File | What it is |
|------|------------|
| `obelisk.v` | The whole chip, one flat module. Generated: never edit it. Each signal names the Rust line it comes from |
| `obelisk_rom_mem.hex` | The boot ROM, read by `obelisk.v` with `$readmemh` |
| `flash.bin` | What the SPI flash has to hold from address 0: signed firmware. The key is a public test key |
| `pins.txt` | Every board pin, recorded from power-on until the first valve opens |

Written by hand, and yours to change:

| File | What it is |
|------|------------|
| [obelisk_top.v](obelisk_top.v) | 50 MHz to 10 MHz, reset, pin names |
| [obelisk-1.xdc](../board/obelisk-1.xdc) | Pins. Made by `board/tools/build.py`; change it there |
| [vivado.tcl](vivado.tcl) | Batch build. **Never run**: there was no Vivado here |
| [sim/](sim) | Testbench that plays `pins.txt` into the top module and compares every output pin in every cycle |

## What is already known

`python3 scripts/fpga.py` runs every open tool it finds. The last results are in [results/fpga.json](../results/fpga.json).

- Icarus Verilog and Verilator read the Verilog and agree with our own simulator on every output pin, from power-on through the signature check to the open valve. This is one normal run, not a full test: of 20 random bugs put into the Verilog, the first 40,000 cycles of it found 5.
- Yosys synthesises it: no latches, about 6% of the LUTs, 79 of 135 block RAMs.
- nextpnr-xilinx places and routes it with the board's pins, and its timing is several times faster than the 10 MHz needed. Its timing model is not AMD's. Take it as a good sign, not as an answer.

## What we need from you

Steps 1 to 4 need only a computer.

1. **Run Vivado** with `vivado.tcl`. Tell us what it complains about.
2. **Timing.** Does it meet 10 MHz, and with how much slack? Inputs and outputs have no timing constraints yet.
3. **Clock domain and reset.** The outside inputs pass two flip-flops (`*_meta`, `*_sync`) without an `ASYNC_REG` property. `spi_miso` has no synchroniser: it answers our own 2.5 MHz clock. Is that good enough?
4. **Pin file.** Check banks, voltage and the missing `CFGBVS` and `CONFIG_VOLTAGE` against the module's schematic.
5. **First light, module and one wire.** Connect `spi_miso` (header U2, pin 50) to ground and load the bitstream. `healthy` (U4, pin 45) must be high for 1.6 ms (15,944 cycles) after reset and then stay low: the ROM looked for its flash, read zeros and stopped. If `spi_miso` is high instead, it waits and `healthy` stays high.
6. **Boot.** Connect a 3.3 V W25Q16 flash holding `flash.bin`: chip select U2.54, data out U2.50, data in U2.48, clock U2.46. The signature check takes about 2.1 s. Then `wdt_heartbeat` (U4, pin 47) changes every 10 ms.
7. **Compare.** Record the pins with a logic analyser and hold them against `pins.txt`.

Do not connect real equipment. Measure the module's current at 5 V while you are there: its manual does not say it, and the board's converter gives only 0.5 A.

## Rules of the house

- Send a pull request, with your own name on your commits.
- A wrong number is worse than no number. If something was not measured, write that.
- Bugs in the chip are fixed in `crates/menhir`, not in `obelisk.v`. An issue that names the signal is enough; you do not have to write Rust.
- `scripts/check.sh --fast` has to pass.
