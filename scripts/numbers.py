#!/usr/bin/env python3
"""Fill number markers in README.md and docs/architecture.md from results/*.json.

Standard library only.

A marker looks like  <!--n:file.key-->VALUE<!--/n-->  where file is the JSON
file stem in results/ and key is a top-level key in it. Run after the test
runners; scripts/checkdocs.py fails if the README is stale.
"""
import json
import pathlib
import re
import sys

import tables

ROOT = pathlib.Path(__file__).resolve().parent.parent
DOCS = ("README.md", "docs/architecture.md")


def main():
    nums = {}
    for f in sorted((ROOT / "results").glob("*.json")):
        for k, v in json.loads(f.read_text(encoding="utf-8")).items():
            nums[f"{f.stem}.{k}"] = v
    missing = []

    def sub(m):
        key = m.group(1)
        if key not in nums:
            missing.append(key)
            return m.group(0)
        return f"<!--n:{key}-->{nums[key]}<!--/n-->"

    changed = []
    for rel in DOCS:
        doc = ROOT / rel
        text = doc.read_text(encoding="utf-8")
        new = re.sub(r"<!--n:([\w.\-]+)-->(.*?)<!--/n-->", sub, text, flags=re.S)
        new = tables.PATTERN.sub(lambda m: f"<!--t:{m[1]}-->\n{tables.render(m[1], nums)}<!--/t-->", new)
        if new != text:
            doc.write_text(new, encoding="utf-8", newline="\n")
            changed.append(rel)
    for key in sorted(set(missing)):
        print(f"numbers: no value for '{key}'")
    print(f"numbers: {len(nums)} values available, updated: {', '.join(changed) or 'nothing'}")
    return 1 if missing else 0


if __name__ == "__main__":
    sys.exit(main())
