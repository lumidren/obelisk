#!/usr/bin/env python3
"""Reference interpreter for Basalt. Standard library only.

This is the independent side of the compiler tests (claim C9, decision
D-013). It shares nothing with the compiler: a different language, its own
tokenizer and parser, and a direct evaluator written from the language rules:

  * integers are u32, i32 and u8; arithmetic wraps; u8 wraps at 8 bits
  * an expression made only of integer literals takes the type of the other
    operand, or of the place it is assigned to; u32 otherwise, and always u32
    directly under a cast
  * / and % by zero trap; an array index out of range traps; a range passed
    to a function must satisfy lo <= hi <= len
  * a shift uses the low five bits of its amount; >> is arithmetic on i32
  * every variable starts at zero
  * operands are evaluated left to right; in `a[i] = v` the value is
    evaluated first, then the index, then the bounds are checked

A program's observable behaviour is the list of values passed to trace()
and its halt code: main's result (low 16 bits), the argument of halt(), or
for a trap `kind << 12 | source line` with kind 1 (bounds) or 2 (division).

Usage:
  basalt_ref.py run FILE              print the trace and halt code
  basalt_ref.py gen SEED COUNT OUT    write COUNT random programs with their
                                      expected behaviour, one JSON per line
"""
import json
import random
import re
import sys

M32 = 0xFFFFFFFF
INT_TYPES = ("u32", "i32", "u8")
SCALARS = INT_TYPES + ("bool",)


class Halt(Exception):
    def __init__(self, code):
        self.code = code & 0xFFFF


class Timeout(Exception):
    pass


class Return(Exception):
    def __init__(self, value):
        self.value = value


class Break(Exception):
    pass


class Continue(Exception):
    pass


# ---- tokenizer ---------------------------------------------------------------

TOKEN = re.compile(r"""
    (?P<ws>[ \t\r]+) | (?P<nl>\n) | (?P<comment>//[^\n]*) |
    (?P<num>0x[0-9a-fA-F_]+|0b[01_]+|[0-9][0-9_]*) |
    (?P<chr>'(?:\\.|[^\\])') |
    (?P<id>[A-Za-z_][A-Za-z0-9_]*) |
    (?P<op>&&|\|\||==|!=|<=|>=|<<|>>|->|\.\.|[(){}\[\],;:=+\-*/%&|^~!<>@])
""", re.X)

ESC = {"n": 10, "r": 13, "t": 9, "0": 0, "\\": 92, "'": 39}


def tokenize(src):
    out, line, i = [], 1, 0
    while i < len(src):
        m = TOKEN.match(src, i)
        if not m:
            raise SyntaxError(f"line {line}: unexpected {src[i]!r}")
        i = m.end()
        kind = m.lastgroup
        text = m.group()
        if kind == "nl":
            line += 1
        elif kind == "num":
            out.append(("num", int(text.replace("_", ""), 0), line))
        elif kind == "chr":
            body = text[1:-1]
            out.append(("num", ESC[body[1]] if body[0] == "\\" else ord(body), line))
        elif kind in ("id", "op"):
            out.append((kind, text, line))
    out.append(("eof", None, line))
    return out


# ---- parser ------------------------------------------------------------------
# Trees are tuples: (kind, line, ...).

LEVELS = [["||"], ["&&"], ["==", "!=", "<=", ">=", "<", ">"], ["|"], ["^"], ["&"],
          ["<<", ">>"], ["+", "-"], ["*", "/", "%"]]


