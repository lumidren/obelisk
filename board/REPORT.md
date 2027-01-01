# What was checked on OBELISK-1

Written by `board/tools/build.py`. Every line is the output of a check that ran.

| Check | Result |
|---|---|
| Parts, nets | 175, 106 |
| Connections routed | 355 of 355 |
| Shorts, clearance, opens, plane faults | 0, 0, 0, 0 |
| Overlapping pads, overlapping bodies, mechanics | 0, 0, 0 |
| Copper of one circuit inside another | 0 |
| Smallest track-to-pad clearance | 0.20 mm |
| Smallest gap LOGIC / BUS | 3.20 mm |
| Smallest gap LOGIC / FIELD | 3.20 mm |
| KiCad files read back by a second parser | match |

KiCad's own checks are in `results/kicad.json`; `board/tools/kicad_check.py` runs them.

True of the netlist, and so of the copper, because the copper equals the netlist:

- Only the optocouplers, the relay and the RS-485 transceiver touch two of the three circuits
- The V+ of every output except the alarm comes through the closed contact of the relay
- The resting contact of the relay switches the alarm on without the chip
- Coil current has one way to ground: through both transistors
- The gate that arms the relay is charged only through the capacitor of the heartbeat
- The receiver enable and the driver enable of the bus are one net
- The FPGA module has a 5 V converter of its own
- Every port of the chip that the board uses has its own module pin

## Open before anybody orders this

- **Current of the module.** Its manual asks for 5 V and shows a 5 V supply; it does not say how much it draws. The converter gives 0.5 A. Measure it first.
- **Pins while the chip loads.** The module leaves PUDC_B (ball P15) open in its schematic, so the pins may be pulled up weakly during loading. The loads stay off, because the relay needs a heartbeat, and the bus driver is held off by 4.7 kohm. The alarm lamp may glow.
- **No Vivado.** Open tools placed and routed the chip with this pin list (`results/fpga.json`). The maker's own tool has not seen it, and no FPGA has run it. What is asked of an FPGA engineer is in `fpga/README.md`.
- **MSTBA 2,5/2-G-5,08 + MSTB 2,5/2-ST-5,08** (partly): pitch, hole size and lengths from the product pages; the pin row agrees with the KiCad 9 footprint; the mated depth is not confirmed.
- **W25Q16JVSNIQ** (second): the commands 02, 03, 05, 06 and 20 were taken from the Linux kernel; check both against the datasheet before ordering.
- **SK12BG13** (partly): the hole coordinates are one reading of the drawing and have not been confirmed a second time.
- **MSTBA 2,5/5-G-5,08 + MSTB 2,5/5-ST-5,08** (partly): pitch, hole size and lengths from the product pages; the pin row agrees with the KiCad 9 footprint; the mated depth is not confirmed.
- **MSTBA 2,5/3-G-5,08 + MSTB 2,5/3-ST-5,08** (partly): pitch, hole size and lengths from the product pages; the pin row agrees with the KiCad 9 footprint; the mated depth is not confirmed.
- **MCP3208-CI/SL** (second): the command bytes were taken from the Linux driver; check both against DS21298 before ordering.
- **RG2012P-1370-B-T5** (partly): the series was read; that this value is made was not.
