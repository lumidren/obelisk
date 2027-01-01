# -*- coding: utf-8 -*-
"""Physical model of a board: solids for the renders, packages with numbered pads,
and placement.

Every part comes from design.py. Its footprint picks a package model in
packages.py: a 3D body made of convex solids, and copper pads numbered the way
the datasheet numbers them, so each pad carries the net of the schematic pin
with the same number. The router in pcb_route.py works from those pads.

The solids, the generic packages, the placement search and the optional
isolation domains started life in earlier board projects of mine. The
OBELISK-1 is four layers. Ground and 3.3 V fill the inner layers under the
LOGIC circuit only; the two isolated circuits have no copper inside the board.
"""
import math


NC = 'NC'

# --------------------------------------------------------------------------
# Colours
# --------------------------------------------------------------------------
EPOXY = '#202226'
EPOXY_MARK = '#a7b0bb'
METAL = '#c9ced6'
STEEL = '#b4bac3'
TIN = '#cfd4da'
GOLD = '#d6ae45'
IVORY = '#efe6cf'
NYLON = '#25262b'
FERRITE = '#34373d'
CERAMIC = '#b78a58'


def rgb(color):
    color = color.lstrip('#')
    return tuple(int(color[i:i + 2], 16) for i in (0, 2, 4))


def hexc(values):
    return '#%02x%02x%02x' % tuple(max(0, min(255, int(round(v)))) for v in values)


def shade(color, k):
    return hexc([c * k for c in rgb(color)])


def mix(a, b, t):
    ra, rb = rgb(a), rgb(b)
    return hexc([ra[i] + (rb[i] - ra[i]) * t for i in range(3)])


# --------------------------------------------------------------------------
# Solids
# --------------------------------------------------------------------------
class Obj(object):
    """One convex solid, plus what is painted on it: decals, lines, text, glows."""

    def __init__(self):
        self.faces, self.decals, self.texts, self.lines, self.glows = [], [], [], [], []
        self.lo = self.hi = None

    def face(self, points, color, mat='plastic', edge=True):
        self.faces.append((points, color, mat, edge))
        for p in points:
            self.lo = p if self.lo is None else tuple(min(self.lo[i], p[i]) for i in range(3))
            self.hi = p if self.hi is None else tuple(max(self.hi[i], p[i]) for i in range(3))
        return self

    def transform(self, f, rot):
        out = Obj()
        for points, color, mat, edge in self.faces:
            out.face([f(p) for p in points], color, mat, edge)
        out.decals = [([f(p) for p in pts], color, op) for pts, color, op in self.decals]
        out.texts = [dict(t, pos=f(t['pos']), rot=t.get('rot', 0) + rot) for t in self.texts]
        out.lines = [([f(p) for p in pts], color, width, op) for pts, color, width, op in self.lines]
        out.glows = [(f(p), color, radius) for p, color, radius in self.glows]
        return out


def prism(poly, z0, z1, color, mat='plastic', top=None, edge=True, side=None):
    """A convex polygon (counter-clockwise) extruded from z0 to z1."""
    o = Obj()
    o.face([(x, y, z1) for x, y in poly], top or color, mat, edge)
    for i, p in enumerate(poly):
        q = poly[(i + 1) % len(poly)]
        o.face([(p[0], p[1], z0), (q[0], q[1], z0), (q[0], q[1], z1), (p[0], p[1], z1)], side or color, mat, edge)
    return o


def box(x0, y0, z0, x1, y1, z1, color, mat='plastic', top=None, edge=True):
    return prism([(x0, y0), (x1, y0), (x1, y1), (x0, y1)], z0, z1, color, mat, top, edge)


def cbox(cx, cy, w, l, z0, z1, color, **kw):
    return box(cx - w / 2.0, cy - l / 2.0, z0, cx + w / 2.0, cy + l / 2.0, z1, color, **kw)


def bevel(cx, cy, w, l, z0, z1, b, color, mat='plastic', top=None, edge=True):
    """A box whose top edges are chamfered by b: moulded packages, shields, ferrites."""
    x0, x1, y0, y1 = cx - w / 2.0, cx + w / 2.0, cy - l / 2.0, cy + l / 2.0
    zb = z1 - b
    o = Obj()
    o.face([(x0 + b, y0 + b, z1), (x1 - b, y0 + b, z1), (x1 - b, y1 - b, z1), (x0 + b, y1 - b, z1)], top or color, mat, edge)
    lower = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
    upper = [(x0 + b, y0 + b), (x1 - b, y0 + b), (x1 - b, y1 - b), (x0 + b, y1 - b)]
    for i in range(4):
        p, q = lower[i], lower[(i + 1) % 4]
        u, v = upper[i], upper[(i + 1) % 4]
        o.face([(p[0], p[1], z0), (q[0], q[1], z0), (q[0], q[1], zb), (p[0], p[1], zb)], color, mat, edge)
        o.face([(p[0], p[1], zb), (q[0], q[1], zb), (v[0], v[1], z1), (u[0], u[1], z1)], shade(color, 1.04), mat, edge)
    return o


def cylinder(cx, cy, r, z0, z1, color, top=None, mat='plastic', n=36, stripe=None):
    o = Obj()
    for i in range(n):
        a0, a1 = 2 * math.pi * i / n, 2 * math.pi * (i + 1) / n
        p0 = (cx + r * math.cos(a0), cy + r * math.sin(a0))
        p1 = (cx + r * math.cos(a1), cy + r * math.sin(a1))
        mid = math.degrees((a0 + a1) / 2.0) % 360
        color_i = stripe[2] if stripe and stripe[0] <= mid <= stripe[1] else color
        o.face([(p0[0], p0[1], z0), (p1[0], p1[1], z0), (p1[0], p1[1], z1), (p0[0], p0[1], z1)], color_i, mat, False)
    o.face(ring(cx, cy, r, z1, n), top or color, mat, True)
    return o


