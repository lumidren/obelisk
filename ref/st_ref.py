#!/usr/bin/env python3
"""Reference interpreter for the Structured Text subset, and a program generator.

    python3 ref/st_ref.py run FILE [SCANS]      interpret with random inputs, print each scan
    python3 ref/st_ref.py gen SEED COUNT OUT    write COUNT random programs with their behaviour

Standard library only. Shares no code with the compiler: this file has its own
tokenizer, parser and evaluator, and runs the program tree directly instead of
translating it to another language.

What a program means here, in the parts where a choice was made:

* INT and DINT are 32-bit two's complement and wrap. `/` and MOD truncate
  towards zero. Dividing by zero stops the program (kind 2) and names the line
  of the statement. ELSIF counts as a statement of its own for that purpose.
* REAL is a 32-bit count of 1/65536. Multiplication and division work on the
  magnitudes, drop the bits below 1/65536, and wrap to 32 bits.
* AND and OR do not evaluate their right side when the left one decides.
* A FOR limit is evaluated once. The counter is an ordinary variable; it is
  stepped after each pass and not when EXIT leaves the loop.
* The inputs of a function block are all evaluated before the block runs.
* A timer advances by the scan period each time it is called.

The generator writes one JSON object per line: the source, the scan period, the
input words of every scan, and after every scan all eight output words and the
value of every variable and every function block field.
"""
import json
import random
import re
import sys

WORDS = 16
M32 = 0xFFFFFFFF


def s32(v):
    v &= M32
    return v - (1 << 32) if v >> 31 else v


class Trap(Exception):
    def __init__(self, kind, line):
        super().__init__(f"trap {kind} at line {line}")
        self.kind, self.line = kind, line


class Leave(Exception):
    """EXIT."""


class TooLong(Exception):
    pass


class Bad(Exception):
    """The program is not valid Structured Text of this subset."""


# ---- tokens ---------------------------------------------------------------

TOKEN = re.compile(
    r"""(?P<skip>\s+|//[^\n]*|\(\*.*?\*\))
      | (?P<addr>%[A-Za-z]+[0-9]+(?:\.[0-9]+)?)
      | (?P<time>(?:time|t)\#[0-9A-Za-z_]+)
      | (?P<real>[0-9][0-9_]*\.[0-9]+)
      | (?P<int>[0-9][0-9_]*)
      | (?P<id>[A-Za-z_][A-Za-z0-9_]*)
      | (?P<op>:=|<=|>=|<>|\.\.|[();:,+\-*/=<>.])""",
    re.X | re.S | re.I,
)
UNIT_MS = {"ms": 1, "s": 1000, "m": 60000, "h": 3600000}


def tokenize(text):
    out, at, line = [], 0, 1
    while at < len(text):
        m = TOKEN.match(text, at)
        if not m:
            raise Bad(f"line {line}: unexpected {text[at]!r}")
        kind, s = m.lastgroup, m.group()
        if kind == "int":
            out.append(("int", int(s.replace("_", "")), line))
        elif kind == "real":
            whole, frac = s.replace("_", "").split(".")
            # Nearest multiple of 1/65536, halves upwards.
            scaled = (int(whole + frac) * 65536 * 2 + 10 ** len(frac)) // (2 * 10 ** len(frac))
            out.append(("real", scaled, line))
        elif kind == "time":
            body = s.split("#", 1)[1].replace("_", "").lower()
            parts = re.findall(r"([0-9]+)([a-z]+)", body)
            if "".join(a + b for a, b in parts) != body:
                raise Bad(f"line {line}: bad TIME literal")
            out.append(("time", sum(int(a) * UNIT_MS[b] for a, b in parts), line))
        elif kind == "addr":
            m2 = re.fullmatch(r"%([IQ])(?:X([0-9]+)\.([0-9]+)|W([0-9]+))", s.upper())
            if not m2:
                raise Bad(f"line {line}: bad address {s}")
            if m2[4] is None:
                out.append(("addr", (m2[1], int(m2[2]), int(m2[3])), line))
            else:
                out.append(("addr", (m2[1], int(m2[4]), None), line))
        elif kind == "id":
            out.append(("id", s.lower(), line))
        elif kind == "op":
            out.append((s, s, line))
        line += s.count("\n")
        at = m.end()
    out.append(("end", None, line))
    return out


