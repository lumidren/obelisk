#!/usr/bin/env python3
"""Document checks for OBELISK. Standard library only.

Fails (exit 1) when:
  * the claims tables in README.md and docs/architecture.md differ,
  * a claim that is not 'planned' has no evidence link to an existing file,
  * a relative markdown link points at a file that does not exist,
  * a README number marker has no backing value in results/, or is stale,
  * a forbidden boast appears without a negation on the same line.
"""
import json
import pathlib
import re
import sys

import figures
import tables

ROOT = pathlib.Path(__file__).resolve().parent.parent
STRENGTHS = ("proven", "bounded", "tested", "measured", "own-check")
STATUSES = ("planned", "built") + STRENGTHS
FORBIDDEN = ("unhackable", "world's first", "worlds first", "certified",
             "production ready", "production-ready")
NEGATIONS = ("not ", "never", "no ", "cannot", "n't")

errors = []


def err(msg):
    errors.append(msg)


def read(rel):
    return (ROOT / rel).read_text(encoding="utf-8")


def claims_table(rel):
    """Return {id: (claim, strength, status, evidence)} from a markdown file."""
    out = {}
    for line in read(rel).splitlines():
        m = re.match(r"^\|\s*(C\d+)\s*\|(.*)\|\s*$", line)
        if not m:
            continue
        cells = [c.strip() for c in m.group(2).split("|")]
        if len(cells) != 4:
            err(f"{rel}: claim {m.group(1)} row has {len(cells) + 1} cells, expected 5")
            continue
        if m.group(1) in out:
            err(f"{rel}: claim {m.group(1)} appears twice")
        out[m.group(1)] = tuple(cells)
    return out


def check_claims():
    a = claims_table("README.md")
    b = claims_table("docs/architecture.md")
    if not a:
        err("README.md: no claims table found")
    for cid in sorted(set(a) | set(b), key=lambda s: int(s[1:])):
        if cid not in a:
            err(f"{cid} is in architecture.md but not in README.md")
            continue
        if cid not in b:
            err(f"{cid} is in README.md but not in architecture.md")
            continue
        ra, rb = a[cid], b[cid]
        # Evidence links are relative to each file, so compare targets resolved.
        if ra[:3] != rb[:3]:
            err(f"{cid} differs between README.md and architecture.md")
        claim, strength, status, evidence = ra
        base = strength.split("(")[0]
        if base not in STRENGTHS:
            err(f"{cid}: unknown target strength '{strength}'")
        sbase = status.split("(")[0]
        if sbase not in STATUSES:
            err(f"{cid}: unknown status '{status}'")
        for rel, row in (("README.md", ra), ("docs/architecture.md", rb)):
            links = re.findall(r"\]\(([^)#]+)(?:#[^)]*)?\)", row[3])
            if row[2] != "planned":
                if not links:
                    err(f"{rel}: {cid} is '{row[2]}' but has no evidence link")
            for target in links:
                p = (ROOT / rel).parent / target
                if not p.exists():
                    err(f"{rel}: {cid} evidence '{target}' does not exist")
    return len(a)


def check_links():
    n = 0
    for md in list(ROOT.glob("*.md")) + list((ROOT / "docs").rglob("*.md")):
        text = md.read_text(encoding="utf-8")
        for target in re.findall(r"\]\(([^)\s]+)\)", text) + re.findall(r"(?:src|srcset|href)=\"([^\"]+)\"", text):
            if re.match(r"^[a-z]+://", target) or target.startswith("#"):
                continue
            path = target.split("#")[0]
            n += 1
            if not (md.parent / path).exists():
                err(f"{md.relative_to(ROOT)}: broken link '{target}'")
    return n


def load_numbers():
    nums = {}
    res = ROOT / "results"
    if res.exists():
        for f in sorted(res.glob("*.json")):
            try:
                data = json.loads(f.read_text(encoding="utf-8"))
            except json.JSONDecodeError as e:
                err(f"results/{f.name}: invalid JSON ({e})")
                continue
            for k, v in data.items():
                nums[f"{f.stem}.{k}"] = v
    return nums


def check_numbers():
    """README numbers look like <!--n:file.key-->VALUE<!--/n--> and must match results/."""
    nums = load_numbers()
    total = 0
    for name, shown in tables.PATTERN.findall(read("README.md")):
        total += 1
        if tables.render(name, nums) != shown:
            err(f"README.md: table '{name}' is stale (run scripts/numbers.py)")
    for name in figures.stale(nums):
        err(f"{name} is stale (run scripts/figures.py)")
    for rel in ("README.md", "docs/architecture.md"):
        found = re.findall(r"<!--n:([\w.\-]+)-->(.*?)<!--/n-->", read(rel), flags=re.S)
        total += len(found)
        for key, shown in found:
            if key not in nums:
                err(f"{rel}: number '{key}' has no value in results/")
            elif str(nums[key]) != shown.strip():
                err(f"{rel}: number '{key}' shows '{shown.strip()}' but results say "
                    f"'{nums[key]}' (run scripts/numbers.py)")
    return total


def check_wording():
    for md in list(ROOT.glob("*.md")) + list((ROOT / "docs").rglob("*.md")):
        if md.name == "decisions.md":
            continue
        for i, line in enumerate(md.read_text(encoding="utf-8").splitlines(), 1):
            low = line.lower()
            for word in FORBIDDEN:
                if word in low and not any(n in low for n in NEGATIONS):
                    err(f"{md.relative_to(ROOT)}:{i}: '{word}' without a negation")


def main():
    n_claims = check_claims()
    n_links = check_links()
    n_nums = check_numbers()
    check_wording()
    if errors:
        for e in errors:
            print("FAIL " + e)
        print(f"docs: {len(errors)} problem(s)")
        return 1
    print(f"docs: ok ({n_claims} claims, {n_links} links, {n_nums} numbers)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
