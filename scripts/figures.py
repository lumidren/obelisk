#!/usr/bin/env python3
"""Draw the README's figures from results/*.json. Standard library only.

    python3 scripts/figures.py          write docs/img/*-light.svg and *-dark.svg
    python3 scripts/figures.py --check  fail if a file is not what would be drawn

Every number in a figure is looked up here. None is typed in.
"""
import json
import pathlib
import re
import sys
from html import escape

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "img"
SANS = "-apple-system, 'Segoe UI', Helvetica, Arial, sans-serif"
MONO = "ui-monospace, 'SF Mono', 'Cascadia Mono', Menlo, Consolas, monospace"
THEMES = {
    "light": dict(ink="#1f2328", dim="#59636e", line="#d1d9e0", band="#f6f8fa", rest="#c3ccd5", good="#2a78d6", bad="#d03b3b",
                  pick="#b45f00", water="#cfe3f7", ground="#ffffff"),
    "dark": dict(ink="#f0f6fc", dim="#9198a1", line="#30363d", band="#151b23", rest="#4b545f", good="#3987e5", bad="#e0524d",
                 pick="#ffb347", water="#17395e", ground="#0d1117"),
}


def load():
    n = {}
    for f in sorted((ROOT / "results").glob("*.json")):
        for k, v in json.loads(f.read_text(encoding="utf-8")).items():
            n[f"{f.stem}.{k}"] = v
    return n


def group(v):
    return f"{int(v):,}".replace(",", " ")


class Svg:
    def __init__(self, w, h, title, theme):
        self.c, self.w, self.h = THEMES[theme], w, h
        self.o = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}" role="img" aria-label="{escape(title, True)}">',
                  f"<title>{escape(title)}</title>"]

    def add(self, s):
        self.o.append(s)

    def text(self, x, y, s, size=16, fill="ink", anchor="start", weight=400, mono=False, extra=""):
        self.add(f'<text x="{x:g}" y="{y:g}" font-family="{MONO if mono else SANS}" font-size="{size:g}" fill="{self.c.get(fill, fill)}" '
                 f'text-anchor="{anchor}" font-weight="{weight}"{extra} xml:space="preserve">{escape(str(s))}</text>')

    def rect(self, x, y, w, h, fill, r=0, extra=""):
        self.add(f'<rect x="{x:g}" y="{y:g}" width="{w:g}" height="{h:g}" rx="{r:g}" fill="{self.c.get(fill, fill)}"{extra}/>')

    def path(self, d, stroke, width=2, extra="", fill="none"):
        self.add(f'<path d="{d}" fill="{self.c.get(fill, fill)}" stroke="{self.c.get(stroke, stroke)}" stroke-width="{width:g}" stroke-linejoin="round" stroke-linecap="round"{extra}/>')

    def dot(self, x, y, r, fill):
        self.add(f'<circle cx="{x:g}" cy="{y:g}" r="{r:g}" fill="{self.c.get(fill, fill)}"/>')

    def tick(self, x, y, good):
        """A check mark or a cross, so that color is not the only sign."""
        if good:
            self.path(f"M{x - 7} {y} l5 5.5 l9.5 -11", "good", 3)
        else:
            self.path(f"M{x - 6} {y - 6} l12 12 M{x + 6} {y - 6} l-12 12", "bad", 3)

    def done(self):
        return "\n".join(self.o + ["</svg>"]) + "\n"