def cone(cx, cy, r0, r1, z0, z1, color, top=None, mat='plastic', n=36):
    """A frustum: radius r0 at z0, r1 at z1. Used for rims and solder fillets."""
    o = Obj()
    for i in range(n):
        a0, a1 = 2 * math.pi * i / n, 2 * math.pi * (i + 1) / n
        o.face([(cx + r0 * math.cos(a0), cy + r0 * math.sin(a0), z0), (cx + r0 * math.cos(a1), cy + r0 * math.sin(a1), z0),
                (cx + r1 * math.cos(a1), cy + r1 * math.sin(a1), z1), (cx + r1 * math.cos(a0), cy + r1 * math.sin(a0), z1)], color, mat, False)
    o.face(ring(cx, cy, r1, z1, n), top or color, mat, True)
    return o


def ring(cx, cy, r, z, n=28):
    return [(cx + r * math.cos(2 * math.pi * i / n), cy + r * math.sin(2 * math.pi * i / n), z) for i in range(n)]


def ring2d(cx, cy, r, n=20):
    return [(cx + r * math.cos(2 * math.pi * i / n), cy + r * math.sin(2 * math.pi * i / n)) for i in range(n)]


def stadium(cx, cy, w, l, n=10):
    """A rounded slot, long along x, as a convex polygon."""
    r = l / 2.0
    pts = []
    for i in range(n + 1):
        a = -math.pi / 2 + math.pi * i / n
        pts.append((cx + w / 2.0 - r + r * math.cos(a), cy + r * math.sin(a)))
    for i in range(n + 1):
        a = math.pi / 2 + math.pi * i / n
        pts.append((cx - w / 2.0 + r + r * math.cos(a), cy + r * math.sin(a)))
    return pts


def rrect(cx, cy, w, l, r, n=4):
    pts = []
    for qx, qy, a0 in ((1, -1, -90), (1, 1, 0), (-1, 1, 90), (-1, -1, 180)):
        ox, oy = cx + qx * (w / 2.0 - r), cy + qy * (l / 2.0 - r)
        for i in range(n + 1):
            a = math.radians(a0 + 90.0 * i / n)
            pts.append((ox + r * math.cos(a), oy + r * math.sin(a)))
    return pts


def text(o, x, y, z, value, size, color=EPOXY_MARK, rot=0, weight=600, family='mono', anchor='middle', spacing=0.0, opacity=1.0):
    o.texts.append(dict(pos=(x, y, z), value=value, size=size, color=color, rot=rot, weight=weight,
                        family=family, anchor=anchor, spacing=spacing, opacity=opacity))
    return o


def flat(o, poly, z, color, opacity=1.0):
    o.decals.append(([(x, y, z + 0.002) for x, y in poly], color, opacity))
    return o


def matrix_code(o, cx, cy, z, size, seed, cells=10, color='#1b2027'):
    """A data-matrix style label: deterministic, decorative, clearly a code block."""
    step = size / cells
    state = seed * 2654435761 % 4294967296
    for j in range(cells):
        for i in range(cells):
            state = (state * 1103515245 + 12345) % 2147483648
            edge = i == 0 or j == 0 or (j == cells - 1 and i % 2 == 0) or (i == cells - 1 and j % 2 == 1)
            if edge or (state >> 16) % 3 == 0:
                x0, y0 = cx - size / 2 + i * step, cy - size / 2 + j * step
                flat(o, [(x0, y0), (x0 + step, y0), (x0 + step, y0 + step), (x0, y0 + step)], z, color)
    return o


# --------------------------------------------------------------------------
# Pads and packages
# --------------------------------------------------------------------------
class Pad(object):
    def __init__(self, pin, poly, th=False, drill=0.0):
        self.pin, self.poly, self.th, self.drill = str(pin), poly, th, drill
        xs, ys = [p[0] for p in poly], [p[1] for p in poly]
        self.center = ((min(xs) + max(xs)) / 2.0, (min(ys) + max(ys)) / 2.0)
        self.net = None
        self.ref = None
        self.slot = False               # a slot instead of a round hole, 0.2 mm inside the pad all round

    def hole(self):
        """Width and height of the hole."""
        if not self.slot:
            return (self.drill or 0.8,) * 2
        xs, ys = [p[0] for p in self.poly], [p[1] for p in self.poly]
        return max(xs) - min(xs) - 0.4, max(ys) - min(ys) - 0.4

    def hole_svg(self, x, y):
        w, h = self.hole()
        return '<rect x="%.3f" y="%.3f" width="%.3f" height="%.3f" rx="%.3f"/>' % (x - w / 2.0, y - h / 2.0, w, h, min(w, h) / 2.0)


class Package(object):
    def __init__(self, objs, pads, height=None, outline=None, pin1=None):
        self.objs, self.pads = list(objs), list(pads)
        self.outline = outline      # silkscreen courtyard in local coordinates (x0, y0, x1, y1)
        self.pin1 = pin1            # local position of the pin-1 mark


def rpad(pin, cx, cy, w, l):
    return Pad(pin, [(cx - w / 2, cy - l / 2), (cx + w / 2, cy - l / 2), (cx + w / 2, cy + l / 2), (cx - w / 2, cy + l / 2)])


