#!/usr/bin/env python3
"""Measure how much was written, layer by layer. Standard library only.

    python3 scripts/size.py          write results/size.json
    python3 scripts/size.py --check  fail if results/size.json is not what would be written

A line counts if it is not blank. Files are the ones git tracks, so build
output and scratch files never count.
"""
import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "results" / "size.json"
CODE = {".mjs", ".rs", ".bas", ".st", ".s", ".py", ".js", ".css", ".html", ".sh", ".v", ".tcl"}

# Each layer and the paths that belong to it. The first match wins.
LAYERS = [
    ("hdl", ["crates/quarry/", "crates/flint/"]),
    ("processor", ["crates/menhir/", "crates/iss/", "crates/testprogs/"]),
    ("prover", ["crates/plumb/", "crates/plumbcheck/", "crates/proofs/"]),
    ("compiler", ["crates/basalt/", "crates/rvasm/", "ref/"]),
    ("boot", ["crates/lms/", "crates/firmware/", "fw/plinth.bas", "fw/sha256.bas"]),
    ("kernel", ["fw/strata.bas", "fw/strata.s", "fw/task.bas", "fw/diag.bas", "fw/comm.bas", "fw/modbus.bas"]),
    ("plant", ["crates/cistern/", "crates/rig/", "fw/"]),
    ("microscope", ["crates/microscope/", "web/"]),
    ("board", ["board/tools/", "fpga/"]),
    ("tooling", ["crates/kit/", "scripts/"]),
]


def tracked():
    out = subprocess.run(["git", "ls-files"], cwd=ROOT, capture_output=True, text=True, check=True).stdout
    return [p for p in out.splitlines() if pathlib.PurePosixPath(p).suffix in CODE]


def measure():
    lines = {name: 0 for name, _ in LAYERS}
    files = 0
    tests = 0
    for rel in tracked():
        layer = next((name for name, roots in LAYERS if any(rel.startswith(r) for r in roots)), None)
        if layer is None:
            continue
        text = (ROOT / rel).read_text(encoding="utf-8")
        lines[layer] += sum(1 for l in text.splitlines() if l.strip())
        files += 1
        if rel.endswith(".rs"):
            tests += len(re.findall(r"^\s*#\[test\]", text, re.M))
    lock = (ROOT / "Cargo.lock").read_text(encoding="utf-8")
    packages = lock.count("[[package]]")
    external = len(re.findall(r"^source = ", lock, re.M))
    n = {f"lines_{k}": v for k, v in lines.items()}
    n.update(lines_total=sum(lines.values()), files=files, rust_tests=tests, crates=packages, external_crates=external)
    return n


def text(n):
    return json.dumps(dict(sorted(n.items())), indent=2) + "\n"


def main():
    want = text(measure())
    if "--check" in sys.argv[1:]:
        ok = OUT.exists() and OUT.read_text(encoding="utf-8") == want
        print("size: " + ("ok" if ok else "stale: run scripts/size.py"))
        return 0 if ok else 1
    OUT.write_text(want, encoding="utf-8", newline="\n")
    print(f"size: {json.loads(want)['lines_total']} lines in {json.loads(want)['files']} files")
    return 0


if __name__ == "__main__":
    sys.exit(main())
