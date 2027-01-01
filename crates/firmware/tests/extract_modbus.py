#!/usr/bin/env python3
"""Pull test values out of the two Modbus specifications.

    python3 crates/firmware/tests/extract_modbus.py modbusprotocolspecification.pdf modbusoverserial.pdf > crates/firmware/tests/modbus_spec.txt

Both PDFs come from https://www.modbus.org/file/secure/. Needs pdftotext. The request and reply
examples and the CRC tables are copied by this script; no byte was typed by
hand. Page numbers are those printed in the documents.
"""
import hashlib
import re
import subprocess
import sys

app, serial = (subprocess.run(["pdftotext", "-layout", f, "-"], capture_output=True, check=True).stdout.decode("utf-8").split("\f") for f in sys.argv[1:3])
print("# Extracted by extract_modbus.py from two documents:")
print("# MODBUS Application Protocol Specification V1.1b3, MODBUS over Serial Line V1.02")
for f in sys.argv[1:3]:
    print(f"# SHA-256 of {f.split('/')[-1]}: {hashlib.sha256(open(f, 'rb').read()).hexdigest()}")


def example(name, first, pages):
    """The two columns of an example table, which may run over a page."""
    sides, split = ([], []), None
    for p in range(first, first + pages):
        lines = app[p - 1].splitlines()
        if p == first:
            lines = lines[next(i for i, l in enumerate(lines) if "Here is an example" in l or "Example of a client request" in l):]
        for line in lines:
            if line.count("Field Name") == 2:
                split = line.rindex("Field Name") - 3
                continue
            if "ENTRY" in line or "http" in line or "The contents" in line:
                if p > first or "http" not in line:
                    break
                continue
            if split is None:
                continue
            for m in re.finditer(r"([A-Z][^\n]*?) {2,}([0-9A-F]{2})(?= |$)", line):
                # The table may move a little when it continues on a new page.
                sides[m.start() > split - 12].append(m[2])
    print(f"{name}.request = {''.join(sides[0]).lower()}   # page {first}")
    print(f"{name}.reply = {''.join(sides[1]).lower()}   # page {first}")


example("read_holding", 15, 1)
example("read_input", 16, 2)
example("write_several", 30, 2)
example("exception", 47, 1)
for page in serial:
    for name in ("Hi", "Lo"):
        m = re.search(r"auchCRC" + name + r"\[\] = \{(.*?)\}", page, re.S)
        if m:
            t = re.findall(r"0x([0-9A-F]{2})", m[1])
            assert len(t) == 256, len(t)
            print(f"crc_{name.lower()} = {''.join(t).lower()}   # serial line, page 43")
m = re.search(r"frame (\w\w) (\w\w)\).*?CRC 16 of the frame is then: (\w{4})", "\f".join(serial), re.S)
print(f"crc_example = {m[1]}{m[2]}{m[3]}   # serial line, page 41")