def tpad(pin, cx, cy, d, drill, square=False):
    poly = ring2d(cx, cy, d / 2.0, 20) if not square else [(cx - d / 2, cy - d / 2), (cx + d / 2, cy - d / 2), (cx + d / 2, cy + d / 2), (cx - d / 2, cy + d / 2)]
    return Pad(pin, poly, th=True, drill=drill)


EIA = {'0R': '000', '22R': '220', '100R': '101', '120R': '121', '390R': '391', '470R': '471', '1k': '102', '1.5k': '152',
       '1.78k': '1781', '2.2k': '222', '4.7k': '472', '5.1k': '512', '10k': '103', '30k': '303', '33k': '333', '47k': '473',
       '49.9k': '4992', '68k': '683', '100k': '104', '180k': '184', '220k': '224', '453k': '4533', '499k': '4993',
       '1M': '105', '1.2M': '125'}


def passive(length, width, height, body, ends=TIN, top=None, mark=None):
    e = min(0.3 * length, 0.55)
    left = box(-length / 2, -width / 2, 0, -length / 2 + e, width / 2, height, ends, 'metal')
    mid = box(-length / 2 + e, -width / 2, 0.02, length / 2 - e, width / 2, height, body, top=top)
    right = box(length / 2 - e, -width / 2, 0, length / 2, width / 2, height, ends, 'metal')
    if mark:
        text(mid, 0, 0, height, mark, min(0.55, width * 0.62), color='#e9edf2', weight=700, spacing=0.02)
    pad_w = e + 0.5
    pads = [rpad(1, -length / 2 + e / 2 - 0.12, 0, pad_w, width + 0.3), rpad(2, length / 2 - e / 2 + 0.12, 0, pad_w, width + 0.3)]
    fillets = []
    for s in (-1, 1):
        f = Obj()
        xa, xb, hz, wy = s * length / 2, s * (length / 2 + 0.3), height * 0.7, width / 2
        f.face([(xa, -wy, hz), (xa, wy, hz), (xb, wy + 0.08, 0.0), (xb, -wy - 0.08, 0.0)], '#bfc5cc', 'metal', False)
        f.face([(xa, -wy, hz), (xb, -wy - 0.08, 0.0), (xa, -wy, 0.0)], '#bfc5cc', 'metal', False)
        f.face([(xa, wy, hz), (xb, wy + 0.08, 0.0), (xa, wy, 0.0)], '#bfc5cc', 'metal', False)
        fillets.append(f)
    return Package([left, mid, right] + fillets, pads, outline=(-length / 2 - 0.3, -width / 2 - 0.25, length / 2 + 0.3, width / 2 + 0.25))


def resistor(length, width, height, value):
    return passive(length, width, height, '#17181b', mark=EIA.get(value.split('/')[0]))


def led(color):
    pkg = passive(1.6, 0.8, 0.6, '#f2f4f6', TIN, top=mix('#ffffff', color, 0.6))
    lens = cbox(0, 0, 0.9, 0.7, 0.6, 0.66, color, mat='emit')
    lens.glows.append(((0, 0, 0.9), color, 3.0))
    pkg.objs.append(lens)

    return pkg


def gull(cx, cy, w, l, side, h=0.55):
    """A gull-wing lead: a shoulder leaving the body, then a foot on the pad.
    side is the outward direction: 'x+', 'x-', 'y+', 'y-'."""
    objs = []
    if side in ('x+', 'x-'):
        s = 1 if side == 'x+' else -1
        x_in, x_out = cx - s * w / 2, cx + s * w / 2
        shoulder = box(min(x_in, x_in + s * w * 0.45), cy - l / 2, h * 0.55, max(x_in, x_in + s * w * 0.45), cy + l / 2, h, TIN, 'metal')
        foot = box(min(x_out, x_out - s * w * 0.55), cy - l / 2, 0, max(x_out, x_out - s * w * 0.55), cy + l / 2, 0.16, TIN, 'metal')
        objs = [shoulder, foot]
    else:
        s = 1 if side == 'y+' else -1
        y_in, y_out = cy - s * l / 2, cy + s * l / 2
        shoulder = box(cx - w / 2, min(y_in, y_in + s * l * 0.45), h * 0.55, cx + w / 2, max(y_in, y_in + s * l * 0.45), h, TIN, 'metal')
        foot = box(cx - w / 2, min(y_out, y_out - s * l * 0.55), 0, cx + w / 2, max(y_out, y_out - s * l * 0.55), 0.16, TIN, 'metal')
        objs = [shoulder, foot]
    return objs


def sot(pins, mark=None):
    w, l, h = 2.9, 1.3, 1.05
    south = {3: [-0.95, 0.95], 5: [-0.95, 0, 0.95], 6: [-0.95, 0, 0.95]}[pins]
    north = {3: [0], 5: [0.95, -0.95], 6: [0.95, 0, -0.95]}[pins]
    body = bevel(0, 0, w, l, 0.12, h, 0.12, EPOXY)
    flat(body, ring2d(-1.05, -0.3, 0.12, 10), h, '#3d424a')
    if mark:
        text(body, 0.1, 0.02, h, mark, 0.4, weight=700)
    objs, pads, n = [body], [], 1
    for x in south:
        objs += gull(x, -1.0, 0.42, 0.75, 'y-')
        pads.append(rpad(n, x, -1.15, 0.6, 1.0))
        n += 1
    for x in north:
        objs += gull(x, 1.0, 0.42, 0.75, 'y+')
        pads.append(rpad(n, x, 1.15, 0.6, 1.0))
        n += 1
    return Package(objs, pads, outline=(-1.7, -1.8, 1.7, 1.8), pin1=(-1.6, -1.9))