def hero(n, theme):
    """A core sample: one command on its way through every layer."""
    s = Svg(1280, 900, "OBELISK: one valve command on its way through seven layers, from the plant to the copper", theme)
    s.text(40, 92, "OBELISK", 84, weight=800, extra=' letter-spacing="2"')
    s.text(44, 130, "Every layer. No black boxes.", 24, "dim")
    s.text(1240, 92, "An industrial controller", 24, anchor="end", weight=600)
    s.text(1240, 124, "designed from the logic gates up", 24, "dim", "end")
    top, h, L = 164, 100, 226
    x = 700.0
    layers = [
        ("Plant", "a valve opens", f"{n['defence.protected_held']} of {n['defence.cases']}", "attacks held"),
        ("Control program", "one line decided it", group(n["st.diff_programs"]), "programs match a second interpreter"),
        ("Kernel", "in its time slot", f"{n['strata.jitter_worst_cycles']} cycles", "worst jitter, measured"),
        ("Processor", "one store instruction", group(n["menhir.lockstep_instructions"]), "instructions in lockstep"),
        ("Gates", "one flip-flop", f"{n['proofs.properties_proven']} of {n['proofs.properties']}", "properties proven"),
        ("Pin", "one level changes", group(n["microscope.events_traced"]), "commands traced to here"),
        ("Copper", "one trace", "next", "the board is not designed yet"),
    ]
    for i, (name, sub, big, small) in enumerate(layers):
        y = top + i * h
        if i % 2 == 0:
            s.rect(0, y, 1280, h, "band")
        last = i == 6
        s.text(40, y + 47, name, 22, "dim" if last else "ink", weight=650)
        s.text(40, y + 72, sub, 16, "dim")
        s.text(1240, y + 47, big, 26, "dim" if last else "ink", "end", 700)
        s.text(1240, y + 72, small, 16, "dim", "end")
    row = lambda i: top + i * h
    # The command itself, down through all of them. Everything else covers it.
    for a, b in [(row(0) + 84, row(1) + 31), (row(1) + 69, row(2) + 38), (row(2) + 64, row(3) + 38), (row(3) + 60, row(4) + 24), (row(4) + 76, row(5) + 28)]:
        s.path(f"M{x} {a} V{b}", "pick", 3)
    s.path(f"M{x} {row(5) + 72} V{row(6) + 14}", "dim", 3, ' stroke-dasharray="3 9"')
    # Plant: a tank, a pipe and the valve.
    y = row(0)
    s.rect(L + 74, y + 50, 116, 32, "water")
    s.path(f"M{L + 74} {y + 20} V{y + 82} H{L + 190} V{y + 20}", "dim")
    s.path(f"M{L + 190} {y + 66} H{x - 24} M{x + 24} {y + 66} H{x + 190}", "rest", 6)
    s.path(f"M{x - 24} {y + 48} L{x + 24} {y + 84} V{y + 48} L{x - 24} {y + 84} Z", "pick", 2.5, fill="ground")
    # Control program: the real line.
    y = row(1)
    code = next(l for l in (ROOT / "fw" / "water.st").read_text(encoding="utf-8").splitlines() if l.strip().startswith("v101 :="))
    s.rect(L + 60, y + 31, 650, 38, "ground", 3, f' stroke="{s.c["pick"]}" stroke-width="1.5"')
    s.text(L + 78, y + 56, code.strip(), 17, "pick", mono=True)
    # Kernel: two frames of slots.
    y = row(2)
    for k in range(2):
        a = L + 60 + k * 290
        s.rect(a, y + 38, 170, 26, "good", 3)
        s.rect(a + 174, y + 38, 112, 26, "rest", 3)
        s.text(a + 85, y + 56, "control", 14, "#ffffff", "middle", 600)
        s.text(a + 230, y + 56, "other task", 14, "ink", "middle")
    # Processor: the instruction moving through the stages.
    y = row(3)
    for r in range(3):
        for k, st in enumerate(["F", "D", "X", "M", "W"]):
            a, b = x - 130 + (k + r - 1) * 52, y + 12 + r * 26
            mine = r == 1
            s.rect(a, b, 48, 22, "pick" if mine else "line", 2, "")
            s.text(a + 24, b + 16, st, 14, "ground" if mine else "ink", "middle", 700 if mine else 400, True)
    # Gates.
    y = row(4)
    gate = lambda gx, gy, lit: s.path(f"M{gx} {gy - 14} H{gx + 14} A14 14 0 0 1 {gx + 14} {gy + 14} H{gx} Z", "pick" if lit else "dim", 2, fill="ground")
    s.path(f"M{x - 230} {y + 24} H{x - 180} M{x - 230} {y + 38} H{x - 180} M{x - 230} {y + 70} H{x - 180}", "dim")
    s.path(f"M{x - 152} {y + 31} H{x - 110} V{y + 43} H{x - 90} M{x - 152} {y + 63} H{x - 110} V{y + 57} H{x - 90} M{x - 62} {y + 50} H{x - 22}", "pick", 2.5)
    gate(x - 180, y + 31, True); gate(x - 180, y + 63, True); gate(x - 90, y + 50, True)
    s.rect(x - 22, y + 24, 44, 52, "ground", 2, f' stroke="{s.c["pick"]}" stroke-width="2.5"')
    s.text(x, y + 56, "FF", 16, "pick", "middle", 700, True)
    s.path(f"M{x + 22} {y + 50} H{x + 150}", "dim")
    # Pin: a level that rises.
    y = row(5)
    s.path(f"M{x - 260} {y + 72} H{x} V{y + 28} H{x + 230}", "pick", 3)
    # Copper: dashed, because it does not exist.
    y = row(6)
    s.path(f"M{x} {y + 14} V{y + 40} L{x + 26} {y + 66} H{x + 200}", "dim", 3, ' stroke-dasharray="3 9"')
    for b in (row(1) + 31, row(2) + 38, row(3) + 38, row(4) + 24, row(5) + 28):
        s.dot(x, b, 5, "pick")
    return s.done()


