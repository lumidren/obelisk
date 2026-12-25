#!/usr/bin/env python3
"""Fill README number markers from results/*.json. Standard library only.

A marker looks like  <!--n:file.key-->VALUE<!--/n-->  where file is the JSON
file stem in results/ and key is a top-level key in it. Run after the test
runners; scripts/checkdocs.py fails if the README is stale.
"""
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent


def main():
    nums = {}
    for f in sorted((ROOT / "results").glob("*.json")):
        for k, v in json.loads(f.read_text(encoding="utf-8")).items():
            nums[f"{f.stem}.{k}"] = v
    readme = ROOT / "README.md"
    text = readme.read_text(encoding="utf-8")
    missing = []

    def sub(m):
        key = m.group(1)
        if key not in nums:
            missing.append(key)
            return m.group(0)
        return f"<!--n:{key}-->{nums[key]}<!--/n-->"

    new = re.sub(r"<!--n:([\w.\-]+)-->(.*?)<!--/n-->", sub, text, flags=re.S)
    if new != text:
        readme.write_text(new, encoding="utf-8", newline="\n")
    for key in missing:
        print(f"numbers: no value for '{key}'")
    print(f"numbers: {len(nums)} values available, README {'updated' if new != text else 'unchanged'}")
    return 1 if missing else 0


if __name__ == "__main__":
    sys.exit(main())