def dual_row(body_w, body_l, per_side, pitch, h, lead_len, lead_w, mark=None, mark2=None, size=0.6):
    """SOIC and TSSOP: pin 1 at the top of the left row, counter-clockwise."""
    body = bevel(0, 0, body_w, body_l, 0.15, h, 0.16, EPOXY)
    flat(body, ring2d(-body_w / 2 + 0.6, body_l / 2 - 0.6, 0.25, 14), h, '#3b4049')
    if mark:
        text(body, 0.2, 0.0, h, mark, size, rot=90, weight=700)
    if mark2:
        text(body, 0.2 + size * 1.3, 0.0, h, mark2, size * 0.75, rot=90, opacity=0.85)
    objs, pads = [body], []
    ys = [((per_side - 1) / 2.0 - i) * pitch for i in range(per_side)]
    for i, y in enumerate(ys):
        objs += gull(-(body_w / 2 + lead_len / 2), y, lead_len, lead_w, 'x-')
        pads.append(rpad(i + 1, -(body_w / 2 + lead_len / 2) - 0.12, y, lead_len + 0.45, lead_w + 0.18))
    for i, y in enumerate(reversed(ys)):
        objs += gull(body_w / 2 + lead_len / 2, y, lead_len, lead_w, 'x+')
        pads.append(rpad(per_side + i + 1, body_w / 2 + lead_len / 2 + 0.12, y, lead_len + 0.45, lead_w + 0.18))
    half_w, half_l = body_w / 2 + lead_len + 0.3, body_l / 2 + 0.3
    return Package(objs, pads, outline=(-half_w, -half_l, half_w, half_l), pin1=(-half_w - 0.35, ys[0]))


def quad(body, per_side, pitch, h, lead_len, lead_w, mark=None, mark2=None):
    """TQFP: pin 1 at the top of the left side, counter-clockwise."""
    b = bevel(0, 0, body, body, 0.15, h, 0.18, EPOXY)
    flat(b, ring2d(-body / 2 + 0.9, body / 2 - 0.9, 0.35, 16), h, '#3b4049')
    if mark:
        text(b, 0, 0.35, h, mark, 0.82, weight=700)
    if mark2:
        text(b, 0, -0.75, h, mark2, 0.6, opacity=0.85)
    text(b, 0, -1.9, h, '2648', 0.5, opacity=0.6)
    objs, pads, n = [b], [], 1
    t = [((per_side - 1) / 2.0 - i) * pitch for i in range(per_side)]
    d = body / 2 + lead_len / 2
    for y in t:                                     # left, top to bottom
        objs += gull(-d, y, lead_len, lead_w, 'x-')
        pads.append(rpad(n, -d - 0.12, y, lead_len + 0.45, lead_w + 0.18)); n += 1
    for x in reversed(t):                           # bottom, left to right
        objs += gull(x, -d, lead_w, lead_len, 'y-')
        pads.append(rpad(n, x, -d - 0.12, lead_w + 0.18, lead_len + 0.45)); n += 1
    for y in reversed(t):                           # right, bottom to top
        objs += gull(d, y, lead_len, lead_w, 'x+')
        pads.append(rpad(n, d + 0.12, y, lead_len + 0.45, lead_w + 0.18)); n += 1
    for x in t:                                     # top, right to left
        objs += gull(x, d, lead_w, lead_len, 'y+')
        pads.append(rpad(n, x, d + 0.12, lead_w + 0.18, lead_len + 0.45)); n += 1
    e = body / 2 + lead_len + 0.3
    return Package(objs, pads, outline=(-e, -e, e, e), pin1=(-e - 0.3, t[0] + 0.6))


def nolead(w, l, h, side_x, side_y, pitch, ep=None, mark=None, size=0.45, color=EPOXY, pad_len=0.7):
    """QFN, DFN and LGA. Pins counter-clockwise from the top of the left side,
    then the exposed pad. The flanks show the ends of the pads."""
    body = bevel(0, 0, w, l, 0.03, h, 0.06, color)
    flat(body, ring2d(-w / 2 + 0.42, l / 2 - 0.42, 0.13, 10), h, '#4a4f58')
    if mark:
        text(body, 0, 0, h, mark, size, weight=700)
    objs, pads, n = [body], [], 1
    ty = [((side_y - 1) / 2.0 - i) * pitch for i in range(side_y)]
    tx = [((side_x - 1) / 2.0 - i) * pitch for i in range(side_x)]
    pw = min(pitch * 0.55, 0.3)

    def flank(cx, cy, fw, fl):
        objs.append(box(cx - fw / 2, cy - fl / 2, 0, cx + fw / 2, cy + fl / 2, 0.2, TIN, 'metal'))
    for y in ty:
        pads.append(rpad(n, -w / 2 + pad_len / 2 - 0.25, y, pad_len, pw)); flank(-w / 2 - 0.02, y, 0.06, pw * 0.8); n += 1
    for x in reversed(tx):
        pads.append(rpad(n, x, -l / 2 + pad_len / 2 - 0.25, pw, pad_len)); flank(x, -l / 2 - 0.02, pw * 0.8, 0.06); n += 1
    for y in reversed(ty):
        pads.append(rpad(n, w / 2 - pad_len / 2 + 0.25, y, pad_len, pw)); flank(w / 2 + 0.02, y, 0.06, pw * 0.8); n += 1
    for x in tx:
        pads.append(rpad(n, x, l / 2 - pad_len / 2 + 0.25, pw, pad_len)); flank(x, l / 2 + 0.02, pw * 0.8, 0.06); n += 1
    if ep:
        pads.append(rpad(n, 0, 0, ep[0], ep[1]))
    return Package(objs, pads, outline=(-w / 2 - 0.35, -l / 2 - 0.35, w / 2 + 0.35, l / 2 + 0.35), pin1=(-w / 2 - 0.5, l / 2 + 0.3))


