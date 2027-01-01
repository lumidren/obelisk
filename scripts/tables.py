"""Tables in README.md that are made from result files.

A table sits between  <!--t:name-->  and  <!--/t-->  in the document.
scripts/numbers.py writes it, scripts/checkdocs.py fails if it is stale.
Standard library only.
"""
import re

PATTERN = re.compile(r"<!--t:(\w+)-->\n(.*?)<!--/t-->", re.S)


def grid(head, rows):
    lines = ["| " + " | ".join(head) + " |", "|" + "|".join("---" for _ in head) + "|"]
    return "\n".join(lines + ["| " + " | ".join(str(c) for c in r) + " |" for r in rows]) + "\n"


def defence(n):
    return grid(["What was tried", "Protected build", "Baseline without protections"],
                [[name, r["protected"], r["baseline"]] for name, r in n["defence.table"].items()])


def sensors(n):
    def harm(h):
        parts = []
        if float(h["spilled_m3"]):
            parts.append(f"{h['spilled_m3']} m³ spilled")
        if float(h["dry_seconds"]):
            parts.append(f"pump dry for {h['dry_seconds']} s")
        if float(h["worst_chlorine_mg_per_l"]) > 0.6:
            parts.append(f"chlorine up to {h['worst_chlorine_mg_per_l']} mg/l")
        return ", ".join(parts) or "none"

    rows = [[name, "**missed**" if r["alarm"] == "missed" else r["alarm"], harm(r["checked"]), harm(r["trusting"])]
            for name, r in n["sensors.faults"].items()]
    rows.sort(key=lambda r: r[1] != "**missed**")
    return grid(["Fault", "Alarm after", "Harm with checks", "Harm without checks"], rows)


def bitflips(n):
    fates = [("no_effect", "No effect seen"), ("task_restarted", "Task restarted"), ("safe_state", "Safe state"), ("alarm", "Alarm"),
             ("frozen_unnoticed", "Frozen, unnoticed"), ("silent_corruption", "Wrong output, unnoticed")]
    rows = [[f"{build.capitalize()}, {place}"] + [n[f"bitflips.{build}_{place}_{f}"] for f, _ in fates]
            for build in ("protected", "baseline") for place in ("memory", "registers")]
    return grid(["Build and place"] + [t for _, t in fates], rows)


def copper(w):
    """The way of an output over the board, in words."""
    end = w["terminal"]
    return (f"FPGA ball {w['ball']}, module pin {w['header']}.{w['pin']}, then " + ", ".join(p["part"] for p in w["through"]) +
            f", to terminal {end['part']} ({end['title']} {end['label']}): {sum(c['mm'] for c in w['copper']):.0f} mm of track in {len(w['nets'])} nets. Designed and routed, not built.")


def journey(n):
    """The recorded command of results/journey.json, hop by hop."""
    t, pipe, gates, plant = n["journey.trace"], n["journey.pipeline"], n["journey.gates"], n["journey.plant"]
    group = lambda v: f"{int(v):,}".replace(",", " ")
    word = lambda v: ("TRUE" if v["value"] else "FALSE") if v["kind"] == "BOOL" else str(v["value"])
    o, d, f = t["origin"], t["device"], t["frame"]
    read = ", ".join(f"`{v['name']}` {word(v)}" for v in t["variables"][1:])
    bit = t["bit"]
    change = next(c["cycle"] for a, c in zip(pipe["columns"], pipe["columns"][1:]) if (a["out"] ^ c["out"]) >> bit & 1)
    seconds = plant["time"]
    rows = [
        ["Plant", f"{t['name']} is told to {'open' if t['on'] else 'close'} at plant time {int(seconds) // 60:02d}:{seconds % 60:04.1f}. Raw water stands at {plant['raw']:.2f} m."],
        ["Control program", f"`fw/water.st` line {t['line']} read {read} and stored `{t['variables'][0]['name']}` {word(t['variables'][0])}."],
        ["Kernel", f"Frame {f['index']}, in the control task's slot: the statement ran {group(o['cycle'] - f['start'])} cycles into a frame of {group(f['length'])}. Replay digest `{t['replay']}`."],
        ["Processor", f"`{d['text']}` at `0x{d['pc']}` wrote `0x{d['value']:02x}` to the output device. It was in the memory stage in cycle {group(d['cycle'])}."],
        ["Gates", f"{len(gates['gates'])} nearest of {group(gates['cone'])} gates in front of flip-flop `{gates['title']}`. Its input is {int(gates['gates'][0]['value'])} in that cycle."],
        ["Pin", f"`out_pins[{bit}]` changes in cycle {group(change)}, one cycle after the store."],
        ["Copper", copper(t["copper"])],
    ]
    return grid(["Layer", "What the recording shows"], rows)


TABLES = {"defence": defence, "sensors": sensors, "bitflips": bitflips, "journey": journey}


def render(name, numbers):
    return TABLES[name](numbers)
