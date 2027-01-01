#!/usr/bin/env python3
"""The way to the FPGA: write the chip as Verilog, and let other people's tools read it.

    python3 scripts/fpga.py            everything that is installed; writes results/fpga.json
    python3 scripts/fpga.py --export   only write fpga/build
    python3 scripts/fpga.py --check    short, writes nothing into the repo; scripts/check.sh runs it

Only Rust and Python are needed to write the files. The rest is used if it is there:

    iverilog     replays the first part of the recording against the Verilog
    verilator    replays all of it, about a minute
    yosys        synthesis for the XC7A100T: size, block RAM
    nextpnr      place and route with the pins of the board. It has to be built by
                 hand (github.com/openXC7/nextpnr-xilinx), so say where it is:
                 NEXTPNR=.../nextpnr-xilinx  CHIPDB=.../xc7a100tfgg676-1.bin
"""
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

ROOT = pathlib.Path(__file__).resolve().parent.parent
FPGA = ROOT / "fpga"
XDC = ROOT / "board" / "obelisk-1.xdc"
TOP = FPGA / "obelisk_top.v"
BENCH = [FPGA / "sim" / "replay.v", FPGA / "sim" / "cells.v", TOP]


def run(args, cwd, log=None):
    r = subprocess.run([str(a) for a in args], cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    if log:
        (cwd / log).write_text(r.stdout, encoding="utf-8")
    if r.returncode:
        sys.exit(f"fpga: {args[0]} failed\n{r.stdout[-3000:]}")
    return r.stdout


def export(out, cycles=None):
    print(run(["cargo", "run", "--offline", "-q", "-j", "2", "-p", "rig", "--bin", "handoff", "--", out] + ([cycles] if cycles else []), ROOT), end="")


def same_ports():
    """Every port of the top module has a pin in the constraints, and the other way round."""
    text = TOP.read_text(encoding="utf-8")
    ports = set()
    for hi, name in re.findall(r"^  (?:input|output)\s+wire\s+(?:\[(\d+):0\])?\s*(\w+)", text, re.M):
        ports |= {f"{name}[{i}]" for i in range(int(hi) + 1)} if hi else {name}
    pins = set(re.findall(r"PACKAGE_PIN.*get_ports \{?([\w\[\]]+)\}?\]", XDC.read_text(encoding="utf-8")))
    if ports != pins or len(ports) < 20:
        sys.exit(f"fpga: obelisk_top.v and {XDC.name} differ: {sorted(ports ^ pins)}")
    return len(ports)


def verdict(text, tool):
    m = re.search(r"replay: ok, (\d+) cycles, (\d+) changes", text)
    if not m or "FAIL" in text:
        sys.exit(f"fpga: {tool}: {text.strip()[-500:]}")
    print(f"{tool}: {m[1]} cycles, {m[2]} pin changes, every output pin the same")
    return int(m[1]), int(m[2])


def icarus(out, cycles):
    run(["iverilog", "-g2005", "-s", "replay", "-o", "replay.vvp", *BENCH, "obelisk.v"], out)
    n, _ = verdict(run(["vvp", "replay.vvp", f"+cycles={cycles}"], out), "iverilog")
    return {"icarus_cycles": n}


def verilator(out):
    run(["verilator", "--binary", "--timing", "-j", "2", "-O3", "-Wno-fatal", "--top-module", "replay", "--Mdir", "verilated", *BENCH, "obelisk.v"], out, "verilator.log")
    n, changes = verdict(run([out / "verilated" / "Vreplay"], out), "verilator")
    return {"replay_cycles": n, "replay_changes": changes}


def yosys(out):
    script = f"read_verilog {TOP} obelisk.v; synth_xilinx -flatten -abc9 -arch xc7 -top obelisk_top; check -assert; stat; write_json top.json"
    text = run(["yosys", "-p", script], out, "yosys.log")
    cells = {k: int(v) for k, v in re.findall(r"^\s+(\w+)\s+(\d+)\s*$", text[text.rindex("Printing statistics"):], re.M)}
    if any(k.startswith("LD") for k in cells):
        sys.exit("fpga: yosys made latches")
    small = cells.get("RAM32M", 0) + cells.get("RAM64M", 0)
    found = {
        "luts": sum(cells.get(f"LUT{i}", 0) for i in range(1, 7)) + 4 * small,
        "flip_flops": sum(v for k, v in cells.items() if re.match(r"FD[RSCP]E", k)),
        "block_rams": cells.get("RAMB36E1", 0) + (cells.get("RAMB18E1", 0) + 1) // 2,
    }
    print("yosys: {luts} LUTs, {flip_flops} flip-flops, {block_rams} block RAMs, no latches".format(**found))
    return found


def nextpnr(out, seed):
    text = run([os.environ["NEXTPNR"], "--chipdb", os.environ["CHIPDB"], "--xdc", XDC, "--json", "top.json", "--freq", "10", "--seed", seed], out, f"nextpnr-{seed}.log")
    return float(re.findall(r"Max frequency for clock 'clk10': ([\d.]+) MHz", text)[-1])


def main():
    mode = sys.argv[1] if len(sys.argv) > 1 else ""
    if mode not in ("", "--export", "--check") or len(sys.argv) > 2:
        sys.exit(__doc__)
    ports = same_ports()
    if mode == "--check":
        with tempfile.TemporaryDirectory(prefix="obelisk-fpga-") as t:
            out = pathlib.Path(t)
            export(out, 30_000)
            if shutil.which("iverilog"):
                icarus(out, 30_000)
            else:
                print("replay: skipped, iverilog is not installed")
        print(f"fpga: ok, {ports} ports agree with the constraints")
        return
    out = FPGA / "build"
    export(out)
    if mode == "--export":
        return
    jobs = [f for tool, f in (("iverilog", lambda: icarus(out, 100_000)), ("verilator", lambda: verilator(out)), ("yosys", lambda: yosys(out))) if shutil.which(tool) or print(f"{tool}: not installed, skipped")]
    found = {}
    with ThreadPoolExecutor() as pool:
        for r in pool.map(lambda f: f(), jobs):
            found.update(r)
        if "NEXTPNR" in os.environ and "CHIPDB" in os.environ and "luts" in found:
            speeds = list(pool.map(lambda s: nextpnr(out, s), (1, 2, 3)))
            found.update(routed_mhz_lowest=f"{min(speeds):.0f}", routed_runs=len(speeds))
            print("nextpnr: placed and routed, fastest clock", ", ".join(f"{s:.1f}" for s in speeds), "MHz; 10 are needed")
        else:
            print("nextpnr: skipped, see the top of this file")
    path = ROOT / "results" / "fpga.json"
    old = json.loads(path.read_text(encoding="utf-8")) if path.exists() else {}
    path.write_text(json.dumps({**old, **found}, indent=2, sort_keys=True) + "\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