def diode(w, l, h, band=True, mark=None):
    tab = 1.0
    bw = w - 2 * tab * 0.65
    body = bevel(0, 0, bw, l, 0.12, h, 0.2, '#2a2c31')
    if band:
        x0 = -bw / 2 + 0.3
        flat(body, [(x0, -l / 2 + 0.2), (x0 + 0.5, -l / 2 + 0.2), (x0 + 0.5, l / 2 - 0.2), (x0, l / 2 - 0.2)], h, '#c9ced6', 0.95)
    if mark:
        text(body, 0.45, 0, h, mark, min(0.75, l * 0.24), weight=700)
    objs = [body, box(-w / 2, -l * 0.3, 0, -w / 2 + tab, l * 0.3, 0.3, TIN, 'metal'),
            box(w / 2 - tab, -l * 0.3, 0, w / 2, l * 0.3, 0.3, TIN, 'metal')]
    pads = [rpad(1, -w / 2 + tab / 2 - 0.1, 0, tab + 0.8, l * 0.72), rpad(2, w / 2 - tab / 2 + 0.1, 0, tab + 0.8, l * 0.72)]
    return Package(objs, pads, outline=(-w / 2 - 0.5, -l / 2 - 0.3, w / 2 + 0.5, l / 2 + 0.3), pin1=(-w / 2 - 0.8, 0))


def inductor(w, l, h, mark=None, color=FERRITE, wound=False):
    b = bevel(0, 0, w, l, 0.05, h, min(w, l) * 0.08, color, top=shade(color, 1.1))
    if mark:
        text(b, 0, 0, h, mark, min(w, l) * 0.2, color='#c3c8cf', weight=700)
    objs = [b]
    if wound:
        flat(b, ring2d(0, 0, min(w, l) * 0.33, 28), h, '#2b2d32', 1.0)
        text(b, 0, 0, h, mark or '', min(w, l) * 0.2, color='#c3c8cf', weight=700)
    pads = [rpad(1, -w / 2 + w * 0.17, 0, w * 0.34, l * 0.7), rpad(2, w / 2 - w * 0.17, 0, w * 0.34, l * 0.7)]
    return Package(objs, pads, outline=(-w / 2 - 0.3, -l / 2 - 0.3, w / 2 + 0.3, l / 2 + 0.3))


def ecap(d, h, sleeve='#14161a', stripe='#c9a75f', value='', volts=''):
    r = d / 2.0
    seal = cylinder(0, 0, r * 0.96, 0, 0.5, '#3a3c40', n=40)
    can = cylinder(0, 0, r, 0.5, h - 0.45, sleeve, top='#c4cad2', n=48, stripe=(195, 250, stripe))
    rim = cone(0, 0, r, r * 0.9, h - 0.45, h, '#c9cfd7', top='#cfd5dc', mat='metal', n=48)
    k = r * 0.58
    for a in (90, 210, 330):
        ax, ay = math.cos(math.radians(a)) * k, math.sin(math.radians(a)) * k
        rim.lines.append(([(0, 0, h + 0.001), (ax, ay, h + 0.001)], '#8a919a', 0.24, 0.9))
    rim.decals.append((ring(0, 0, r * 0.86, h + 0.001, 40), '#dfe4ea', 0.35))
    # minus signs printed along the stripe
    for zz in [0.5 + (h - 1.0) * f for f in (0.25, 0.5, 0.75)]:
        a = math.radians(222.5)
        px, py = (r + 0.005) * math.cos(a), (r + 0.005) * math.sin(a)
        tx, ty = -math.sin(a) * 0.45, math.cos(a) * 0.45
        can.lines.append(([(px - tx, py - ty, zz), (px + tx, py + ty, zz)], '#1b1d21', 0.22, 0.9))
    pads = [tpad(1, d * 0.25, 0, 1.8, 0.8, square=True), tpad(2, -d * 0.25, 0, 1.8, 0.8)]
    return Package([seal, can, rim], pads, outline=None)


def header(cols, rows=1, pitch=2.54, base=2.5, pin=6.0, female=False, color=NYLON):
    w, l = cols * pitch, rows * pitch
    objs = []
    if female:
        b = bevel(0, 0, w, l, 0, 8.5, 0.2, color, top='#2b2c31')
        for i in range(cols):
            for j in range(rows):
                x = (i - (cols - 1) / 2.0) * pitch
                y = (j - (rows - 1) / 2.0) * pitch
                flat(b, [(x - 0.5, y - 0.5), (x + 0.5, y - 0.5), (x + 0.5, y + 0.5), (x - 0.5, y + 0.5)], 8.5, '#0a0b0d')
        objs.append(b)
    else:
        b = bevel(0, 0, w, l, 0, base, 0.2, color, top='#2b2c31')
        for i in range(cols):
            x = (i - (cols - 1) / 2.0) * pitch
            if i:
                b.lines.append(([(x - pitch / 2, -l / 2, base + 0.001), (x - pitch / 2, l / 2, base + 0.001)], '#121316', 0.12, 0.9))
        objs.append(b)
        for i in range(cols):
            for j in range(rows):
                x = (i - (cols - 1) / 2.0) * pitch
                y = (j - (rows - 1) / 2.0) * pitch
                objs.append(cbox(x, y, 0.64, 0.64, base, base + pin - 0.5, GOLD, mat='metal', top='#f0d27a'))
                objs.append(bevel(x, y, 0.64, 0.64, base + pin - 0.5, base + pin, 0.22, GOLD, mat='metal', top='#f5dc8c'))
    pads, n = [], 1
    for i in range(cols):
        for j in range(rows):
            pads.append(tpad(n, (i - (cols - 1) / 2.0) * pitch, ((rows - 1) / 2.0 - j) * pitch, 1.7, 1.0, square=(n == 1)))
            n += 1
    return Package(objs, pads, outline=(-w / 2 - 0.25, -l / 2 - 0.25, w / 2 + 0.25, l / 2 + 0.25), pin1=(-w / 2 - 0.7, l / 2 - 1.27))