# ---- parser ---------------------------------------------------------------
# Expressions are tuples (operation, type, ...). Statements are (operation, line, ...).

INPUTS = {
    "ton": (("in", "BOOL"), ("pt", "TIME")),
    "tof": (("in", "BOOL"), ("pt", "TIME")),
    "r_trig": (("clk", "BOOL"),),
    "f_trig": (("clk", "BOOL"),),
    "sr": (("s1", "BOOL"), ("r", "BOOL")),
    "rs": (("s", "BOOL"), ("r1", "BOOL")),
    "ctu": (("cu", "BOOL"), ("r", "BOOL"), ("pv", "INT")),
}
# Every stored field; the second entry is None for a field a program cannot read.
FIELDS = {
    "ton": (("et", "TIME"), ("q", "BOOL")),
    "tof": (("et", "TIME"), ("q", "BOOL")),
    "r_trig": (("q", "BOOL"), ("m", None)),
    "f_trig": (("q", "BOOL"), ("m", None)),
    "sr": (("q1", "BOOL"),),
    "rs": (("q1", "BOOL"),),
    "ctu": (("cv", "INT"), ("q", "BOOL"), ("m", None)),
}
TYPES = {"bool": "BOOL", "int": "INT", "dint": "INT", "time": "TIME", "real": "REAL"}
BINDING = {"or": 1, "xor": 2, "and": 3, "=": 4, "<>": 4, "<": 5, "<=": 5, ">": 5, ">=": 5, "+": 6, "-": 6, "*": 7, "/": 7, "mod": 7}