def defence(n, theme):
    rows = list(n["defence.table"].items())
    s = Svg(1000, 96 + 46 * len(rows), "What was tried against the controller, with and without its protections", theme)
    s.text(418, 28, "Protected", 17, weight=700)
    s.text(418, 52, f"{n['defence.protected_held']} of {n['defence.cases']} held", 15, "dim")
    s.text(644, 28, "Protections compiled out", 17, weight=700)
    s.text(644, 52, f"{n['defence.baseline_held']} of {n['defence.cases']} held", 15, "dim")

    def short(t):
        t = t.split(": ", 1)[1].split(", ")[0]
        t = t.replace("control task ", "").replace(" at worst", "").replace(" at the first bad index", " at once")
        return t if len(t) < 49 else t[:47].rsplit(" ", 1)[0] + " …"
    for i, (name, r) in enumerate(rows):
        y = 70 + i * 46
        if i % 2 == 0:
            s.rect(0, y, 1000, 46, "band")
        s.text(16, y + 29, name.replace("Level transmitter:", "Level sensor:"), 16)
        for x, k in ((400, "protected"), (626, "baseline")):
            ok = r[k].startswith("held")
            s.tick(x, y + 23, ok)
            s.text(x + 18, y + 29, short(r[k]), 15, "dim" if ok else "ink")
    return s.done()


def bitflips(n, theme):
    unseen = {b: sum(n[f"bitflips.{b}_{p}_{k}"] for p in ("memory", "registers") for k in ("frozen_unnoticed", "silent_corruption")) for b in ("protected", "baseline")}
    s = Svg(1000, 384, "What a random bit flip does: unnoticed errors are far rarer on the protected build", theme)
    each = n["bitflips.flips_each"]
    kinds = [("no effect seen", "rest", ["no_effect"]), ("caught: task restarted, alarm or safe state", "good", ["task_restarted", "safe_state", "alarm"]),
             ("nobody noticed", "bad", ["frozen_unnoticed", "silent_corruption"])]
    s.text(0, 30, f"{group(2 * each)} random bit flips: {unseen['protected']} went unnoticed. Without protections, {unseen['baseline']}.", 24, weight=700)
    x = 0
    for name, col, _ in kinds:
        s.rect(x, 54, 14, 14, col, 3)
        s.text(x + 22, 67, name, 15, "dim")
        x += 60 + 8.0 * len(name)
    y, X, W = 98, 176, 700
    for b in ("protected", "baseline"):
        s.text(0, y + 14, {"protected": "Protected", "baseline": "Protections out"}[b], 16, weight=700)
        for place in ("memory", "registers"):
            y += 28
            s.text(0, y + 17, place, 15, "dim")
            at = X
            bad = 0
            for _, col, keys in kinds:
                v = sum(n[f"bitflips.{b}_{place}_{k}"] for k in keys)
                w = W * v / each
                if v:
                    s.rect(at, y, max(w - 2, 2), 22, col, 2)
                at += w
                bad = v
            s.text(X + W + 10, y + 17, f"{bad} unnoticed", 15, "ink", weight=700)
            y += 8
        y += 44
    s.text(0, 372, f"{group(each)} flips per bar, one bit each, at a random moment while the simulated plant runs", 14, "dim")
    return s.done()


