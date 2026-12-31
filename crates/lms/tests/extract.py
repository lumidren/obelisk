#!/usr/bin/env python3
"""Pull the test cases of RFC 8554 Appendix F out of the RFC text.

    python3 crates/lms/tests/extract.py rfc8554.txt > crates/lms/tests/rfc8554.txt

The RFC text comes from https://www.rfc-editor.org/rfc/rfc8554.txt. Every hex
value is copied by this script; none was typed by hand. Page breaks and
comments are dropped, and the values of each block are joined in order.
"""
import hashlib
import re
import sys

raw = open(sys.argv[1], "rb").read()
text = raw.decode("ascii")
part = text[text.index("Appendix F.  Test Cases", text.index("Appendix E.  Example Implementation")):text.index("\nAcknowledgements")]
print("# RFC 8554, Appendix F, extracted by extract.py from https://www.rfc-editor.org/rfc/rfc8554.txt")
print(f"# SHA-256 of that file: {hashlib.sha256(raw).hexdigest()}")
blocks = re.split(r"\n   Test Case (\d) (Private Key|Public Key|Message|Signature)\n", part)
for n, kind, body in zip(blocks[1::3], blocks[2::3], blocks[3::3]):
    if kind == "Private Key":
        values = re.findall(r"^   (SEED|I) +([0-9a-f]+)\n(?: {15}([0-9a-f]+)\n)?", body, re.M)
        for tree, (name, a, b) in zip((0, 0, 1, 1), values):
            print(f"case{n}.tree{tree}.{name.lower()} = {a}{b}")
        continue
    hexes = []
    for line in body.splitlines():
        # name, value, optional comment; or a continuation line.
        m = re.match(r"^   (?:[A-Za-z]\S*(?: type)? +| {12})([0-9a-f]+)(?: +[#|].*)?$", line)
        if m:
            hexes.append(m[1])
    print(f"case{n}.{kind.lower().split()[0]} = {''.join(hexes)}")
