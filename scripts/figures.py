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
# Blue and orange are a pair that stays apart for colour-blind readers, and
# both clear 3:1 against their background. Red only ever comes with a cross.
THEMES = {
    "light": dict(ink="#1f2328", dim="#59636e", line="#d1d9e0", band="#f6f8fa", rest="#c2c9d1", good="#257de0", bad="#dc3c3d",
                  pick="#e0611f", soft="#fdeee5", water="#cfe3f7", ground="#ffffff"),
    "dark": dict(ink="#f0f6fc", dim="#9198a1", line="#30363d", band="#151b23", rest="#4b545f", good="#338ced", bad="#eb6263",
                 pick="#e76624", soft="#3b2014", water="#17395e", ground="#0d1117"),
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


def clock(seconds):
    return f"{int(seconds) // 3600:02d}:{int(seconds) // 60 % 60:02d}:{seconds % 60:04.1f}"


def hero(n, theme):
    """The name, the tagline and four measured numbers."""
    s = Svg(1000, 320, "OBELISK. Every layer. No black boxes. An industrial controller designed from the logic gates up.", theme)
    # The mark: a monolith cut into its seven layers, and one command through all of them.
    cx, top, base, layers = 96, 64, 296, 7
    half = lambda y: 26 + (y - top) * 22 / (base - top)
    s.path(f"M{cx} 22 L{cx + half(top)} {top} H{cx - half(top)} Z", "dim", 1.5, fill="band")
    step = (base - top) / layers
    for i in range(layers):
        a, b = top + i * step, top + (i + 1) * step
        s.path(f"M{cx - half(a)} {a + 2} H{cx + half(a)} L{cx + half(b)} {b} H{cx - half(b)} Z", "dim", 1.5, fill="band")
    s.path(f"M{cx} {top + 10} V{base - 14}", "pick", 3)
    for i in range(7):
        s.dot(cx, top + (i + 0.5) * step, 4.5, "pick")
    s.text(226, 116, "OBELISK", 92, weight=800, extra=' letter-spacing="3"')
    s.text(230, 156, "Every layer. No black boxes.", 27, "dim")
    s.text(230, 192, "An industrial controller designed from the logic gates up.", 18)
    facts = [
        (group(n["size.lines_total"]), f"lines, {n['size.external_crates']} external crates"),
        (f"{n['proofs.properties_proven']} of {n['proofs.properties']}", "properties proven"),
        (group(n["menhir.lockstep_instructions"]), "instructions in lockstep"),
        (f"{n['defence.protected_held']} of {n['defence.cases']}", "attacks held, simulated"),
    ]
    for i, (big, small) in enumerate(facts):
        x = 230 + i * 192
        s.path(f"M{x} 232 V296", "line", 1.5)
        s.text(x + 14, 262, big, 28, weight=750)
        s.text(x + 14, 286, small, 12.5, "dim")
    return s.done()


def hero_narrow(n, theme):
    """The hero for a phone: the same words and numbers, stacked."""
    s = Svg(480, 372, "OBELISK. Every layer. No black boxes. An industrial controller designed from the logic gates up.", theme)
    s.rect(2, 6, 64, 5, "pick", 2.5)
    s.text(0, 96, "OBELISK", 86, weight=800, extra=' letter-spacing="2"')
    s.text(2, 134, "Every layer. No black boxes.", 26, "dim")
    s.text(2, 168, "An industrial controller designed from the logic gates up.", 16.5)
    facts = [
        (group(n["size.lines_total"]), f"lines, {n['size.external_crates']} external crates"),
        (f"{n['proofs.properties_proven']} of {n['proofs.properties']}", "properties proven"),
        (group(n["menhir.lockstep_instructions"]), "instructions in lockstep"),
        (f"{n['defence.protected_held']} of {n['defence.cases']}", "attacks held, simulated"),
    ]
    for i, (big, small) in enumerate(facts):
        x, y = 2 + (i % 2) * 240, 206 + (i // 2) * 84
        s.path(f"M{x} {y} V{y + 62}", "line", 1.5)
        s.text(x + 14, y + 30, big, 30, weight=750)
        s.text(x + 14, y + 54, small, 15, "dim")
    return s.done()


def journey(n, theme):
    """One recorded valve command, from the plant to the pin. Everything here
    is read from results/journey.json, which a test writes from a replay."""
    t, pipe, gates, plant = n["journey.trace"], n["journey.pipeline"], n["journey.gates"], n["journey.plant"]
    heights = [234, 248, 224, 284, 372, 150, 400]
    tops = [28]
    for h in heights:
        tops.append(tops[-1] + h)
    s = Svg(1000, tops[-1] + 34, f"One recorded command followed down: {t['name']} is told to open, through the control program, kernel, pipeline and gates to the pin", theme)
    c = s.c
    s.add(f"<style>@keyframes fall{{0%{{transform:translateY(0);opacity:0}}6%{{opacity:1}}94%{{opacity:1}}100%{{transform:translateY({tops[6] - tops[0]}px);opacity:0}}}}"
          ".pulse{animation:fall 7s linear infinite}@media (prefers-reduced-motion: reduce){.pulse{display:none}}</style>")
    RAIL, L, R = 30, 64, 984

    def head(i, name, note):
        y = tops[i]
        if i:
            s.path(f"M{L} {y - 12} H{R}", "line", 1)
        s.text(L, y + 26, f"{i + 1:02d}", 13, "dim", mono=True)
        s.text(L + 30, y + 27, name, 21, "ink", weight=700)
        s.text(R, y + 26, note, 13.5, "dim", "end")
        return y + 50

    def chip(x, y, text, lit=False, w=None):
        w = w or 7.9 * len(text) + 20
        s.rect(x, y, w, 26, "soft" if lit else "band", 4, f' stroke="{c["pick" if lit else "line"]}" stroke-width="{1.5 if lit else 1}"')
        s.text(x + w / 2, y + 17.5, text, 13, "ink", "middle", 600 if lit else 400, True)
        return x + w + 8

    # The rail: the command itself. Solid as far as the run was recorded; the
    # copper is looked up in the layout of a board that is not built.
    node = lambda i: tops[i] + 21
    s.path(f"M{RAIL} {node(0)} V{node(5)}", "pick", 3)
    s.path(f"M{RAIL} {node(5)} V{node(6)}", "pick", 3, ' stroke-dasharray="3 7"')
    for i in range(7):
        s.add(f'<circle cx="{RAIL}" cy="{node(i)}" r="7" fill="{c["pick"]}" stroke="{c["ground"]}" stroke-width="2"/>')
    s.add(f'<circle class="pulse" cx="{RAIL}" cy="{node(0)}" r="3.5" fill="{c["ink"]}"/>')

    # 1. Plant.
    y = head(0, "Plant", f"{t['name']} is told to {'open' if t['on'] else 'close'} at plant time {clock(t['time'])}")
    source = (ROOT / "crates" / "cistern" / "src" / "lib.rs").read_text(encoding="utf-8")
    tank_height = float(re.search(r"raw: Tank::new\([\d.]+, ([\d.]+),", source)[1])
    water = (ROOT / "fw" / "water.st").read_text(encoding="utf-8").splitlines()
    marks = [float(v) for v in re.findall(r"raw [<>] ([\d.]+)", water[t["line"] - 2])]
    py, tx, tw, th = y + 26, 300, 150, 100
    s.text(L, py - 12, "river", 13, "dim")
    s.path(f"M{L} {py} H{158} M{202} {py} H{tx + 40} V{py + 22}", "rest", 6)
    s.path(f"M158 {py - 16} L202 {py + 16} V{py - 16} L158 {py + 16} Z", "pick", 2.5, fill="soft")
    s.text(180, py - 26, t["name"], 14, weight=700, anchor="middle")
    s.text(180, py + 36, "opens" if t["on"] else "closes", 13, "dim", "middle")
    level = th * plant["raw"] / tank_height
    s.rect(tx, py + 14 + th - level, tw, level, "water")
    s.path(f"M{tx} {py + 8} V{py + 14 + th} H{tx + tw} V{py + 8}", "dim", 2)
    for m in marks:
        my = py + 14 + th - th * m / tank_height
        s.path(f"M{tx} {my} H{tx + tw}", "dim", 1, ' stroke-dasharray="4 4"')
        s.text(tx + tw + 8, my + 4, f"{m:.1f} m", 12, "dim", mono=True)
    s.text(tx + tw / 2, py + 14 + th - level / 2 + 5, f"{plant['raw']:.2f} m", 15, weight=700, anchor="middle", mono=True)
    s.text(tx + tw / 2, py + 14 + th + 20, "T-101 raw water", 12.5, "dim", "middle")
    facts = [("plant time", clock(plant["time"])), ("raw water, T-101", f"{plant['raw']:.2f} m"), ("clear well, T-201", f"{plant['clear']:.2f} m"), ("town demand", f"{plant['demand'] * 100:.0f} %")]
    for i, (k, v) in enumerate(facts):
        fy = y + 22 + i * 30
        s.path(f"M620 {fy + 9} H{R}", "line", 1)
        s.text(620, fy, k, 14, "dim")
        s.text(R, fy, v, 14, "ink", "end", 600, True)

    # 2. The control program: the statement and what it read.
    o, dv = t["origin"], t["device"]
    y = head(1, "Control program", f"fw/water.st line {t['line']} decided it")
    rows = range(t["line"] - 2, t["line"] + 1)
    s.rect(L, y, R - L, 24 * len(rows) + 16, "band", 5)
    for k, ln in enumerate(rows):
        ly = y + 8 + k * 24
        if ln == t["line"]:
            s.rect(L, ly, R - L, 24, "soft")
            s.rect(L, ly, 4, 24, "pick")
        s.text(L + 44, ly + 17, ln, 13, "dim", "end", mono=True)
        s.text(L + 60, ly + 17, water[ln - 1].strip(), 13, "ink" if ln == t["line"] else "dim", weight=600 if ln == t["line"] else 400, mono=True)
    cy = y + 24 * len(rows) + 34
    word = lambda v: ("TRUE" if v["value"] else "FALSE") if v["kind"] == "BOOL" else str(v["value"])
    s.text(L, cy + 17, "it read", 13.5, "dim")
    x = L + 64
    for v in t["variables"][1:]:
        x = chip(x, cy, f"{v['name']} {word(v)}")
    s.text(x + 4, cy + 18, "and stored", 13.5, "dim")
    chip(x + 84, cy, f"{t['variables'][0]['name']} {word(t['variables'][0])}", True)
    s.text(L, cy + 56, f"compiled to   {o['text']}   at 0x{o['pc']}, executed in cycle {group(o['cycle'])}", 13, "dim", mono=True)

    # 3. The kernel: who had the processor during that frame.
    f = t["frame"]
    y = head(2, "Kernel", f"frame {f['index']}: {group(f['length'])} cycles, {group(t['instructions'])} instructions, replayed to digest {t['replay']}")
    X, W = 190, R - 190
    lanes = ["control", "kernel", "communication", "diagnostics"]
    for k, who in enumerate(lanes):
        ly = y + k * 28
        s.text(L, ly + 15, who, 14)
        s.rect(X, ly + 9, W, 2, "line")
        for name, a, b in f["spans"]:
            if name == who:
                s.rect(X + W * (a - f["start"]) / f["length"], ly, max(W * (b - a) / f["length"], 1.5), 20, "good" if who == "control" else "rest", 2)
    for cyc in (o["cycle"], dv["cycle"]):
        mx = X + W * (cyc - f["start"]) / f["length"]
        s.path(f"M{mx:.1f} {y - 6} V{y + 112}", "pick", 1.5)
    mx = X + W * (o["cycle"] - f["start"]) / f["length"]
    s.text(mx + 14, y + 132, f"+{group(o['cycle'] - f['start'])}  the statement runs", 13, "ink", mono=True)
    s.text(mx + 14, y + 150, f"+{group(dv['cycle'] - f['start'])}  the output word is written", 13, "ink", mono=True)
    s.text(R, y + 132, f"one frame, {group(f['length'])} cycles", 13, "dim", "end")

    # 4. The processor: the store on its way through the pipeline.
    y = head(3, "Processor", f"{dv['text']}  at 0x{dv['pc']} writes 0x{dv['value']:02x} to the output device at 0x{dv['address']}")
    cols = [col for col in pipe["columns"] if dv["cycle"] - 3 <= col["cycle"] <= dv["cycle"] + 2]
    GX = 160
    cw = (R - GX) / len(cols)
    for k, col in enumerate(cols):
        at = col["cycle"] == dv["cycle"]
        s.text(GX + k * cw + cw / 2, y + 12, group(col["cycle"]), 12.5, "ink" if at else "dim", "middle", 700 if at else 400, True)
    for r, stage in enumerate(["Fetch", "Decode", "Execute", "Memory", "Output pins"]):
        ry = y + 24 + r * 34
        s.text(L, ry + 19, stage, 14, "dim" if r == 4 else "ink")
        for k, col in enumerate(cols):
            if r < 4:
                st = col["stages"][r]
                label = "" if st is None else st.get("text") or "0x" + st["pc"]
                mine = st is not None and st["pc"] == dv["pc"]
            else:
                label = f"0x{col['out']:02x}"
                mine = k > 0 and col["out"] != cols[k - 1]["out"]
            s.rect(GX + k * cw + 3, ry, cw - 6, 28, "soft" if mine else "band", 3, f' stroke="{c["pick"]}" stroke-width="1.5"' if mine else "")
            s.text(GX + k * cw + cw / 2, ry + 18.5, label, 12, "ink" if mine else "dim", "middle", 600 if mine else 400, True)
    s.text(L, y + 24 + 5 * 34 + 14, "Each column is one clock cycle, read back from the pipeline registers of the design.", 13, "dim")

    # 5. The gates in front of the flip-flop, with their values in that cycle.
    g = gates["gates"]
    y = head(4, "Gates", f"{len(g)} nearest of {group(gates['cone'])} gates in front of flip-flop {gates['title']}, cycle {group(gates['cycle'])}")
    depth = max(x["depth"] for x in g)
    NW, NH = 94, 20
    colw = (R - L - NW) / depth
    mid = y + 148
    where = {}
    for d in range(depth + 1):
        column = [x for x in g if x["depth"] == d]
        gap = min(34, 272 / max(len(column), 1))
        for k, x in enumerate(column):
            where[x["id"]] = (R - NW - d * colw, mid + (k - (len(column) - 1) / 2) * gap)
    value = {x["id"]: x["value"] for x in g}
    for lit in (False, True):   # lit wires on top
        for x in g:
            px, pyy = where[x["id"]]
            for src in x["from"]:
                if value[src] != lit:
                    continue
                sx, sy = where[src]
                s.path(f"M{sx + NW:.1f} {sy:.1f} C{sx + NW + 14:.1f} {sy:.1f} {px - 14:.1f} {pyy:.1f} {px:.1f} {pyy:.1f}", "pick" if lit else "line", 1.8 if lit else 1.2)
    for x in g:
        gx, gy = where[x["id"]]
        lit = x["value"]
        if x["cut"]:
            s.path(f"M{gx - 12:.1f} {gy:.1f} H{gx:.1f}", "dim", 1.2, ' stroke-dasharray="2 3"')
        s.rect(gx, gy - NH / 2, NW, NH, "soft" if lit else "ground", 3, f' stroke="{c["pick" if lit else "rest"]}" stroke-width="{1.5 if lit else 1}"')
        label = x["name"] or {"dff": "FF"}.get(x["kind"], x["kind"].upper())
        s.text(gx + 6, gy + 4, label, 10.5, "ink" if lit else "dim", mono=True)
        s.text(gx + NW - 6, gy + 4, int(lit), 11, "ink" if lit else "dim", "end", 700, True)
    rx, ry = where[g[0]["id"]]
    s.path(f"M{rx + NW / 2} {ry + NH / 2} V{ry + 44}", "pick", 1.8)
    s.rect(rx - 26, ry + 44, NW + 26, 42, "ground", 3, f' stroke="{c["pick"]}" stroke-width="2"')
    s.text(rx + NW / 2 - 13, ry + 62, "flip-flop", 12, "dim", "middle")
    s.text(rx + NW / 2 - 13, ry + 78, gates["title"], 12, "ink", "middle", 700, True)
    s.rect(L, y + 300 - 14, 14, 14, "soft", 3, f' stroke="{c["pick"]}" stroke-width="1.5"')
    s.text(L + 22, y + 298, "carries 1", 13, "dim")
    s.rect(L + 100, y + 300 - 14, 14, 14, "ground", 3, f' stroke="{c["rest"]}"')
    s.text(L + 122, y + 298, "carries 0", 13, "dim")
    s.text(R, y + 298, f"root gate described at {g[0]['source'].rsplit(':', 1)[0]}", 13, "dim", "end", mono=True)

    # 6. The pin, on the same cycles as the pipeline above.
    bit = t["bit"]
    y = head(5, "Pin", f"out_pins[{bit}] changes one cycle after the store")
    lo, hi = y + 50, y + 16
    s.text(L, y + 38, t["name"], 14)
    d = ""
    for k, col in enumerate(cols):
        lv = hi if col["out"] >> bit & 1 else lo
        d += (f"M{GX:.1f} {lv} " if k == 0 else f"V{lv} ") + f"H{GX + (k + 1) * cw:.1f} "
        s.text(GX + k * cw + cw / 2, lo + 24, group(col["cycle"]), 12, "dim", "middle", mono=True)
        if k:
            s.path(f"M{GX + k * cw:.1f} {hi - 6} V{lo + 6}", "line", 1)
    s.path(d.strip(), "pick", 2.5)

    # 7. The copper, from the layout files of the board.
    w = t["copper"]
    y = head(6, "Copper", f"FPGA ball {w['ball']} to terminal {w['terminal']['title']} {w['terminal']['label']}, on the routed board OBELISK-1, which is not built")
    board = json.loads((ROOT / "board" / "scope.json").read_text(encoding="utf-8"))
    mine = [tr for tr in board["tracks"] if tr[2] in w["nets"]]
    xs, ys = [p[0] for tr in mine for p in tr[3]], [p[1] for tr in mine for p in tr[3]]
    BW, BH = R - L, 290
    k = min(BW / (max(xs) - min(xs) + 14), BH / (max(ys) - min(ys) + 6))
    ox, oy = L + BW / 2 - k * (min(xs) + max(xs)) / 2, y - 6 + BH / 2 + k * (min(ys) + max(ys)) / 2
    bx, by = (lambda v: ox + k * v), (lambda v: oy - k * v)
    s.add(f'<clipPath id="board"><rect x="{L}" y="{y - 6:g}" width="{BW}" height="{BH}" rx="5"/></clipPath>')
    s.rect(L, y - 6, BW, BH, "band", 5)
    s.add('<g clip-path="url(#board)">')
    for name, _x0, y0, _x1, y1 in board["circuits"]:
        if name == "FIELD":
            s.rect(L, by(min(y1, board["height"])), BW, by(y0) - by(min(y1, board["height"])), "soft", 0, ' opacity="0.5"')
            s.text(R - 12, by(y0) - 10, "field side, 24 V", 12.5, "dim", "end")
            s.text(R - 12, by(y0) + 30, "logic side, 3.3 V", 12.5, "dim", "end")
    line = lambda tr: "M" + " L".join(f"{bx(px):.1f} {by(py):.1f}" for px, py in tr[3])
    near = lambda a, b: L - 30 < bx(a) < R + 30 and y - 40 < by(b) < y + BH + 30
    for tr in board["tracks"]:
        if tr[2] not in w["nets"] and any(near(*p) for p in tr[3]):
            s.path(line(tr), "line", max(1.2, k * tr[1] * 0.8))
    stops = {(w["part"], str(w["pin"])), (w["terminal"]["part"], w["terminal"]["pin"])} | {(p["part"], p[e]) for p in w["through"] for e in ("in", "out")}
    for part, pin, net, px, py, pw, ph, th in board["pads"]:
        if near(px, py):
            hit = (part, pin) in stops
            s.rect(round(bx(px), 1), round(by(py + ph), 1), round(k * pw, 1), round(k * ph, 1), "pick" if hit else "rest" if net in w["nets"] else "line", round(k * pw / 2, 1) if th else 1)
    for tr in mine:
        s.path(line(tr), "pick", round(k * tr[1], 1), ' stroke-dasharray="7 6"' if tr[0] else "")
    for vx, vy, net in board["vias"]:
        if net in w["nets"]:
            s.dot(round(bx(vx), 1), round(by(vy), 1), round(k * 0.3, 1), "pick")
    s.add("</g>")
    where = {b[0]: (b[2] + b[4] / 2, b[3] + b[5] / 2) for b in board["bodies"]}
    for p in w["through"]:
        px, py = where[p["part"]]
        s.text(round(bx(px), 1), round(by(py) + 4.5, 1), p["part"], 13, "ink", "middle", 700, True)
    s.text(L, y + BH + 16, f"{w['header']}.{w['pin']} > " + " > ".join(p["part"] for p in w["through"]) + f" > {w['terminal']['part']}.{w['terminal']['pin']}", 13, "ink", mono=True)
    s.text(R, y + BH + 16, "dashed: on the back of the board", 13, "dim", "end")
    s.text(L, tops[-1] + 18, f"Drawn by scripts/figures.py from results/journey.json, one command of a recorded run (seed {n["journey.seed"]}), and board/scope.json. Nothing in it is typed in.", 12.5, "dim")
    return s.done()


def stack(n, theme):
    """What was written, layer by layer, and one measured number for each."""
    rows = [
        ("Microscope", "microscope, web", "microscope", group(n["microscope.events_traced"]), f"commands traced, {n['microscope.events_failed']} failed"),
        ("Plant and attacks", "cistern, rig", "plant", f"{n['defence.protected_held']} of {n['defence.cases']}", "attacks held in simulation"),
        ("Kernel", "strata", "kernel", f"{n['strata.jitter_worst_cycles']} cycles", f"jitter over {group(n['strata.jitter_starts_measured'])} starts"),
        ("Secure boot", "plinth, lms", "boot", group(n["plinth.power_cuts"]), f"power cuts, {n['plinth.power_cuts_no_image']} dead controllers"),
        ("Compiler", "basalt, rvasm, ref", "compiler", group(n["basalt.diff_programs"] + n["st.diff_programs"]), f"programs checked, {n['basalt.diff_mismatches'] + n['st.diff_mismatches']} mismatches"),
        ("Prover", "plumb, plumbcheck", "prover", f"{n['proofs.properties_proven']} of {n['proofs.properties']}", "properties proven"),
        ("Processor", "menhir, iss", "processor", group(n["menhir.lockstep_instructions"]), f"instructions, {n['menhir.lockstep_mismatches']} mismatches"),
        ("Hardware language", "quarry, flint", "hdl", group(n["quarry.fuzz_comparisons"]), f"comparisons, {n['quarry.fuzz_mismatches']} mismatches"),
        ("Board", "board/tools", "board", f"{n['board.routed']} of {n['board.connections']}", f"connections routed, {n['board.copper_errors']} errors; not built"),
    ]
    H = 50
    s = Svg(1000, 64 + H * len(rows), "Every layer of OBELISK with its size in lines and one measured number", theme)
    s.text(0, 26, f"{group(n['size.lines_total'])} lines, {n['size.crates']} crates, {n['size.external_crates']} of them from outside.", 24, weight=700)
    most = max(n[f"size.lines_{key}"] for _, _, key, _, _ in rows)
    X, W = 236, 330
    for i, (name, crates, key, big, small) in enumerate(rows):
        y = 54 + i * H
        if i % 2 == 0:
            s.rect(0, y, 1000, H, "band")
        s.text(14, y + 22, name, 16, weight=700)
        s.text(14, y + 40, crates, 12, "dim", mono=True)
        lines = n[f"size.lines_{key}"]
        w = W * lines / most
        s.path(f"M{X} {y + 17} H{X + w - 4:.1f} a4 4 0 0 1 4 4 v8 a4 4 0 0 1 -4 4 H{X} Z", "none", 0, fill="good")
        s.text(X + w + 8, y + 30, f"{group(lines)} lines", 13, "dim")
        s.text(986, y + 22, big, 17, "ink", "end", 700)
        s.text(986, y + 40, small, 12.5, "dim", "end")
    y = 54 + len(rows) * H
    return s.done()


def proofs(n, theme):
    """Every property and how it was proven, and what the mutants say."""
    ids = sorted((k[len("proofs."):-len("_verdict")] for k in n if k.startswith("proofs.") and k.endswith("_verdict")),
                 key=lambda k: (not k[0] == "C", int(re.sub(r"\D", "", k.split("_")[0]) or 0), k))
    per, TW, TH = 5, 194, 50
    grid = -(-len(ids) // per) * (TH + 8)
    s = Svg(1000, 70 + grid + 166, "Every security property of the processor, proven on its gate netlist, and how many planted bugs were caught", theme)
    s.text(0, 26, f"{n['proofs.properties_proven']} of {n['proofs.properties']} properties proven on the gates", 24, weight=700)
    s.text(0, 52, f"{n['proofs.unsat_results_checked']} UNSAT results, {group(n['proofs.formula_clauses'])} clauses. Every proof was checked again by a separate small checker.", 15, "dim")
    for i, key in enumerate(ids):
        x, y = (i % per) * (TW + 7.5), 70 + (i // per) * (TH + 8)
        ok = str(n[f"proofs.{key}_verdict"]).startswith("proven")
        s.rect(x, y, TW, TH, "band", 4)
        s.tick(x + 22, y + 26, ok)
        s.text(x + 42, y + 22, key.replace("_", "-"), 14, weight=700, mono=True)
        s.text(x + 42, y + 40, f"induction, depth {n[f'proofs.{key}_depth']}" if ok else str(n[f"proofs.{key}_verdict"]), 12.5, "dim")
    y = 70 + grid + 40
    s.text(0, y, "Then the design was broken on purpose", 18, weight=700)
    X, W = 236, 560
    for k, (key, name) in enumerate([("security", "Protection logic"), ("core", "Rest of the processor")]):
        by = y + 24 + k * 48
        total, caught, escaped = n[f"mutation.{key}_mutants"], n[f"mutation.{key}_caught"], n[f"mutation.{key}_escaped"]
        s.text(0, by + 15, name, 15)
        s.text(0, by + 33, f"{total} planted bugs", 12.5, "dim")
        cwid = W * caught / total
        s.rect(X, by + 4, cwid - 2, 20, "good", 3)
        s.rect(X + cwid, by + 4, W * escaped / total, 20, "bad", 3)
        s.text(X + 8, by + 19, f"{caught} caught", 13, "#ffffff", weight=700)
        s.text(X + W + 10, by + 19, f"{escaped} escaped", 13, "ink", weight=700)
        s.text(X, by + 40, f"proofs caught {n[f'mutation.{key}_caught_by_proofs']}, lockstep caught {n[f'mutation.{key}_caught_by_lockstep']}", 12.5, "dim")
    return s.done()


def tag(n, theme):
    s = Svg(1000, 300, "A task tries to write a word that carries another task's owner tag, and the processor refuses", theme)
    s.text(0, 24, "Every word of memory carries its owner", 24, weight=700)
    # A drawing of the rule, not of recorded memory: the words show no values.
    for i, (t, who) in enumerate([("1", "control"), ("2", "diagnostics"), ("1", "control")]):
        y = 62 + i * 52
        s.rect(430, y, 330, 40, "band", 3, f' stroke="{s.c["line"]}"')
        s.text(595, y + 25, "32 bits of data", 14, "dim", "middle")
        s.rect(766, y, 52, 40, "good" if t == "2" else "rest", 3)
        s.text(792, y + 27, t, 19, "#ffffff" if t == "2" else "ink", "middle", 700, True)
        s.text(834, y + 25, f"owned by {who}", 15, "dim")
    s.text(792, 50, "4-bit tag", 13, "dim", "middle")
    s.rect(0, 100, 210, 64, "band", 4, f' stroke="{s.c["dim"]}"')
    s.text(105, 127, "Task 2 is running", 17, "ink", "middle", 700)
    s.text(105, 150, "it owns tag 2", 15, "dim", "middle")
    s.path("M210 134 H416", "good", 2.5)
    s.path("M406 126 L418 134 L406 142", "good", 2.5)
    s.text(232, 124, "its own word: allowed", 14, "dim")
    s.path("M130 164 V186 H416", "bad", 2.5)
    s.path("M406 178 L418 186 L406 194", "bad", 2.5)
    s.rect(288, 174, 24, 24, "ground", 12)
    s.tick(300, 186, False)
    s.text(150, 224, "another task's word: trap, before anything changes", 14, "ink", weight=600)
    facts = [(group(n["menhir.tags_gates"]), "gates"), (f"{n['menhir.tags_gates_percent']}%", "of the design"), (group(n["menhir.tags_extra_cycles"]), "extra clock cycles"),
             (group(n["menhir.lockstep_tag_faults"]), "tag faults matched the reference model")]
    x = 0
    for big, small in facts:
        s.text(x, 270, big, 30, weight=700)
        s.text(x, 292, small, 14, "dim")
        x += 120 if len(small) < 8 else 180 if len(small) < 20 else 300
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


FIGURES = {"hero": hero, "hero-narrow": hero_narrow, "journey": journey, "stack": stack, "proofs": proofs, "defence": defence, "bitflips": bitflips, "power": power, "tag": tag, "timing": timing}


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
