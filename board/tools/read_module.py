#!/usr/bin/env python3
"""Read the two headers of the FPGA module out of its schematic.

    python3 board/tools/read_module.py QMTECH_XC7A75T_100T_200T-CORE-BOARD-V01-20210109.pdf > board/tools/module_pins.py

The PDF is in https://github.com/ChinaQMTECH/QMTECH_XC7A75T-100T-200T_Core_Board,
folder XC7A100T/Hardware. Needs pdftotext. Each header pin has a wire; the net
name is printed just above it, which is a little below the wire of the pin pair
before. The two pairs next to each end carry ground symbols instead of names.
"""
import hashlib
import re
import subprocess
import sys

pdf = sys.argv[1]
text = subprocess.run(["pdftotext", "-bbox", "-f", "2", "-l", "2", pdf, "-"], capture_output=True, text=True, check=True).stdout
words = [(float(a), float(b), float(c), t) for a, b, c, t in re.findall(r'<word xMin="([\d.]+)" yMin="([\d.]+)" xMax="([\d.]+)" yMax="[\d.]+">(.*?)</word>', text)]
print('# -*- coding: utf-8 -*-')
print('"""What the FPGA module has on its two headers. Written by read_module.py; not edited by hand.')
print()
print("Source: the module's schematic, page 2, SHA-256")
print(hashlib.sha256(open(pdf, "rb").read()).hexdigest())
print('"""')
for name in ("U2", "U4"):
    # The header symbol is the one with pin numbers right under its name.
    for x, y, _x1, _t in [w for w in words if w[3] == name]:
        ones = [w for w in words if w[3] == "1" and abs(w[0] - x) < 12 and 5 < w[1] - y < 12]
        if ones:
            break
    left = {int(w[3]): w for w in words if w[3].isdigit() and abs(w[0] - ones[0][0]) < 1 and 0 < w[1] - y < 175 and int(w[3]) % 2}
    pins = {}
    for n in range(1, 65, 2):
        _x, yy, x1, _ = left[n]
        for side in (0, 1):
            near = [w for w in words if not w[3].isdigit() and -4.5 < w[1] - yy < 0.5 and ((-75 < w[2] - _x < 0) if side == 0 else (0 < w[0] - x1 < 90))]
            pins[n + side] = near[0][3].replace("BANK13_", "").replace("BANK14_", "").replace("BANK15_", "").replace("IO_", "") if near else "GND"
    assert [n for n in pins if pins[n] == "GND"] == [1, 2, 5, 6, 61, 62], pins
    assert len(set(pins.values())) == 54 + 3
    print("\n" + name + " = {")
    for n in range(1, 65, 8):
        print("    " + " ".join(f"{k}: '{pins[k]}'," for k in range(n, n + 8)))
    print("}")