class Parser:
    def __init__(self, text):
        self.t, self.k = tokenize(text), 0
        self.kinds = {}   # variable -> type, or ("addr", type, where), or ("fb", block)
        self.start = {}   # stored value -> initial value
        self.order = []

    def bad(self, why):
        raise Bad(f"line {self.t[self.k][2]}: {why}")

    def sees(self, *words):
        kind, v, _ = self.t[self.k]
        return v in words if kind == "id" else kind in words and kind not in ("int", "real", "time", "addr", "end")

    def take(self, *words):
        if self.sees(*words):
            self.k += 1
            return self.t[self.k - 1][1]
        return None

    def must(self, *words):
        return self.take(*words) or self.bad(f"expected {' or '.join(words)}")

    def of(self, kind):
        if self.t[self.k][0] != kind:
            self.bad(f"expected {kind}")
        self.k += 1
        return self.t[self.k - 1][1]

    def program(self):
        self.must("program")
        self.name = self.of("id")
        while self.take("var"):
            while not self.take("end_var"):
                self.declaration()
        self.body = self.statements("end_program")
        self.must("end_program")
        if self.t[self.k][0] != "end":
            self.bad("text after END_PROGRAM")
        return self

    def declaration(self):
        names = [self.of("id")]
        while self.take(","):
            names.append(self.of("id"))
        where = self.of("addr") if self.take("at") else None
        self.must(":")
        ty = self.of("id")
        for n in names:
            if n in self.kinds:
                self.bad(f"{n} declared twice")
        if ty in INPUTS:
            self.kinds[names[0]] = ("fb", ty)
            for f, _ in FIELDS[ty]:
                self.start[f"{names[0]}__{f}"] = 0
        elif ty not in TYPES:
            self.bad("unknown type")
        elif where:
            self.kinds[names[0]] = ("addr", TYPES[ty], where)
        else:
            first = 0
            if self.take(":="):
                e = self.expression()
                if e[1] != TYPES[ty]:
                    self.bad("initial value has the wrong type")
                first = Machine.constant(e)
            for n in names:
                self.kinds[n] = TYPES[ty]
                self.start[n] = first
        self.must(";")

    # Precedence climbing.
    def expression(self, floor=1):
        left = self.operand()
        while True:
            kind, op, _ = self.t[self.k]
            if kind not in ("id", op) or BINDING.get(op, 0) < floor:
                return left
            self.k += 1
            right = self.expression(BINDING[op] + 1)
            a, b = left[1], right[1]
            if a != b:
                self.bad(f"{op} between {a} and {b}")
            allowed = {
                "and": "BOOL", "or": "BOOL", "xor": "BOOL", "mod": "INT", "=": "BOOL INT TIME REAL", "<>": "BOOL INT TIME REAL",
                "*": "INT REAL", "/": "INT REAL",
            }.get(op, "INT TIME REAL")
            if a not in allowed.split():
                self.bad(f"{op} on {a}")
            result = "BOOL" if BINDING[op] in (4, 5) else a
            left = (op, result, left, right)

    def operand(self):
        kind, v, _ = self.t[self.k]
        if self.take("not"):
            e = self.operand()
            return ("not", "BOOL", e) if e[1] == "BOOL" else self.bad("NOT on a number")
        if self.take("-"):
            e = self.operand()
            return ("neg", e[1], e) if e[1] != "BOOL" else self.bad("- on BOOL")
        if self.take("("):
            e = self.expression()
            self.must(")")
            return e
        self.k += 1
        if kind in ("int", "real", "time"):
            return ("lit", kind.upper(), s32(v))
        if kind != "id":
            self.bad("expected an expression")
        if v in ("true", "false"):
            return ("lit", "BOOL", int(v == "true"))
        if v in ("int_to_real", "real_to_int"):
            self.must("(")
            e = self.expression()
            self.must(")")
            src, dst = v.upper().split("_TO_")
            return (v, dst, e) if e[1] == src else self.bad(f"{v} of {e[1]}")
        k = self.kinds.get(v)
        if k is None:
            self.bad(f"unknown name {v}")
        if isinstance(k, str):
            return ("var", k, v)
        if k[0] == "addr":
            return ("io", k[1], k[2])
        self.must(".")
        f = self.of("id")
        ty = dict(FIELDS[k[1]]).get(f)
        return ("var", ty, f"{v}__{f}") if ty else self.bad(f"no output {f}")

    def want(self, ty):
        e = self.expression()
        return e if e[1] == ty else self.bad(f"expected {ty}, found {e[1]}")

    def statements(self, *ends):
        out = []
        while not self.sees(*ends) and not ("int" in ends and self.t[self.k][0] in ("int", "-")):
            if self.t[self.k][0] == "end":
                self.bad(f"expected {ends[0]}")
            s = self.statement()
            if s:
                out.append(s)
        return out

    def statement(self):
        line = self.t[self.k][2]
        if self.take(";"):
            return None
        if self.take("exit"):
            self.must(";")
            return ("exit", line)
        if self.take("if"):
            arms = []
            while True:
                c = self.want("BOOL")
                self.must("then")
                arms.append((line, c, self.statements("elsif", "else", "end_if")))
                line2 = self.t[self.k][2]
                if not self.take("elsif"):
                    break
                line = line2
            rest = self.statements("end_if") if self.take("else") else []
            self.must("end_if")
            self.take(";")
            return ("if", arms[0][0], arms, rest)
        if self.take("while"):
            c = self.want("BOOL")
            self.must("do")
            body = self.statements("end_while")
            self.must("end_while")
            self.take(";")
            return ("while", line, c, body)
        if self.take("for"):
            v = self.of("id")
            if self.kinds.get(v) != "INT":
                self.bad("a FOR counter is an INT")
            self.must(":=")
            a = self.want("INT")
            self.must("to")
            b = self.want("INT")
            step = 1
            if self.take("by"):
                sign = -1 if self.take("-") else 1
                step = sign * self.of("int") or self.bad("BY 0")
            self.must("do")
            body = self.statements("end_for")
            self.must("end_for")
            self.take(";")
            return ("for", line, v, a, b, step, body)
        if self.take("case"):
            sel = self.want("INT")
            self.must("of")
            arms, rest = [], []
            while not self.sees("else", "end_case"):
                ranges = [self.label()]
                while self.take(","):
                    ranges.append(self.label())
                self.must(":")
                arms.append((ranges, self.statements("else", "end_case", "int")))
            if self.take("else"):
                rest = self.statements("end_case")
            self.must("end_case")
            self.take(";")
            return ("case", line, sel, arms, rest)
        n = self.of("id")
        k = self.kinds.get(n) or self.bad(f"unknown name {n}")
        if k[0] == "fb":
            self.must("(")
            given = {}
            while not self.sees(")"):
                p = self.of("id")
                ty = dict(INPUTS[k[1]]).get(p) or self.bad(f"no input {p}")
                self.must(":=")
                given[p] = self.want(ty)
                if not self.take(","):
                    break
            self.must(")")
            self.must(";")
            return ("fb", line, n, k[1], [given.get(p) for p, _ in INPUTS[k[1]]])
        self.must(":=")
        if isinstance(k, str):
            s = ("set", line, n, self.want(k))
        elif k[2][0] == "I":
            self.bad(f"{n} is an input")
        else:
            s = ("out", line, k[2], self.want(k[1]))
        self.must(";")
        return s

    def label(self):
        def one():
            sign = -1 if self.take("-") else 1
            return s32(sign * self.of("int"))
        lo = one()
        return (lo, one()) if self.take("..") else (lo, lo)