def testpad(name):
    return Package([], [Pad(1, ring2d(0, 0, 0.75, 18))])



def ceramic_color(value):
    if 'pF' in value or value == 'match':
        return '#c49a6c'
    if value.startswith('22u') or value.startswith('10u'):
        return '#9c7448'
    return CERAMIC


# --------------------------------------------------------------------------
# Board, isolation domains and placement
# --------------------------------------------------------------------------
G = 0.2                 # the layout grid, shared with the router and the checker
GAP = 3.0               # copper-free channel between isolated domains, mm
GAP_REACH = 1.7         # a cell is in the channel when another domain starts within this distance
BARRIER = 255


def rot_point(x, y, rot):
    c, s = {0: (1, 0), 90: (0, 1), 180: (-1, 0), 270: (0, -1)}[rot % 360]
    return x * c - y * s, x * s + y * c


class Placed(object):
    def __init__(self, ref, part, pkg, cx, cy, rot, dz=0.0):
        self.ref, self.part, self.pkg, self.cx, self.cy, self.rot = ref, part, pkg, cx, cy, rot
        f = lambda p: (cx + rot_point(p[0], p[1], rot)[0], cy + rot_point(p[0], p[1], rot)[1], p[2] + dz)  # noqa: E731
        self.objs = [o.transform(f, rot) for o in pkg.objs]
        self.pads = []
        for pad in pkg.pads:
            poly = [rot_point(x, y, rot) for x, y in pad.poly]
            q = Pad(pad.pin, [(cx + x, cy + y) for x, y in poly], pad.th, pad.drill)
            q.ref, q.slot = ref, pad.slot
            q.net = part.nets.get(pad.pin) if part is not None else None
            if q.net == NC:
                q.net = None
            self.pads.append(q)
        xs, ys = [], []
        for o in self.objs:
            if o.lo is None:
                continue
            xs += [o.lo[0], o.hi[0]]
            ys += [o.lo[1], o.hi[1]]
        for pad in self.pads:
            xs += [p[0] for p in pad.poly]
            ys += [p[1] for p in pad.poly]
        self.bbox = (min(xs), min(ys), max(xs), max(ys))
        pxs = [p[0] for pad in self.pads for p in pad.poly]
        pys = [p[1] for pad in self.pads for p in pad.poly]
        self.pad_box = (min(pxs), min(pys), max(pxs), max(pys))
        self.top = max([o.hi[2] for o in self.objs if o.hi is not None] or [0.0])
        self.outline = None
        if pkg.outline:
            x0, y0, x1, y1 = pkg.outline
            corners = [rot_point(x, y, rot) for x, y in ((x0, y0), (x1, y1))]
            xs2, ys2 = sorted([cx + corners[0][0], cx + corners[1][0]]), sorted([cy + corners[0][1], cy + corners[1][1]])
            self.outline = (xs2[0], ys2[0], xs2[1], ys2[1])
        self.pin1 = None
        if pkg.pin1:
            px, py = rot_point(pkg.pin1[0], pkg.pin1[1], rot)
            self.pin1 = (cx + px, cy + py)