def power(n, theme):
    total, new, none = n["plinth.power_cuts"], n["plinth.power_cuts_new_image"], n["plinth.power_cuts_no_image"]
    cols = 38
    rows = -(-total // cols)
    s = Svg(1000, 110 + rows * 25, "Every power cut during an update left a controller that starts", theme)
    s.text(0, 30, f"{total} power cuts during updates. {none} dead controllers.", 24, weight=700)
    s.text(0, 58, "Each dot is one cut at one flash write: before, during or after it.", 16, "dim")
    for i in range(total):
        x, y = 12 + (i % cols) * 25.6, 88 + (i // cols) * 25
        kind = "bad" if i < none else "good" if i < total - new else "pick"
        s.dot(x, y, 8, kind)
    y = 100 + rows * 25
    s.dot(8, y, 7, "good")
    s.text(24, y + 5, f"{total - new - none} started the old version", 15, "dim")
    s.dot(290, y, 7, "pick")
    s.text(306, y + 5, f"{new} started the new version", 15, "dim")
    return s.done()


def tag(n, theme):
    s = Svg(1000, 330, "A task tries to write a word that carries another task's owner tag, and the processor refuses", theme)
    s.text(0, 24, "Every word of memory carries its owner", 24, weight=700)
    # The word.
    words = [("9 3 A 7 0 0 1 C", "1", "control"), ("0 0 0 0 0 4 B 0", "2", "guest"), ("F F 0 2 1 1 8 0", "1", "control")]
    for i, (v, t, who) in enumerate(words):
        y = 62 + i * 56
        s.rect(430, y, 330, 42, "band", 3, f' stroke="{s.c["line"]}"')
        s.text(595, y + 27, v, 18, "ink", "middle", mono=True)
        s.rect(766, y, 52, 42, "good" if t == "1" else "rest", 3)
        s.text(792, y + 28, t, 20, "#ffffff" if t == "1" else "ink", "middle", 700, True)
        s.text(834, y + 27, f"owned by {who}", 16, "dim")
    s.text(595, 50, "32 bits of data", 14, "dim", "middle")
    s.text(792, 50, "tag", 14, "dim", "middle")
    s.rect(0, 106, 210, 66, "band", 4, f' stroke="{s.c["dim"]}"')
    s.text(105, 134, "Task 2 is running", 17, "ink", "middle", 700)
    s.text(105, 157, "it owns tag 2", 15, "dim", "middle")
    s.path("M210 139 H416", "good", 2.5)
    s.path("M406 131 L418 139 L406 147", "good", 2.5)
    s.text(232, 130, "allowed", 15, "dim")
    s.path("M130 172 V195 H340", "bad", 2.5)
    s.tick(362, 195, False)
    s.text(150, 218, "trap, before anything changes", 15, "ink", weight=600)
    # What it costs.
    facts = [(group(n["menhir.tags_gates"]), "gates"), (f"{n['menhir.tags_gates_percent']}%", "of the design"), (group(n["menhir.tags_extra_cycles"]), "extra clock cycles"),
             (f"{n['strata.random_guests']}", "random programs tried to escape"), (group(n["strata.random_guest_escapes"]), "did")]
    x = 0
    for big, small in facts:
        s.text(x, 284, big, 32, weight=700)
        s.text(x, 308, small, 15, "dim")
        x += 120 if len(small) < 8 else 172 if len(small) < 20 else 280
    return s.done()


def timing(n, theme):
    s = Svg(1000, 300, "The control task starts at the same clock cycle of every frame, whatever its neighbour does", theme)
    s.text(0, 30, f"{n['strata.jitter_worst_cycles']} cycles of jitter, whatever the neighbour does", 24, weight=700)
    s.text(0, 58, f"{group(n['strata.jitter_starts_measured'])} starts beside {n['strata.jitter_guests']} kinds of bad neighbour. Measured in simulation, not guaranteed.", 16, "dim")
    rows = [("well behaved", [(0, .12)]), ("endless loop", [(0, 1)]), ("crashes", [(0, .04)]), ("kernel calls without end", [(k / 14, .045) for k in range(14)])]
    X, W = 210, 780
    frame = W / 3
    for i, (name, use) in enumerate(rows):
        y = 86 + i * 44
        s.text(0, y + 19, name, 16)
        for f in range(3):
            a = X + f * frame
            s.rect(a, y, frame * .22, 26, "good", 3)
            for u, w in use:
                s.rect(a + frame * (.6 + .36 * u), y, max(3, frame * .36 * w - (2 if len(use) > 1 else 0)), 26, "rest", 2)
    for f in range(3):
        a = X + f * frame
        s.path(f"M{a} 76 V262", "pick", 1.5)
    s.rect(X, 276, 14, 14, "good", 3); s.text(X + 22, 289, "control task", 15, "dim")
    s.rect(X + 140, 276, 14, 14, "rest", 3); s.text(X + 162, 289, "neighbour", 15, "dim")
    s.path(f"M{X + 270} 276 V290", "pick", 2); s.text(X + 280, 289, f"slot start, every {group(n['strata.frame_cycles'])} cycles (drawing, not to scale)", 15, "dim")
    return s.done()


def status(n, theme):
    """The milestone table of docs/PROGRESS.md as a picture."""
    rows = re.findall(r"^\| ([1-8]) \| ([^|]+) \| ([^|]+) \|$", (ROOT / "docs" / "PROGRESS.md").read_text(encoding="utf-8"), re.M)
    s = Svg(1000, 290, "Which of the eight milestones are built", theme)
    for i, (num, name, state) in enumerate(rows):
        x, y = (i % 4) * 252, (i // 4) * 146
        full = state.startswith("done") and "except" not in state
        none = state.startswith("not started")
        s.rect(x, y, 244, 134, "band", 4)
        s.text(x + 16, y + 40, num, 28, "dim" if none else "ink", weight=800)
        s.text(x + 48, y + 39, re.sub(r" \(.*", "", name).replace("Hardware language and simulator", "Hardware language").replace("Secure boot and kernel", "Boot and kernel").replace("Plant and safety tests", "Plant and attacks"), 18, "dim" if none else "ink", weight=650)
        parts = re.search(r"\((.*)\)", name)
        s.text(x + 16, y + 68, parts[1].replace("`", "") if parts else "live demo", 14, "dim", mono=bool(parts))
        s.rect(x + 16, y + 88, 212, 8, "line", 4)
        if not none:
            s.rect(x + 16, y + 88, 212 if full else 170, 8, "good", 4)
        word = "built" if full else "next: the board" if none else "built, Modbus link missing" if "Modbus" in state else "built down to the pin"
        s.text(x + 16, y + 118, word, 15, "dim" if none else "ink")
    return s.done()


FIGURES = {"status": status, "hero": hero, "defence": defence, "bitflips": bitflips, "power": power, "tag": tag, "timing": timing}


def files(numbers):
    return {OUT / f"{name}-{theme}.svg": draw(numbers, theme) for name, draw in FIGURES.items() for theme in THEMES}


def stale(numbers):
    return [p.relative_to(ROOT).as_posix() for p, text in files(numbers).items() if not p.exists() or p.read_text(encoding="utf-8") != text]


def main():
    numbers = load()
    if "--check" in sys.argv[1:]:
        old = stale(numbers)
        print("figures: " + (f"stale: {', '.join(old)}" if old else "ok"))
        return 1 if old else 0
    OUT.mkdir(parents=True, exist_ok=True)
    for p, text in files(numbers).items():
        p.write_text(text, encoding="utf-8", newline="\n")
    print(f"figures: {len(FIGURES)} drawn, light and dark")
    return 0


if __name__ == "__main__":
    sys.exit(main())