# ---- evaluator ------------------------------------------------------------

def truncated(a, b):
    q = abs(a) // abs(b)
    return -q if (a < 0) != (b < 0) else q


class Machine:
    def __init__(self, prog, dt):
        self.p, self.dt = prog, dt
        self.v = dict(prog.start)
        self.i, self.q = [0] * WORDS, [0] * WORDS
        self.fuel = 0
        self.used = set()

    @staticmethod
    def constant(e):
        op = e[0]
        if op == "lit":
            return e[2]
        if op == "neg":
            return s32(-Machine.constant(e[2]))
        if op == "not":
            return 1 - Machine.constant(e[2])
        raise Bad("initial values are constants")

    def ev(self, e, line):
        op = e[0]
        if op == "lit":
            return e[2]
        if op == "var":
            return self.v[e[2]]
        if op == "io":
            side, w, bit = e[2]
            word = (self.i if side == "I" else self.q)[w]
            return s32(word) if bit is None else word >> bit & 1
        self.used.add((op, e[1]))
        a = self.ev(e[2], line)
        if op == "not":
            return 1 - a
        if op == "neg":
            return s32(-a)
        if op == "int_to_real":
            return s32(a * 65536)
        if op == "real_to_int":
            return truncated(a, 65536)
        if op == "and" and not a:
            return 0
        if op == "or" and a:
            return 1
        b = self.ev(e[3], line)
        if op in ("and", "or"):
            return b
        if op == "xor":
            return a ^ b
        if op in ("/", "mod") and b == 0:
            raise Trap(2, line)
        real = e[1] == "REAL"
        if op == "+":
            return s32(a + b)
        if op == "-":
            return s32(a - b)
        if op == "*":
            if real:
                m = abs(a) * abs(b) >> 16
                return s32(-m if (a < 0) != (b < 0) else m)
            return s32(a * b)
        if op == "/":
            return s32(truncated(a * 65536, b) if real else truncated(a, b))
        if op == "mod":
            return a - b * truncated(a, b)
        return int({"=": a == b, "<>": a != b, "<": a < b, "<=": a <= b, ">": a > b, ">=": a >= b}[op])

    def run(self, body):
        for s in body:
            self.fuel -= 1
            if self.fuel < 0:
                raise TooLong()
            self.one(s)

    def one(self, s):
        op, line = s[0], s[1]
        self.used.add(op if op != "fb" else s[3])
        if op == "set":
            self.v[s[2]] = self.ev(s[3], line)
        elif op == "out":
            _, w, bit = s[2]
            x = self.ev(s[3], line)
            self.q[w] = x & M32 if bit is None else self.q[w] & ~(1 << bit) | x << bit
        elif op == "if":
            for arm_line, c, body in s[2]:
                if self.ev(c, arm_line):
                    return self.run(body)
            self.run(s[3])
        elif op == "case":
            x = self.ev(s[2], line)
            for ranges, body in s[3]:
                if any(lo <= x <= hi for lo, hi in ranges):
                    return self.run(body)
            self.run(s[4])
        elif op == "exit":
            raise Leave()
        elif op == "while":
            try:
                while self.ev(s[2], line):
                    self.fuel -= 1
                    self.run(s[3])
                    if self.fuel < 0:
                        raise TooLong()
            except Leave:
                pass
        elif op == "for":
            _, _, v, a, b, step, body = s
            self.v[v] = self.ev(a, line)
            limit = self.ev(b, line)
            try:
                while self.v[v] <= limit if step > 0 else self.v[v] >= limit:
                    self.fuel -= 1
                    self.run(body)
                    if self.fuel < 0:
                        raise TooLong()
                    self.v[v] = s32(self.v[v] + step)
            except Leave:
                pass
        else:
            self.block(s[2], s[3], [0 if e is None else self.ev(e, line) for e in s[4]])

    def block(self, name, kind, x):
        g = lambda f: self.v[f"{name}__{f}"]

        def put(f, val):
            self.v[f"{name}__{f}"] = int(val)

        if kind in ("ton", "tof"):
            on, pt = x
            timing = bool(on) == (kind == "ton")
            if not timing:
                put("et", 0)
            elif g("et") < pt:
                put("et", min(g("et") + self.dt, pt))
            done = timing and g("et") >= pt
            if kind == "ton":
                put("q", done)
            elif on:
                put("q", 1)
            elif done:
                put("q", 0)
        elif kind in ("r_trig", "f_trig"):
            now = x[0] if kind == "r_trig" else 1 - x[0]
            before = g("m") if kind == "r_trig" else 1 - g("m")
            put("q", now and not before)
            put("m", x[0])
        elif kind == "sr":      # set dominates
            put("q1", x[0] or (g("q1") and not x[1]))
        elif kind == "rs":      # reset dominates
            put("q1", not x[1] and (x[0] or g("q1")))
        else:
            cu, r, pv = x
            if r:
                put("cv", 0)
            elif cu and not g("m") and g("cv") < 0x7FFFFFFF:
                put("cv", g("cv") + 1)
            put("m", cu)
            put("q", g("cv") >= pv)

    def scan(self, inputs, fuel=4000):
        self.i, self.fuel = inputs, fuel
        self.run(self.p.body)