class Board(object):
    def __init__(self, name, title, width, height, design, holes=()):
        self.name, self.title, self.width, self.height, self.layers = name, title, width, height, 4
        self.planes = ['GND', '+3V3']    # inner layers: In1 is ground, In2 is 3.3 V
        self.rails = set(['GND', '+3V3', '+5V', 'VSYS', 'VBAT_F', 'VLDO'])
        self.silk_lines, self.fallback = [], {}
        self.outline = rounded(0, 0, width, height, 2.5)
        self.holes, self.slots = list(holes), []
        self.keepouts, self.keepouts_top, self.route_keepouts = [], [], []
        self.placed, self.extra_objs, self.taken = [], [], []
        self.silk_texts, self.silk_back, self.anchors, self.fiducials = [], [], {}, []
        self.design = design
        self.paint = []                 # (domain name, (x0, y0, x1, y1)), painted in order over LOGIC
        self.domain_names = ['LOGIC']
        self.net_domain = {}
        self.wide = {}
        self.lit = set()
        self._zone = None

    # ---- isolation domains --------------------------------------------------
    def domains(self, paint, nets_by_domain):
        self.paint = list(paint)
        for name, _rect in paint:
            if name not in self.domain_names:
                self.domain_names.append(name)
        for name, nets in nets_by_domain.items():
            if name not in self.domain_names:
                raise ValueError('domain %s has nets but no area on %s' % (name, self.name))
            for net in nets:
                self.net_domain[net] = self.domain_names.index(name)
        self._zone = None

    def domain(self, net):
        return self.net_domain.get(net, 0)

    def ground(self, index):
        """The ground net of a domain, if it has one: the net its pour carries."""
        name = self.domain_names[index]
        if index == 0:
            return 'GND'
        for net, d in self.net_domain.items():
            if d == index and net.startswith('GND_'):
                return net
        return None

    def zone(self):
        """Per grid cell: the domain painted there, or BARRIER inside the copper-free channel."""
        if self._zone is not None:
            return self._zone
        W, H = int(round(self.width / G)) + 1, int(round(self.height / G)) + 1
        base = bytearray(W * H)
        for name, (x0, y0, x1, y1) in self.paint:
            d = self.domain_names.index(name)
            i0, i1 = max(0, int(math.ceil(x0 / G - 1e-9))), min(W - 1, int(math.floor(x1 / G - 1e-9)))
            j0, j1 = max(0, int(math.ceil(y0 / G - 1e-9))), min(H - 1, int(math.floor(y1 / G - 1e-9)))
            for j in range(j0, j1 + 1):
                base[j * W + i0:j * W + i1 + 1] = bytes([d]) * (i1 - i0 + 1)
        zone = bytearray(base)
        reach = int(GAP_REACH / G + 1e-9)
        disk = [(di, dj) for dj in range(-reach, reach + 1) for di in range(-reach, reach + 1)
                if (di * di + dj * dj) * G * G < GAP_REACH * GAP_REACH - 1e-9]
        for j in range(H):
            row = j * W
            for i in range(W):
                d = base[row + i]
                edge = (i + 1 < W and base[row + i + 1] != d) or (j + 1 < H and base[row + W + i] != d) or \
                       (i > 0 and base[row + i - 1] != d) or (j > 0 and base[row - W + i] != d)
                if not edge:
                    continue
                for di, dj in disk:
                    ii, jj = i + di, j + dj
                    if 0 <= ii < W and 0 <= jj < H and base[jj * W + ii] != d:
                        zone[jj * W + ii] = BARRIER
        self._zone = (W, H, zone, base)
        return self._zone

    def zone_at(self, x, y):
        W, H, zone, _base = self.zone()
        i, j = min(max(int(round(x / G)), 0), W - 1), min(max(int(round(y / G)), 0), H - 1)
        return zone[j * W + i]

    def in_domain(self, x0, y0, x1, y1, d):
        W, H, zone, _base = self.zone()
        i0, i1 = max(0, int(math.floor(x0 / G))), min(W - 1, int(math.ceil(x1 / G)))
        j0, j1 = max(0, int(math.floor(y0 / G))), min(H - 1, int(math.ceil(y1 / G)))
        for j in range(j0, j1 + 1):
            row = zone[j * W + i0:j * W + i1 + 1]
            if row.count(d) != len(row):
                return False
        return True

    def barrier_segments(self):
        """The edges of the copper-free channel, as merged horizontal and vertical segments (mm)."""
        W, H, zone, _base = self.zone()
        hor, ver = {}, {}
        for j in range(H):
            for i in range(W):
                b = zone[j * W + i] == BARRIER
                if i + 1 < W and (zone[j * W + i + 1] == BARRIER) != b:
                    ver.setdefault(i, []).append(j)
                if j + 1 < H and (zone[(j + 1) * W + i] == BARRIER) != b:
                    hor.setdefault(j, []).append(i)
        out = []
        for i, js in ver.items():
            js.sort()
            start = prev = js[0]
            for j in js[1:] + [None]:
                if j is None or j != prev + 1:
                    out.append(((i + 0.5) * G, (start - 0.5) * G, (i + 0.5) * G, (prev + 0.5) * G))
                    start = j
                prev = j
        for j, is_ in hor.items():
            is_.sort()
            start = prev = is_[0]
            for i in is_[1:] + [None]:
                if i is None or i != prev + 1:
                    out.append(((start - 0.5) * G, (j + 0.5) * G, (prev + 0.5) * G, (j + 0.5) * G))
                    start = i
                prev = i
        return out

    def barrier_rects(self):
        W, H, zone, _base = self.zone()
        mask = bytearray(1 if v == BARRIER else 0 for v in zone)
        out, active = [], {}
        for j in range(H + 1):
            runs = []
            if j < H:
                i, row = 0, j * W
                while i < W:
                    if mask[row + i]:
                        s = i
                        while i < W and mask[row + i]:
                            i += 1
                        runs.append((s, i - 1))
                    else:
                        i += 1
            nxt = {}
            for run in runs:
                nxt[run] = active.pop(run) if run in active else j
            for (s, e), j0 in active.items():
                out.append(((s - 0.5) * G, (j0 - 0.5) * G, (e + 0.5) * G, (j - 0.5) * G))
            active = nxt
        return out

    # ---- placement ----------------------------------------------------------
    def part_domain(self, part):
        ds = set(self.domain(n) for n in part.nets.values() if n != NC)
        if len(ds) > 1:
            raise ValueError('%s spans domains %s: it needs a fixed place on the barrier' % (part.ref, sorted(self.domain_names[d] for d in ds)))
        return ds.pop() if ds else 0

    def place(self, ref, part, pkg, cx, cy, rot=0, clear=0.3):
        p = Placed(ref, part, pkg, cx, cy, rot)
        self.placed.append(p)
        x0, y0, x1, y1 = p.bbox
        self.taken.append((x0 - clear, y0 - clear, x1 + clear, y1 + clear))
        self.anchors[ref] = ((x0 + x1) / 2.0, (y0 + y1) / 2.0, p.top)
        return p

    def reserve(self, x0, y0, x1, y1):
        self.taken.append((x0, y0, x1, y1))

    def free(self, x0, y0, x1, y1, d=None):
        if x0 < 1.2 or y0 < 1.2 or x1 > self.width - 1.2 or y1 > self.height - 1.2:
            return False
        for hx, hy, r in self.holes:
            if x1 > hx - r - 1.8 and x0 < hx + r + 1.8 and y1 > hy - r - 1.8 and y0 < hy + r + 1.8:
                return False
        for k in self.keepouts:
            if x1 > k[0] and x0 < k[2] and y1 > k[1] and y0 < k[3]:
                return False
        for a in self.taken:
            if x1 > a[0] and x0 < a[2] and y1 > a[1] and y0 < a[3]:
                return False
        if d is not None and not self.in_domain(x0, y0, x1, y1, d):
            return False
        return True

    def pads(self):
        for p in self.placed:
            for pad in p.pads:
                yield pad

    def pad(self, ref, pin):
        for p in self.placed:
            if p.ref == ref:
                for pad in p.pads:
                    if pad.pin == str(pin):
                        return pad
        raise KeyError('%s.%s is not placed' % (ref, pin))