class Parser:
    def __init__(self, src):
        self.t = tokenize(src)
        self.i = 0

    def peek(self):
        return self.t[self.i]

    def line(self):
        return self.t[self.i][2]

    def at(self, text):
        k, v, _ = self.t[self.i]
        return k in ("op", "id") and v == text

    def eat(self, text):
        if self.at(text):
            self.i += 1
            return True
        return False

    def need(self, text):
        if not self.eat(text):
            raise SyntaxError(f"line {self.line()}: expected {text!r}, found {self.peek()[1]!r}")

    def name(self):
        k, v, _ = self.t[self.i]
        if k != "id":
            raise SyntaxError(f"line {self.line()}: expected a name")
        self.i += 1
        return v

    def type(self):
        if self.eat("&"):
            mut = self.eat("mut")
            self.need("[")
            elem = self.type()
            self.need("]")
            return ("slice", elem, mut)
        if self.eat("["):
            elem = self.type()
            self.need(";")
            n = self.t[self.i][1]
            self.i += 1
            self.need("]")
            return ("array", elem, n)
        return self.name()

    def program(self):
        items = []
        while self.peek()[0] != "eof":
            line = self.line()
            if self.eat("const"):
                n = self.name(); self.need(":"); t = self.type(); self.need("=")
                e = self.expr(); self.need(";")
                items.append(("const", line, n, t, e))
            elif self.eat("var"):
                n = self.name(); self.need(":"); t = self.type()
                init = []
                if self.eat("="):
                    if self.eat("["):
                        while not self.at("]"):
                            init.append(self.expr())
                            if not self.eat(","):
                                break
                        self.need("]")
                    else:
                        init.append(self.expr())
                self.need(";")
                items.append(("global", line, n, t, init))
            elif self.eat("reg"):
                n = self.name(); self.need(":"); self.type(); self.need("@")
                e = self.expr(); self.need(";")
                items.append(("reg", line, n, e))
            else:
                self.need("fn")
                n = self.name(); self.need("(")
                params = []
                while not self.at(")"):
                    pn = self.name(); self.need(":")
                    params.append((pn, self.type()))
                    if not self.eat(","):
                        break
                self.need(")")
                ret = self.type() if self.eat("->") else None
                items.append(("fn", line, n, params, ret, self.block()))
        return items

    def block(self):
        self.need("{")
        out = []
        while not self.eat("}"):
            out.append(self.stmt())
        return out

    def stmt(self):
        line = self.line()
        if self.eat("var"):
            n = self.name(); self.need(":"); t = self.type()
            init = self.expr() if self.eat("=") else None
            self.need(";")
            return ("var", line, n, t, init)
        if self.eat("if"):
            return self.if_stmt(line)
        if self.eat("while"):
            c = self.expr()
            return ("while", line, c, self.block())
        if self.eat("return"):
            e = None if self.at(";") else self.expr()
            self.need(";")
            return ("return", line, e)
        if self.eat("break"):
            self.need(";")
            return ("break", line)
        if self.eat("continue"):
            self.need(";")
            return ("continue", line)
        e = self.expr()
        if self.eat("="):
            v = self.expr()
            self.need(";")
            return ("assign", line, e, v)
        self.need(";")
        return ("expr", line, e)

    def if_stmt(self, line):
        c = self.expr()
        then = self.block()
        els = []
        if self.eat("else"):
            if self.at("if"):
                l2 = self.line()
                self.i += 1
                els = [self.if_stmt(l2)]
            else:
                els = self.block()
        return ("if", line, c, then, els)

    def expr(self, level=0):
        if level == len(LEVELS):
            return self.cast()
        lhs = self.expr(level + 1)
        while True:
            k, v, line = self.peek()
            if k != "op" or v not in LEVELS[level]:
                return lhs
            self.i += 1
            lhs = ("bin", line, v, lhs, self.expr(level + 1))
            if level == 2:
                return lhs

    def cast(self):
        e = self.unary()
        while self.at("as"):
            line = self.line()
            self.i += 1
            e = ("cast", line, e, self.type())
        return e

    def unary(self):
        line = self.line()
        for op in ("-", "~", "!"):
            if self.eat(op):
                return ("un", line, op, self.unary())
        return self.postfix()

    def postfix(self):
        k, v, line = self.peek()
        if k == "num":
            self.i += 1
            e = ("int", line, v)
        elif self.eat("("):
            e = self.expr()
            self.need(")")
        elif v in ("true", "false"):
            self.i += 1
            e = ("bool", line, v == "true")
        else:
            n = self.name()
            if self.eat("("):
                args = []
                while not self.at(")"):
                    args.append(self.expr())
                    if not self.eat(","):
                        break
                self.need(")")
                e = ("call", line, n, args)
            else:
                e = ("name", line, n)
        while self.eat("["):
            i = self.expr()
            if self.eat(".."):
                hi = self.expr()
                self.need("]")
                e = ("range", line, e, i, hi)
            else:
                self.need("]")
                e = ("index", line, e, i)
        return e