# ---- generator ------------------------------------------------------------

class Gen:
    """Random programs that are valid by construction, one statement per line."""

    def __init__(self, seed):
        self.r = random.Random(seed)
        self.lines, self.depth, self.loops = [], 1, 0
        self.names = {"BOOL": [], "INT": [], "TIME": [], "REAL": []}
        self.reads = {t: [] for t in self.names}
        self.fbs, self.counters = [], []

    def lit(self, ty):
        r = self.r
        if ty == "BOOL":
            return r.choice(["TRUE", "FALSE"])
        if ty == "TIME":
            return r.choice(["T#0ms", "T#10ms", "T#25ms", "T#40ms", "T#1s", "T#1m30s", "TIME#1h_5ms", f"T#{r.randrange(80)}ms"])
        if ty == "INT":
            v = r.choice([0, 1, 2, 3, 7, 10, 100, r.randrange(1000), r.randrange(1 << 31), 2147483647, 65536])
            return str(v) if v < 10000 or r.random() < 0.7 else f"{v:_}"
        return r.choice(["0.0", "1.0", "0.5", "2.25", "3.14159", "0.00001", f"{r.randrange(200)}.{r.randrange(1000):03}", f"{r.randrange(32767)}.99999"])

    def expr(self, ty, d):
        r = self.r
        if d <= 0 or r.random() < 0.2:
            if self.reads[ty] and r.random() < 0.7:
                return self.case(r.choice(self.reads[ty]))
            e = self.lit(ty)
            return f"-{e}" if ty in ("INT", "REAL") and r.random() < 0.25 else e
        sub = lambda t: self.expr(t, d - 1)
        if ty == "BOOL":
            k = r.randrange(9)
            if k < 4:
                t = r.choice(["INT", "INT", "REAL", "TIME"])
                return f"({sub(t)} {r.choice(['=', '<>', '<', '<=', '>', '>='])} {sub(t)})"
            if k == 4:
                return f"({sub('BOOL')} {r.choice(['=', '<>'])} {sub('BOOL')})"
            if k == 5:
                return f"NOT {self.wrap(sub('BOOL'))}"
            a, b, c = sub("BOOL"), sub("BOOL"), sub("BOOL")
            # Without brackets, so that precedence is exercised.
            o = [self.case(r.choice(["AND", "OR", "XOR"])) for _ in range(2)]
            return f"({a} {o[0]} {b} {o[1]} {c})"
        if ty == "TIME":
            return f"({sub('TIME')} {r.choice('+-')} {sub('TIME')})"
        if ty == "REAL" and r.random() < 0.2:
            return f"INT_TO_REAL({sub('INT')})"
        if ty == "INT" and r.random() < 0.15:
            return f"REAL_TO_INT({sub('REAL')})"
        if r.random() < 0.12:
            return f"-{self.wrap(sub(ty))}"
        ops = ["+", "-", "*", "/"] + (["MOD"] if ty == "INT" else [])
        a, b, c = sub(ty), sub(ty), sub(ty)
        o1, o2 = r.choice(ops), r.choice(ops)
        if o1 in ("/", "MOD") and r.random() < 0.8:      # mostly a divisor that is not zero
            b = {"INT": str(r.randrange(1, 50)), "REAL": f"{r.randrange(1, 50)}.5"}[ty]
        if o2 in ("/", "MOD") and r.random() < 0.8:
            c = {"INT": str(r.randrange(1, 50)), "REAL": f"0.{r.randrange(1, 100):02}1"}[ty]
        return f"({a} {o1} {b} {o2} {c})" if r.random() < 0.5 else f"({a} {o1} {b})"

    def wrap(self, e):
        return e if e.startswith("(") else f"({e})"

    def case(self, s):
        return self.r.choice([s, s, s.upper(), s.lower()])

    def add(self, s):
        self.lines.append("    " * self.depth + s)

    def block(self, n, d):
        self.depth += 1
        for _ in range(self.r.randint(1, n)):
            self.stmt(d)
        self.depth -= 1

    def stmt(self, d):
        r = self.r
        k = r.random()
        if d <= 0 or k < 0.45:
            ty = r.choice(["BOOL", "BOOL", "INT", "INT", "REAL", "TIME"])
            if not self.names[ty]:
                ty = "INT"
            self.add(f"{self.case(r.choice(self.names[ty]))} := {self.expr(ty, r.randint(0, 3))};")
        elif k < 0.62 and self.fbs:
            n, kind = r.choice(self.fbs)
            args = [(p, t) for p, t in INPUTS[kind] if r.random() < 0.93]
            r.shuffle(args)
            text = ", ".join(f"{p.upper()} := {self.expr(t, 1) if t != 'TIME' or r.random() < 0.3 else self.lit(t)}" for p, t in args)
            self.add(f"{n}({text});")
        elif k < 0.78:
            self.add(f"IF {self.expr('BOOL', 2)} THEN")
            self.block(3, d - 1)
            while r.random() < 0.35:
                self.add(f"ELSIF {self.expr('BOOL', 2)} THEN")
                self.block(2, d - 1)
            if r.random() < 0.5:
                self.add("ELSE")
                self.block(2, d - 1)
            self.add("END_IF;")
        elif k < 0.88:
            self.add(f"CASE {self.expr('INT', 1)} MOD {r.randint(3, 9)} OF")
            self.depth += 1
            for _ in range(r.randint(1, 4)):
                labels = []
                for _ in range(r.randint(1, 3)):
                    a = r.randint(-4, 8)
                    labels.append(f"{a}..{a + r.randint(-1, 3)}" if r.random() < 0.3 else str(a))
                self.add(", ".join(labels) + ":")
                self.block(2, d - 1)
            self.depth -= 1
            if r.random() < 0.6:
                self.add("ELSE")
                self.block(2, d - 1)
            self.add("END_CASE;")
        elif self.loops < len(self.counters):
            v = self.counters[self.loops]
            self.loops += 1
            if r.random() < 0.6:
                by = r.choice([1, 1, 2, 3, -1, -2])
                a, b = r.randint(-3, 3), r.randint(3, 9)
                lo, hi = (a, f"({self.expr('INT', 1)}) MOD {b}") if by > 0 else (b, f"({self.expr('INT', 1)}) MOD 5")
                self.add(f"FOR {v} := {lo} TO {hi}{'' if by == 1 else f' BY {by}'} DO")
                self.block(2, d - 1)
                end = "END_FOR;"
            else:
                self.add(f"{v} := {r.randint(0, 7)};")
                self.add(f"WHILE {v} > 0 {r.choice(['AND', 'AND NOT'])} {self.wrap(self.expr('BOOL', 1))} DO")
                self.depth += 1
                self.add(f"{v} := {v} - 1;")
                self.depth -= 1
                self.block(2, d - 1)
                end = "END_WHILE;"
            if r.random() < 0.4:
                self.add(f"    IF {self.expr('BOOL', 1)} THEN EXIT; END_IF;")
            self.add(end)
            self.loops -= 1

    def program(self):
        r = self.r
        decl = []
        for ty in self.names:
            for i in range(r.randint(1, 3)):
                n = f"{ty[0].lower()}_{i}"
                first = ""
                if r.random() < 0.5:
                    first = " := " + ("-" if ty in ("INT", "REAL") and r.random() < 0.3 else "") + self.lit(ty)
                decl.append(f"{n} : {'DINT' if ty == 'INT' and r.random() < 0.3 else ty}{first};")
                self.names[ty].append(n)
                self.reads[ty].append(n)
        decl.append("n1, n2 : INT;")
        self.counters = ["n1", "n2"]
        self.reads["INT"] += self.counters
        for i in range(r.randint(1, 4)):
            decl.append(f"ix{i} AT %IX{r.randint(0, 1)}.{r.choice([0, 1, 2, 31])} : BOOL;")
            self.reads["BOOL"].append(f"ix{i}")
        for i in range(r.randint(1, 3)):
            ty = r.choice(["INT", "INT", "REAL", "TIME"])
            decl.append(f"iw{i} AT %IW{i + 2} : {ty};")
            self.reads[ty].append(f"iw{i}")
        for i in range(r.randint(1, 4)):
            decl.append(f"qx{i} AT %QX{r.randint(0, 1)}.{r.choice([0, 1, 5, 31])} : BOOL;")
            self.names["BOOL"].append(f"qx{i}")
            self.reads["BOOL"].append(f"qx{i}")
        for i in range(r.randint(1, 3)):
            ty = r.choice(["INT", "INT", "REAL", "TIME"])
            decl.append(f"qw{i} AT %QW{r.randint(2, 7)} : {ty};")
            self.names[ty].append(f"qw{i}")
            self.reads[ty].append(f"qw{i}")
        for i in range(r.randint(1, 4)):
            kind = r.choice(list(INPUTS))
            n = f"fb{i}"
            decl.append(f"{n} : {kind.upper()};")
            self.fbs.append((n, kind))
            for f, t in FIELDS[kind]:
                if t:
                    self.reads[t].append(f"{n}.{f}")
        for _ in range(r.randint(3, 9)):
            self.stmt(3)
        body = "\n".join(self.lines)
        if r.random() < 0.3:
            body = "    (* a comment\n       over two lines *)\n" + body
        return "PROGRAM p\nVAR\n    " + "\n    ".join(decl) + "\nEND_VAR\n" + body + "\nEND_PROGRAM\n"