def pkg_extent(pkg):
    xs, ys = [], []
    for o in pkg.objs:
        if o.lo is None:
            continue
        xs += [o.lo[0], o.hi[0]]
        ys += [o.lo[1], o.hi[1]]
    for pad in pkg.pads:
        xs += [p[0] for p in pad.poly]
        ys += [p[1] for p in pad.poly]
    return min(xs), min(ys), max(xs), max(ys)


def rounded(x0, y0, x1, y1, r, n=8):
    pts = []
    for cx, cy, a0 in ((x1 - r, y0 + r, -90), (x1 - r, y1 - r, 0), (x0 + r, y1 - r, 90), (x0 + r, y0 + r, 180)):
        for i in range(n + 1):
            a = math.radians(a0 + 90.0 * i / n)
            pts.append((cx + r * math.cos(a), cy + r * math.sin(a)))
    return pts


make_package = None     # set by packages.py: part -> Package


def find_spot(board, part, pkg, tx, ty, gap, d, aim=None):
    """The free place nearest (tx, ty). aim = (pin, x, y): among the places found at that
    distance, take the rotation that brings that pin closest to (x, y)."""
    x0, y0, x1, y1 = pkg_extent(pkg)
    step = 0.25
    for radius in range(0, 400):
        r = radius * step
        n = max(1, int(2 * math.pi * r / step))
        found = []
        for i in range(n):
            a = 2 * math.pi * i / n
            cx, cy = round((tx + r * math.cos(a)) / 0.05) * 0.05, round((ty + r * math.sin(a)) / 0.05) * 0.05
            for rot in (0, 90, 180, 270):
                ex = [rot_point(x, y, rot) for x, y in ((x0, y0), (x1, y1))]
                bx0, bx1 = sorted([cx + ex[0][0], cx + ex[1][0]])
                by0, by1 = sorted([cy + ex[0][1], cy + ex[1][1]])
                if not board.free(bx0 - gap, by0 - gap, bx1 + gap, by1 + gap, d):
                    continue
                score = 0.0
                if aim:
                    for pad in pkg.pads:
                        if pad.pin == aim[0]:
                            px, py = rot_point(pad.center[0], pad.center[1], rot)
                            score = math.hypot(cx + px - aim[1], cy + py - aim[2])
                found.append((score, rot, cx, cy))
            if found and not aim:
                break
        if found:
            found.sort()
            return found[0][2], found[0][3], found[0][1]
    return None


def auto_place(board, parts, lit=(), gap=0.45):
    """Hinted parts go beside the pin they serve, in the order the design lists them.
    The rest go, most-connected first, next to the pads they join."""
    near = board.design.near
    grounds = set(board.ground(i) for i in range(len(board.domain_names)))
    rails = grounds | set(board.rails)
    waiting = list(parts)
    progress = True
    while waiting and progress:
        progress = False
        for part in list(waiting):
            hint = near.get(part.ref)
            if not hint:
                continue
            try:
                target = board.pad(hint[0], hint[1])
            except KeyError:
                continue
            pkg = make_package(part, part.ref in lit)
            d = board.part_domain(part)
            aim = None
            for number, net in part.nets.items():
                if net == target.net and net != NC:
                    aim = (number, target.center[0], target.center[1])
                    break
            spot = find_spot(board, part, pkg, target.center[0], target.center[1], gap, d, aim)
            if spot is None:
                raise ValueError('no room for %s' % part.ref)
            board.place(part.ref, part, pkg, *spot)
            waiting.remove(part)
            progress = True
    remaining = {p.ref: p for p in waiting}
    while remaining:
        positions = {}
        for pad in board.pads():
            if pad.net and pad.net not in rails:
                positions.setdefault(pad.net, []).append(pad.center)
        best, best_key = None, None
        for ref, part in remaining.items():
            nets = [n for n in set(part.nets.values()) if n not in rails and n != NC]
            key = (sum(len(positions.get(n, [])) for n in nets), -len(ref), ref)
            if best_key is None or key > best_key:
                best, best_key = ref, key
        part = remaining.pop(best)
        pkg = make_package(part, part.ref in lit)
        d = board.part_domain(part)
        nets = [n for n in set(part.nets.values()) if n not in rails and n != NC]
        pts = [min(positions[n], key=lambda c: c[0] + c[1]) for n in nets if positions.get(n)]
        if pts:
            tx, ty = sum(p[0] for p in pts) / len(pts), sum(p[1] for p in pts) / len(pts)
        else:
            tx, ty = board.fallback.get(part.ref, (board.width / 2.0, board.height / 2.0))
        tx, ty = board.fallback.get(part.ref, (tx, ty))
        spot = find_spot(board, part, pkg, tx, ty, gap, d)
        if spot is None:
            raise ValueError('no room for %s' % best)
        board.place(best, part, pkg, *spot)