# ---- evaluator ---------------------------------------------------------------

def wrap(v, ty):
    if ty == "u8":
        return v & 0xFF
    if ty == "bool":
        return 1 if v else 0
    return v & M32


def signed(v):
    return v - (1 << 32) if v & 0x80000000 else v


def is_lit(e):
    """An expression made only of integer literals and operators has no type of its own."""
    if e[0] == "int":
        return True
    if e[0] == "un" and e[2] in ("-", "~"):
        return is_lit(e[3])
    if e[0] == "bin" and e[2] in ("<<", ">>"):
        return is_lit(e[3])  # a shift has the type of its left operand
    if e[0] == "bin" and e[2] in ("+", "-", "*", "/", "%", "&", "|", "^"):
        return is_lit(e[3]) and is_lit(e[4])
    return False


class Array:
    """Storage of an array; a slice is a (array, start, length, mutable) view."""
    def __init__(self, elem, n):
        self.elem = elem
        self.data = [0] * n


class Interp:
    def __init__(self, src, max_steps=2_000_000):
        self.items = Parser(src).program()
        self.trace = []
        self.steps = 0
        self.max_steps = max_steps
        self.globals = {}
        self.funcs = {}
        for it in self.items:
            kind = it[0]
            if kind == "const":
                _, _, n, t, e = it
                self.globals[n] = ("const", t, self.const(e, t))
            elif kind == "reg":
                self.globals[it[2]] = ("reg",)
            elif kind == "global":
                _, _, n, t, init = it
                if isinstance(t, tuple):
                    a = Array(t[1], t[2])
                    for i, e in enumerate(init):
                        a.data[i] = self.const(e, t[1])
                    self.globals[n] = ("array", a)
                else:
                    self.globals[n] = ["var", t, self.const(init[0], t) if init else 0]
            else:
                self.funcs[it[2]] = it

    def const(self, e, ty):
        kind = e[0]
        if kind == "int":
            return wrap(e[2], ty)
        if kind == "bool":
            return int(e[2])
        if kind == "name":
            return self.globals[e[2]][2]
        if kind == "un":
            x = self.const(e[3], ty)
            return wrap({"-": -x, "~": ~x, "!": int(x == 0)}[e[2]], ty)
        if kind == "bin":
            a, b = self.const(e[3], ty), self.const(e[4], ty)
            op = e[2]
            r = {"+": a + b, "-": a - b, "*": a * b, "&": a & b, "|": a | b, "^": a ^ b,
                 "<<": a << (b & 31), ">>": (a & M32) >> (b & 31)}[op]
            return wrap(r, ty)
        raise ValueError("not a constant")

    def tick(self):
        self.steps += 1
        if self.steps > self.max_steps:
            raise Timeout()

    # -- names --

    def find(self, env, name):
        for scope in reversed(env):
            if name in scope:
                return scope[name]
        return self.globals[name]

    def view(self, env, e):
        """The (array, start, length, mutable) a name denotes."""
        ent = self.find(env, e[2])
        if ent[0] == "array":
            return ent[1], 0, len(ent[1].data), True
        return ent[1], ent[2], ent[3], ent[4]  # slice parameter

    # -- expressions: return (value, type) --

    def ev(self, env, e, want=None):
        kind, line = e[0], e[1]
        if kind == "int":
            ty = want if want in INT_TYPES else "u32"
            return e[2], ty
        if kind == "bool":
            return int(e[2]), "bool"
        if kind == "name":
            ent = self.find(env, e[2])
            if ent[0] == "reg":
                return 0, "u32"
            return ent[2], ent[1]
        if kind == "index":
            arr, start, n, _ = self.view(env, e[2])
            i, _ = self.ev(env, e[3], "u32")
            if i >= n:
                raise Halt(0x1000 | self.line)
            return arr.data[start + i], arr.elem
        if kind == "un":
            x, ty = self.ev(env, e[3], want)
            op = e[2]
            if op == "!":
                return int(x == 0), "bool"
            return wrap(-x if op == "-" else ~x, ty), ty
        if kind == "cast":
            to = e[3]
            x, _ = self.ev(env, e[2])
            return wrap(x, to), to
        if kind == "bin":
            return self.binary(env, e, want)
        if kind == "call":
            return self.call(env, e)
        raise ValueError(kind)

    def binary(self, env, e, want):
        _, line, op, l, r = e
        if op in ("&&", "||"):
            a, _ = self.ev(env, l)
            if (op == "&&" and not a) or (op == "||" and a):
                return a, "bool"
            b, _ = self.ev(env, r)
            return b, "bool"
        if op in ("<<", ">>"):
            a, ty = self.ev(env, l, want)
            b, _ = self.ev(env, r, "u32")
            sh = b & 31
            if op == "<<":
                return wrap(a << sh, ty), ty
            return wrap((signed(a) if ty == "i32" else a) >> sh, ty), ty
        compare = op in ("==", "!=", "<", "<=", ">", ">=")
        hint = None if compare else want
        # A constant expression takes its type from the other side; evaluation order is still left, right.
        if is_lit(l) and not is_lit(r):
            ty = self.type_of(env, r, hint)
            a, _ = self.ev(env, l, ty)
            b, _ = self.ev(env, r, hint)
        else:
            a, ty = self.ev(env, l, hint)
            b, _ = self.ev(env, r, ty)
        if compare:
            if ty == "i32":
                a, b = signed(a), signed(b)
            return int({"==": a == b, "!=": a != b, "<": a < b, "<=": a <= b, ">": a > b, ">=": a >= b}[op]), "bool"
        if op in ("/", "%"):
            if b == 0:
                raise Halt(0x2000 | self.line)
            if ty == "i32":
                x, y = signed(a), signed(b)
                q = abs(x) // abs(y)
                if (x < 0) != (y < 0):
                    q = -q
                return wrap(q if op == "/" else x - q * y, ty), ty
            return (a // b if op == "/" else a % b), ty
        r_ = {"+": a + b, "-": a - b, "*": a * b, "&": a & b, "|": a | b, "^": a ^ b}[op]
        return wrap(r_, ty), ty

    def type_of(self, env, e, want):
        """Static type of an expression, without evaluating it."""
        kind = e[0]
        if kind == "int":
            return want if want in INT_TYPES else "u32"
        if kind == "bool":
            return "bool"
        if kind == "name":
            ent = self.find(env, e[2])
            return "u32" if ent[0] == "reg" else ent[1]
        if kind == "index":
            return self.view(env, e[2])[0].elem
        if kind == "cast":
            return e[3]
        if kind == "un":
            return "bool" if e[2] == "!" else self.type_of(env, e[3], want)
        if kind == "call":
            if e[2] == "len":
                return "u32"
            return self.funcs[e[2]][4]
        op, l, r = e[2], e[3], e[4]
        if op in ("&&", "||", "==", "!=", "<", "<=", ">", ">="):
            return "bool"
        if op in ("<<", ">>"):
            return self.type_of(env, l, want)
        if is_lit(l) and not is_lit(r):
            return self.type_of(env, r, want)
        return self.type_of(env, l, want)

    def call(self, env, e):
        _, line, name, args = e
        if name == "trace":
            v, _ = self.ev(env, args[0], "u32")
            self.trace.append(v)
            return 0, None
        if name == "halt":
            v, _ = self.ev(env, args[0], "u32")
            raise Halt(v)
        if name == "len":
            return self.view(env, args[0])[2], "u32"
        _, _, _, params, ret, body = self.funcs[name]
        frame = {}
        for (pn, pt), a in zip(params, args):
            if isinstance(pt, tuple):
                if a[0] == "range":
                    arr, start, n, _ = self.view(env, a[2])
                    lo, _ = self.ev(env, a[3], "u32")
                    hi, _ = self.ev(env, a[4], "u32")
                    if hi > n or lo > hi:
                        raise Halt(0x1000 | self.line)
                    frame[pn] = ("slice", arr, start + lo, hi - lo, pt[2])
                else:
                    arr, start, n, _ = self.view(env, a)
                    frame[pn] = ("slice", arr, start, n, pt[2])
            else:
                v, _ = self.ev(env, a, pt)
                frame[pn] = ["var", pt, v]
        saved = self.line
        try:
            self.block([frame], body)
            result = 0
        except Return as r:
            result = r.value
        self.line = saved
        return result, ret

    # -- statements --

    def block(self, env, stmts):
        env = env + [{}]
        for s in stmts:
            self.stmt(env, s)

    def stmt(self, env, s):
        self.tick()
        kind, line = s[0], s[1]
        self.line = line
        if kind == "var":
            _, _, n, t, init = s
            if isinstance(t, tuple):
                env[-1][n] = ("array", Array(t[1], t[2]))
            else:
                v = self.ev(env, init, t)[0] if init is not None else 0
                env[-1][n] = ["var", t, v]
        elif kind == "assign":
            _, _, target, value = s
            if target[0] == "name":
                ent = self.find(env, target[2])
                if ent[0] == "reg":
                    self.ev(env, value, "u32")
                    return
                ent[2] = self.ev(env, value, ent[1])[0]
            else:
                arr, start, n, _ = self.view(env, target[2])
                v, _ = self.ev(env, value, arr.elem)
                i, _ = self.ev(env, target[3], "u32")
                if i >= n:
                    raise Halt(0x1000 | self.line)
                arr.data[start + i] = v
        elif kind == "if":
            c, _ = self.ev(env, s[2])
            self.block(env, s[3] if c else s[4])
        elif kind == "while":
            while True:
                self.tick()
                self.line = line
                c, _ = self.ev(env, s[2])
                if not c:
                    break
                try:
                    self.block(env, s[3])
                except Break:
                    break
                except Continue:
                    pass
        elif kind == "return":
            raise Return(self.ev(env, s[2], self.ret_type)[0] if s[2] is not None else 0)
        elif kind == "break":
            raise Break()
        elif kind == "continue":
            raise Continue()
        else:
            self.ev(env, s[2])

    def run(self):
        """Returns (trace, halt code)."""
        self.line = 0
        try:
            code, _ = self.call([], ("call", 0, "main", []))
            return self.trace, code & 0xFFFF
        except Halt as h:
            return self.trace, h.code

    # The return type of the function being executed, for literal typing.
    @property
    def ret_type(self):
        return self._ret[-1] if self._ret else None

    _ret = []


# `return 5` in a function returning u8 types the literal as u8; wrap call() to track it.
_call = Interp.call


def _tracked_call(self, env, e):
    name = e[2]
    if name in self.funcs:
        self._ret = self._ret + [self.funcs[name][4]]
        try:
            return _call(self, env, e)
        finally:
            self._ret = self._ret[:-1]
    return _call(self, env, e)


Interp.call = _tracked_call


# ---- random programs ---------------------------------------------------------

class Gen:
    """Type-directed generator of well-typed, terminating Basalt programs."""

    def __init__(self, seed):
        self.r = random.Random(seed)
        self.out = []
        self.n = 0
        self.funcs = []      # (name, [param types], return type)
        self.scal = []       # visible scalars: (name, type, writable)
        self.arrs = []       # visible arrays: (name, elem type, length or None, writable)

    def fresh(self, prefix):
        self.n += 1
        return f"{prefix}{self.n}"

    def lit(self, ty):
        r = self.r
        if ty == "bool":
            return r.choice(["true", "false"])
        if ty == "u8":
            return str(r.choice([0, 1, 2, 7, 127, 128, 200, 255, r.randrange(256)]))
        v = r.choice([0, 1, 2, 3, 5, 31, 32, 255, 256, 0x7FFFFFFF, 0x80000000, 0xFFFFFFFF, r.randrange(1 << 32), r.randrange(100)])
        if ty == "i32":
            # Written as a cast so that large patterns are legal i32 values.
            return f"({v} as i32)" if v > 0x7FFFFFFF else str(v)
        return str(v)

    def index(self, n, depth):
        """An index expression: mostly in range, sometimes not."""
        r = self.r
        e = self.expr("u32", depth)
        if n is None:
            return e if r.random() < 0.3 else f"({e} % 4)"
        if r.random() < 0.04:
            return e
        return f"({e} % {n})"

    def expr(self, ty, depth):
        r = self.r
        if depth <= 0 or r.random() < 0.25:
            cands = [n for (n, t, _) in self.scal if t == ty]
            if cands and r.random() < 0.7:
                return r.choice(cands)
            return self.lit(ty)
        d = depth - 1
        roll = r.random()
        if ty == "bool":
            if roll < 0.45:
                t = r.choice(INT_TYPES)
                op = r.choice(["==", "!=", "<", "<=", ">", ">="])
                return f"({self.expr(t, d)} {op} {self.expr(t, d)})"
            if roll < 0.7:
                return f"({self.expr('bool', d)} {r.choice(['&&', '||'])} {self.expr('bool', d)})"
            if roll < 0.8:
                return f"(!{self.expr('bool', d)})"
            if roll < 0.9:
                return f"({self.expr('bool', d)} {r.choice(['==', '!='])} {self.expr('bool', d)})"
            return self.lit("bool")
        if roll < 0.45:
            op = r.choice(["+", "-", "*", "&", "|", "^", "+", "-"])
            return f"({self.expr(ty, d)} {op} {self.expr(ty, d)})"
        if roll < 0.55:
            op = r.choice(["/", "%"])
            rhs = self.expr(ty, d)
            if r.random() < 0.93:
                rhs = f"({rhs} | 1)"
            return f"({self.expr(ty, d)} {op} {rhs})"
        if roll < 0.65:
            amt = self.expr("u32", d) if r.random() < 0.5 else str(r.randrange(40))
            return f"({self.expr(ty, d)} {r.choice(['<<', '>>'])} {amt})"
        if roll < 0.72:
            return f"({r.choice(['-', '~'])}{self.expr(ty, d)})"
        if roll < 0.82:
            src = r.choice(SCALARS)
            return f"({self.expr(src, d)} as {ty})"
        if roll < 0.92:
            cands = [(n, ln) for (n, t, ln, _) in self.arrs if t == ty]
            if cands:
                n, ln = r.choice(cands)
                return f"{n}[{self.index(ln, d)}]"
        if roll < 0.97:
            cands = [f for f in self.funcs if f[2] == ty]
            if cands:
                c = self.call(r.choice(cands), d)
                if c:
                    return c
        if r.random() < 0.3:
            cands = [n for (n, _, _, _) in self.arrs]
            if cands and ty == "u32":
                return f"len({r.choice(cands)})"
        return self.lit(ty)

    def call(self, f, depth):
        name, params, _ = f
        args = []
        for p in params:
            if isinstance(p, tuple):
                _, elem, mut = p
                cands = [(n, ln) for (n, t, ln, w) in self.arrs if t == elem and (w or not mut)]
                if not cands:
                    return None
                n, ln = self.r.choice(cands)
                if ln is not None and self.r.random() < 0.4:
                    lo = self.r.randrange(ln + 1)
                    hi = self.r.randrange(lo, ln + 1)
                    if self.r.random() < 0.05:
                        hi = ln + 1
                    args.append(f"{n}[{lo}..{hi}]")
                else:
                    args.append(n)
            else:
                args.append(self.expr(p, depth))
        return f"{name}({', '.join(args)})"

    def stmts(self, count, depth, in_loop, ret):
        r = self.r
        out = []
        scal_mark, arr_mark = len(self.scal), len(self.arrs)
        for _ in range(count):
            roll = r.random()
            ind = "    " * depth
            if roll < 0.18:
                ty = r.choice(SCALARS)
                n = self.fresh("v")
                init = f" = {self.expr(ty, 3)}" if r.random() < 0.8 else ""
                out.append(f"{ind}var {n}: {ty}{init};")
                self.scal.append((n, ty, True))
            elif roll < 0.22:
                elem = r.choice(["u32", "u8", "u32"])
                ln = r.choice([2, 3, 4, 8])
                n = self.fresh("a")
                out.append(f"{ind}var {n}: [{elem}; {ln}];")
                self.arrs.append((n, elem, ln, True))
            elif roll < 0.45:
                cands = [(n, t) for (n, t, w) in self.scal if w]
                if cands:
                    n, t = r.choice(cands)
                    out.append(f"{ind}{n} = {self.expr(t, 3)};")
            elif roll < 0.58:
                cands = [(n, t, ln) for (n, t, ln, w) in self.arrs if w]
                if cands:
                    n, t, ln = r.choice(cands)
                    out.append(f"{ind}{n}[{self.index(ln, 2)}] = {self.expr(t, 3)};")
            elif roll < 0.72:
                ty = r.choice(SCALARS)
                e = self.expr(ty, 3)
                out.append(f"{ind}trace({e} as u32);" if ty != "u32" else f"{ind}trace({e});")
            elif roll < 0.84 and depth < 4:
                out.append(f"{ind}if {self.expr('bool', 2)} {{")
                out += self.stmts(r.randrange(1, 4), depth + 1, in_loop, ret)
                if r.random() < 0.5:
                    out.append(f"{ind}}} else {{")
                    out += self.stmts(r.randrange(1, 3), depth + 1, in_loop, ret)
                out.append(f"{ind}}}")
            elif roll < 0.92 and depth < 3:
                # A counted loop. The counter moves first, so `continue` cannot hang it.
                i = self.fresh("n")  # never "i": i32 is a keyword
                k = r.randrange(1, 6)
                out.append(f"{ind}var {i}: u32 = 0;")
                out.append(f"{ind}while {i} < {k} {{")
                out.append(f"{ind}    {i} = {i} + 1;")
                self.scal.append((i, "u32", False))
                out += self.stmts(r.randrange(1, 4), depth + 1, True, ret)
                out.append(f"{ind}}}")
            elif roll < 0.95 and in_loop:
                out.append(f"{ind}if {self.expr('bool', 1)} {{ {r.choice(['break', 'continue'])}; }}")
            elif roll < 0.98:
                cands = [f for f in self.funcs if f[2] is None]
                if cands:
                    c = self.call(r.choice(cands), 2)
                    if c:
                        out.append(f"{ind}{c};")
            elif depth > 1:
                out.append(f"{ind}return{'' if ret is None else ' ' + self.expr(ret, 2)};")
        del self.scal[scal_mark:]
        del self.arrs[arr_mark:]
        return out

    def program(self):
        r = self.r
        lines = []
        for _ in range(r.randrange(1, 4)):
            ty = r.choice(INT_TYPES)
            n = self.fresh("K")
            lines.append(f"const {n}: {ty} = {r.randrange(256 if ty == 'u8' else 1000)};")
            self.scal.append((n, ty, False))
        for _ in range(r.randrange(1, 5)):
            ty = r.choice(SCALARS)
            n = self.fresh("g")
            init = ""
            if r.random() < 0.6:
                init = " = " + (r.choice(["true", "false"]) if ty == "bool" else str(r.randrange(256 if ty == "u8" else 1 << 31)))
            lines.append(f"var {n}: {ty}{init};")
            self.scal.append((n, ty, True))
        for _ in range(r.randrange(1, 4)):
            elem = r.choice(["u32", "u8", "u8", "bool"])
            ln = r.choice([2, 4, 5, 8, 16])
            n = self.fresh("ga")
            init = ""
            if elem != "bool" and r.random() < 0.6:
                vals = [str(r.randrange(256 if elem == "u8" else 1 << 32)) for _ in range(r.randrange(1, ln + 1))]
                init = f" = [{', '.join(vals)}]"
            lines.append(f"var {n}: [{elem}; {ln}]{init};")
            self.arrs.append((n, elem, ln, True))
        # Helper functions; each may call only the ones before it, so there is no recursion.
        for _ in range(r.randrange(1, 5)):
            name = self.fresh("f")
            params, decl = [], []
            g_scal, g_arr = len(self.scal), len(self.arrs)
            for _ in range(r.randrange(0, 4)):
                pn = self.fresh("p")
                if r.random() < 0.3:
                    elem, mut = r.choice(["u32", "u8"]), r.random() < 0.5
                    params.append(("slice", elem, mut))
                    decl.append(f"{pn}: &{'mut ' if mut else ''}[{elem}]")
                    self.arrs.append((pn, elem, None, mut))
                else:
                    ty = r.choice(SCALARS)
                    params.append(ty)
                    decl.append(f"{pn}: {ty}")
                    self.scal.append((pn, ty, True))
            ret = r.choice(list(SCALARS) + [None])
            head = f"fn {name}({', '.join(decl)})" + (f" -> {ret}" if ret else "") + " {"
            body = self.stmts(r.randrange(2, 6), 1, False, ret)
            if ret:
                body.append(f"    return {self.expr(ret, 3)};")
            lines += [head] + body + ["}"]
            del self.scal[g_scal:]
            del self.arrs[g_arr:]
            self.funcs.append((name, params, ret))
        lines.append("fn main() -> u32 {")
        lines += self.stmts(r.randrange(6, 16), 1, False, "u32")
        for (n, t, w) in self.scal:
            if w:
                lines.append(f"    trace({n} as u32);" if t != "u32" else f"    trace({n});")
        lines.append(f"    return {self.expr('u32', 2)};")
        lines.append("}")
        return "\n".join(lines) + "\n"


def main(argv):
    if len(argv) == 3 and argv[1] == "run":
        trace, code = Interp(open(argv[2], encoding="utf-8").read()).run()
        print(json.dumps({"trace": trace, "halt": code}))
        return 0
    if len(argv) == 5 and argv[1] == "gen":
        seed, count = int(argv[2]), int(argv[3])
        with open(argv[4], "w", encoding="utf-8", newline="\n") as f:
            made = skipped = 0
            s = seed
            while made < count:
                src = Gen(s).program()
                s += 1
                try:
                    trace, code = Interp(src, max_steps=200_000).run()
                except (Timeout, RecursionError):
                    skipped += 1
                    continue
                f.write(json.dumps({"seed": s - 1, "src": src, "trace": trace, "halt": code}) + "\n")
                made += 1
        print(f"{made} programs written, {skipped} skipped (step limit)")
        return 0
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.setrecursionlimit(10000)
    sys.exit(main(sys.argv))