def stimulus(r, scans):
    """Bits are held for a while, words mix small and arbitrary values."""
    words = [0] * WORDS
    for _ in range(scans):
        for w in range(WORDS):
            if r.random() < 0.4:
                words[w] = r.choice([r.randrange(4), r.randrange(100), (-r.randrange(100)) & M32, r.getrandbits(32), r.randrange(1 << 20)])
        yield list(words)


def snapshot(m):
    return m.q[:] + [m.v[n] & M32 for n in m.v]


def generate(seed, count, path):
    written = skipped = 0
    used = set()
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        while written < count:
            src = Gen(seed).program()
            r = random.Random(seed * 7919 + 1)
            dt = r.choice([1, 10, 10, 25])
            m = Machine(Parser(src).program(), dt)
            rec = {"seed": seed, "src": src, "dt": dt, "names": list(m.v), "in": [], "state": [], "halt": 0}
            seed += 1
            try:
                for words in stimulus(r, 12):
                    rec["in"].append(words)
                    try:
                        m.scan(words)
                    except Trap as t:
                        rec["halt"] = t.kind << 12 | t.line
                    rec["state"].append(snapshot(m))
                    if rec["halt"]:
                        break
            except TooLong:
                skipped += 1
                continue
            used |= m.used
            f.write(json.dumps(rec, separators=(",", ":")) + "\n")
            written += 1
    # Nothing the language offers may be missing from what actually ran.
    want = {"set", "out", "if", "case", "for", "while", "exit", *INPUTS}
    want |= {(o, "BOOL") for o in ("and", "or", "xor", "not", "=", "<>", "<", "<=", ">", ">=")}
    want |= {(o, t) for t in ("INT", "REAL") for o in "+-*/"} | {("mod", "INT"), ("neg", "INT"), ("neg", "REAL"), ("+", "TIME"), ("-", "TIME")}
    want |= {("int_to_real", "REAL"), ("real_to_int", "INT")}
    missing = sorted(map(str, want - used))
    print(f"{written} programs written, {skipped} skipped as too long, never executed: {', '.join(missing) or 'nothing'}")
    return 1 if missing and count >= 200 else 0


def main(argv):
    if len(argv) >= 2 and argv[0] == "run":
        with open(argv[1], encoding="utf-8") as f:
            m = Machine(Parser(f.read()).program(), 10)
        for n, words in enumerate(stimulus(random.Random(1), int(argv[2]) if len(argv) > 2 else 5)):
            try:
                m.scan(words)
            except Trap as t:
                print(f"scan {n}: {t}")
                return 0
            print(f"scan {n}: in {words} out {m.q} {m.v}")
        return 0
    if len(argv) == 4 and argv[0] == "gen":
        return generate(int(argv[1]), int(argv[2]), argv[3])
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
