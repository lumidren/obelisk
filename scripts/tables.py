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


TABLES = {"defence": defence, "sensors": sensors, "bitflips": bitflips}


def render(name, numbers):
    return TABLES[name](numbers)
