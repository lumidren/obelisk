# -*- coding: utf-8 -*-
"""Package models: a 3D body for the renders and copper pads numbered the way
the datasheet numbers them. The generic solids are in pcb_model.py.

The models of the discrete parts, the terminals, the relay, the optocoupler and
the key switch come from an earlier board project of mine, where they were
compared with the manufacturers' drawings; parts.py says what was compared.
The module is drawn from the dimension figure in its manual.
"""
import pcb_model
from pcb_model import *  # noqa: F401,F403
from pcb_model import (EPOXY, GOLD, METAL, NYLON, TIN, Obj, Package, bevel, box, cbox, ceramic_color, cylinder, dual_row, ecap, flat, gull,
                       header, mix, passive, resistor, ring2d, rpad, shade, sot, testpad, text, tpad)

LED_COLOURS = {'LED_G': '#3ddc84', 'LED_R': '#ff4b3e', 'LED_Y': '#ffc53d'}
PHOENIX = '#3f7d37'
pcb_model.EIA.update({'137R': '1370', '390R': '391', '470R': '471', '120R': '121', '4.7k': '472'})


def led0805(color, lit):
    pkg = passive(2.0, 1.25, 0.7, '#f2f4f6', TIN, top=mix('#ffffff', color, 0.45))
    if lit:
        lens = cbox(0, 0, 1.1, 0.95, 0.7, 0.78, color, mat='emit')
        lens.glows.append(((0, 0, 1.0), color, 3.0))
    else:
        lens = cbox(0, 0, 1.1, 0.95, 0.7, 0.78, mix('#f4f6f8', color, 0.55))
    pkg.objs.append(lens)
    pkg.pads = [rpad(1, -1.1, 0, 1.1, 1.25), rpad(2, 1.1, 0, 1.1, 1.25)]      # Kingbright APT2012 solder pattern
    pkg.outline = (-2.05, -1.0, 2.05, 1.0)
    pkg.pin1 = (-2.45, 0)
    return pkg


def sot223(mark):
    body = bevel(0, 0, 6.5, 3.5, 0.1, 1.7, 0.15, EPOXY)
    text(body, 0, 0, 1.7, mark, 0.8, weight=700)
    objs, pads = [body], []
    for i, x in enumerate((-2.3, 0.0, 2.3)):
        objs += gull(x, -2.6, 0.7, 1.7, 'y-', h=0.9)
        pads.append(rpad(i + 1, x, -3.15, 1.2, 2.0))
    objs += gull(0, 2.6, 3.0, 1.7, 'y+', h=0.9)
    pads.append(rpad(4, 0, 3.15, 3.4, 2.0))
    return Package(objs, pads, outline=(-3.6, -4.4, 3.6, 4.4), pin1=(-3.5, -4.6))


def fuse_nano2():
    length, width, height, cap = 6.1, 2.69, 2.69, 1.45
    body = box(-length / 2 + cap, -width / 2 + 0.08, 0.08, length / 2 - cap, width / 2 - 0.08, height - 0.08, '#e9e4d4', top='#f1ecdd')
    text(body, 0, 0, height - 0.08, 'F 1A', 0.9, color='#3a3d44', weight=800)
    ends = [box(-length / 2, -width / 2, 0, -length / 2 + cap, width / 2, height, TIN, 'metal'),
            box(length / 2 - cap, -width / 2, 0, length / 2, width / 2, height, TIN, 'metal')]
    pads = [rpad(1, -2.455, 0, 1.96, 3.15), rpad(2, 2.455, 0, 1.96, 3.15)]     # Littelfuse 451 pad layout
    return Package([body] + ends, pads, outline=(-4.5, -2.0, 4.5, 2.0))


def ecap8(value):
    pkg = ecap(8.0, 11.5, sleeve='#15171b', stripe='#c9a75f', value=value)
    pkg.pads = [tpad(1, 1.75, 0, 1.8, 0.8, square=True), tpad(2, -1.75, 0, 1.8, 0.8)]
    pkg.outline = (-4.3, -4.3, 4.3, 4.3)
    pkg.plus = (3.55, 3.55)                 # in the corner the round can leaves open, on the side of pin 1
    return pkg


def mstba(poles, labels=None, label_rot=0):
    """Phoenix MSTBA 2,5/N-G-5,08 header with its MSTB 2,5/N-ST-5,08 screw plug mated.
    Pins along x at y = 0, pin 1 at -x; the plug enters from -y, screws on top."""
    w = poles * 5.08 + 2.0                  # Phoenix: width = N x 5.08 + 2.0, depth 12.0, installed height 8.57
    x0, x1 = -w / 2.0, w / 2.0
    back, front, h = 2.0, -10.0, 8.57       # pin row 2.0 mm from the back wall, 10.0 mm from the plug face
    floor = box(x0, front, 0.0, x1, back, 1.6, PHOENIX)
    wall = box(x0, back - 1.6, 1.6, x1, back, h, PHOENIX)
    sides = [box(x0, front, 1.6, x0 + 1.0, back - 1.6, h, PHOENIX), box(x1 - 1.0, front, 1.6, x1, back - 1.6, h, PHOENIX)]
    objs = [floor, wall] + sides
    pw = poles * 5.08
    # the plug: a low contact nose inside the header, the clamp block with its screws out in front
    nose = bevel(0, -4.5, pw - 0.4, 8.2, 1.7, 11.4, 0.4, PHOENIX, top=shade(PHOENIX, 1.05))
    plug = bevel(0, -13.45, pw, 9.7, 1.7, 15.0, 0.7, PHOENIX, top=shade(PHOENIX, 1.07))
    objs += [nose, plug]
    pads = []
    for i in range(poles):
        x = (i - (poles - 1) / 2.0) * 5.08
        flat(plug, ring2d(x, -13.2, 2.1, 22), 15.0, '#22381c')
        screw = cylinder(x, -13.2, 1.8, 12.0, 14.2, METAL, top='#d5dae0', mat='metal', n=22)
        screw.lines.append(([(x - 1.3, -13.2, 14.201), (x + 1.3, -13.2, 14.201)], '#565d67', 0.45, 0.95))
        objs.append(screw)
        objs.append(box(x - 1.6, -18.36, 3.4, x + 1.6, -18.25, 8.4, '#0d100c'))
        objs.append(box(x - 1.3, -18.28, 4.4, x + 1.3, -17.9, 5.5, TIN, 'metal'))
        if i:
            plug.lines.append(([(x - 2.54, -18.0, 15.001), (x - 2.54, -8.9, 15.001)], '#30602a', 0.16, 0.9))
            nose.lines.append(([(x - 2.54, -8.4, 11.401), (x - 2.54, -0.6, 11.401)], '#30602a', 0.16, 0.9))
        if labels:
            text(nose, x, -4.5, 11.4, labels[i], 1.6 if len(labels[i]) < 3 else 1.2, color='#f1f5ee', rot=label_rot, weight=800, family='sans')
        pads.append(tpad(i + 1, x, 0.0, 2.2, 1.4, square=(i == 0)))
    return Package(objs, pads, outline=(x0 - 0.2, front + 0.6, x1 + 0.2, back + 0.2), pin1=None)


def relay_g5v2(mark):
    body = bevel(0, 0, 10.1, 20.5, 0.3, 11.5, 0.5, '#1c1d20', top='#222327')
    text(body, 1.9, 0, 11.5, 'OMRON', 1.55, color='#e6e8ea', rot=90, weight=800, family='sans')
    text(body, -0.3, 0, 11.5, 'G5V-2', 1.3, color='#e6e8ea', rot=90, weight=700, family='sans')
    text(body, -2.3, 0, 11.5, mark, 1.0, color='#c8ccd1', rot=90, family='sans')
    flat(body, [(-4.4, 8.6), (-2.2, 8.6), (-2.2, 9.5), (-4.4, 9.5)], 11.5, '#e6e8ea', 0.9)
    pads = []
    for n in (1, 4, 6, 8):
        pads.append(tpad(n, -3.81, 8.89 - (n - 1) * 2.54, 1.7, 1.0, square=(n == 1)))
    for n in (9, 11, 13, 16):
        pads.append(tpad(n, 3.81, -8.89 + (n - 9) * 2.54, 1.7, 1.0))
    return Package([body], pads, outline=(-5.3, -10.5, 5.3, 10.5), pin1=(-5.25, 11.2))      # off the corner beside pin 1


def sip3_regulator():
    """RECOM R-78 style SIP-3 module standing on its pins."""
    body = bevel(0, 2.25, 11.5, 8.5, 0.6, 17.5, 0.4, '#18191c', top='#1f2023')
    text(body, 0, 3.4, 17.5, 'RECOM', 1.5, color='#e3e5e8', weight=800, family='sans')
    text(body, 0, 1.4, 17.5, 'R-78HB5.0-0.5', 0.95, color='#c9ccd1', family='sans')
    objs = [body]
    pads = []
    for i in range(3):
        x = (i - 1) * 2.54
        objs.append(cbox(x, 0, 0.5, 0.3, 0, 0.7, TIN, mat='metal'))
        pads.append(tpad(i + 1, x, 0.0, 1.7, 1.0, square=(i == 0)))
    return Package(objs, pads, outline=(-6.1, -2.2, 6.1, 6.8), pin1=(-6.6, 0))


def opto(per_side, mark, row, pad_x, pad_y):
    """Gull-wing SMD optocoupler, 2.54 mm pitch. row: pad row centres apart; pad_x along the lead, pad_y across it."""
    length = per_side * 2.54 - 0.5
    body = bevel(0, 0, 6.5, length, 0.3, 3.5, 0.3, EPOXY)
    flat(body, ring2d(-2.3, length / 2 - 0.9, 0.35, 14), 3.5, '#3b4049')
    text(body, 0.3, 0.0, 3.5, mark, 0.8 if per_side > 2 else 0.62, rot=90, weight=700)
    objs, pads = [body], []
    ys = [((per_side - 1) / 2.0 - i) * 2.54 for i in range(per_side)]
    for i, y in enumerate(ys):
        objs += gull(-4.17, y, 1.83, 0.9, 'x-', h=1.9)
        pads.append(rpad(i + 1, -row / 2.0, y, pad_x, pad_y))
    for i, y in enumerate(reversed(ys)):
        objs += gull(4.17, y, 1.83, 0.9, 'x+', h=1.9)
        pads.append(rpad(per_side + i + 1, row / 2.0, y, pad_x, pad_y))
    half_w, half_l = row / 2.0 + pad_x / 2.0 + 0.25, length / 2 + 0.3
    return Package(objs, pads, outline=(-half_w, -half_l, half_w, half_l), pin1=(-half_w - 0.4, ys[0]))


def key_switch():
    """NKK SK12BG13, straight PC terminals with bracket, key inserted. Origin on the switch axis.
    Catalogue footprint: terminals 1, 2 and C1 in one column at x = +5.08, four bracket legs, all 0.8 mm holes.
    Pad numbers follow the schematic symbol: 1 = C1 (common), 2 = terminal 2 (closed when the key is turned), 3 = terminal 1."""
    base = bevel(0, 0, 14.5, 15.74, 0.0, 10.5, 0.4, '#1b1c1f')
    nut = cylinder(0, 0, 7.4, 10.5, 12.0, '#b9bec6', top='#c9ced6', mat='metal', n=6)
    barrel = cylinder(0, 0, 6.0, 12.0, 21.0, METAL, top='#d9dde3', mat='metal', n=44)
    flat(barrel, ring2d(0, 0, 4.2, 30), 21.0, '#aeb4bd')
    flat(barrel, [(-3.0, -0.55), (3.0, -0.55), (3.0, 0.55), (-3.0, 0.55)], 21.0, '#1b1d21')
    blade = box(-2.7, -0.4, 21.0, 2.7, 0.4, 25.0, '#c5cad1', mat='metal')
    pads = [tpad(1, 5.08, -5.08, 1.5, 0.8, square=True), tpad(2, 5.08, 2.54, 1.5, 0.8), tpad(3, 5.08, 5.08, 1.5, 0.8)]
    for x, y in ((-5.08, 7.62), (-5.08, -7.62), (5.08, 7.62), (5.08, -7.62)):
        pads.append(tpad('M', x, y, 1.5, 0.8))
    bow = [bevel(0, 0, 12.0, 2.6, 25.0, 27.2, 0.5, '#101113'), bevel(0, 0, 20.0, 2.6, 27.2, 33.6, 0.6, '#101113'),
           bevel(0, 0, 13.0, 2.6, 33.6, 35.8, 0.7, '#101113', top='#18191c')]
    return Package([base, nut, barrel, blade] + bow, pads, outline=(-7.6, -8.6, 7.6, 8.6), pin1=(6.6, -5.08))


def diode(w, l, h, mark, land):
    """land: (inner edge, outer edge, width) of the pads, from the maker's pad layout."""
    pkg = pcb_model.diode(w, l, h, mark=mark)
    a, b, wide = land
    pkg.pads = [rpad(1, -(a + b) / 2.0, 0, b - a, wide), rpad(2, (a + b) / 2.0, 0, b - a, wide)]
    return pkg


# --------------------------------------------------------------------------
# The FPGA module, QMTECH XC7A100T core board, in its own frame: the lower left
# corner of the figure in the manual is (0, 0), component side up.
# --------------------------------------------------------------------------
MODULE_W, MODULE_H = 84.1, 67.1         # manual, figure 2-1
MODULE_ROWS = 60.96                     # the figure says 61 from row to same row: 24 pitches of 2.54
MODULE_X0 = 2.29                        # first column; measured in the figure, it only places the outline
MODULE_Y0 = 1.80                        # lower row of U4, likewise
MODULE_Z = 11.0                         # a 2.5 mm pin strip and an 8.5 mm socket lift the module this high


def module_pin(header_name, n):
    """Where pin n of header U2 or U4 is, in the module's frame."""
    x = MODULE_X0 + (n - 1) // 2 * 2.54
    y = MODULE_Y0 + (2.54 if n % 2 == 0 else 0.0)
    return x, y + (MODULE_ROWS if header_name == 'U2' else 0.0)


def strip_2x32():
    """A 2 x 32 pin strip under one row of the module, odd pins in the lower row, pin 1 at the left."""
    w, l = 32 * 2.54, 5.08
    base = bevel(0, 0, w, l, 0, 2.5, 0.2, NYLON, top='#2b2c31')
    objs, pads = [base], []
    for n in range(1, 65):
        x = ((n - 1) // 2 - 15.5) * 2.54
        y = 1.27 if n % 2 == 0 else -1.27
        objs.append(cbox(x, y, 0.64, 0.64, 2.5, 8.5, GOLD, mat='metal', top='#f0d27a'))
        pads.append(tpad(n, x, y, 1.6, 1.0, square=(n == 1)))
    return Package(objs, pads, outline=(-w / 2 - 0.25, -l / 2 - 0.25, w / 2 + 0.25, l / 2 + 0.25), pin1=(-w / 2 - 0.8, -1.27))


def module_objs():
    """What one sees of the module. Positions of the parts are read from the figure; nothing electrical depends on them."""
    z = MODULE_Z
    top = z + 1.6
    pcb = box(0, 0, z, MODULE_W, MODULE_H, top, '#141619', top='#17191d')
    for name in ('U2', 'U4'):
        for n in range(1, 65):
            x, y = module_pin(name, n)
            flat(pcb, ring2d(x, y, 0.85, 16), top, '#cfd4da')
            flat(pcb, ring2d(x, y, 0.42, 12), top, '#8e949c')
        x, y = module_pin(name, 1)
        text(pcb, x - 0.1, y - 1.35 if name == 'U4' else y - 1.5, top, name + '  1', 0.9, color='#e9edf2')
    fpga = bevel(39.4, 34.3, 27.0, 27.0, top, top + 2.2, 0.25, '#26282d', top='#2c2f35')
    text(fpga, 39.4, 38.2, top + 2.2, 'ARTIX-7', 3.4, color='#aab2bd', weight=700, family='sans')
    text(fpga, 39.4, 33.6, top + 2.2, 'XC7A100T', 2.0, color='#aab2bd')
    text(fpga, 39.4, 30.4, top + 2.2, 'FGG676', 1.6, color='#aab2bd')
    flat(fpga, ring2d(28.0, 45.6, 0.6, 16), top + 2.2, '#4a4f58')
    ddr = bevel(12.5, 40.7, 9.0, 14.0, top, top + 1.1, 0.1, EPOXY)
    text(ddr, 12.5, 40.7, top + 1.1, 'DDR3', 1.5, rot=90)
    flash = bevel(17.9, 24.4, 5.2, 5.2, top, top + 1.8, 0.15, EPOXY)
    jack = bevel(77.0, 50.9, 14.0, 9.0, top, top + 10.8, 0.4, '#1a1b1e', top='#222327')
    hole = box(84.02, 47.9, top + 3.0, 84.06, 53.9, top + 9.0, '#050506')
    osc = bevel(42.5, 52.6, 3.2, 5.0, top, top + 1.2, 0.1, METAL, mat='metal', top='#d6dae0')
    coils = [bevel(x, y, w, l, top, top + h, 0.3, '#5b5f66', top='#6b7078') for x, y, w, l, h in
             ((6.2, 57.0, 4.2, 4.2, 2.2), (6.2, 25.8, 4.2, 4.2, 2.2), (57.6, 47.8, 4.4, 5.0, 2.2), (62.0, 28.5, 7.0, 7.0, 3.0))]
    jtag = header(6, 1)
    strip = []
    for o in jtag.objs:
        strip.append(o.transform(lambda p: (2.3 - p[1], 14.9 + p[0], p[2] + top), 90))
    keys = []
    for y in (13.7, 9.5):
        keys.append(bevel(79.2, y, 6.0, 3.6, top, top + 1.8, 0.15, '#d8d3c6'))
        keys.append(cylinder(79.2, y, 0.9, top + 1.8, top + 2.3, '#17181b', n=18))
    small = []
    for k, (x, y) in enumerate([(3.2, 48.8), (5.2, 48.8), (14.0, 51.6), (17.6, 51.6), (21.5, 47.0), (21.5, 45.5), (21.5, 44.0), (21.5, 42.4), (4.2, 32.6), (4.2, 29.0),
                                (56.4, 40.0), (59.2, 40.0), (71.2, 25.4), (71.2, 23.0), (71.2, 20.6), (71.2, 18.2), (57.4, 20.4), (57.4, 17.8), (77.2, 31.0), (80.0, 31.0),
                                (65.0, 43.0), (72.5, 37.2), (72.5, 35.4), (62.4, 56.8), (66.0, 56.8), (48.8, 59.2), (54.0, 59.2), (24.8, 19.6)]):
        small.append(cbox(x, y, 1.6, 2.4 if k % 3 == 0 else 1.0, top, top + 1.0, '#b78a58' if k % 4 else '#26282d'))
    text(pcb, 30.0, 11.8, top, 'Artix-7 XC7A100T Core Board', 1.7, color='#e9edf2', weight=700, family='sans')
    text(pcb, 30.6, 57.0, top, 'QMTECH', 2.4, color='#e9edf2', weight=800, family='sans')
    # the two sockets that are soldered to its underside
    sockets = []
    for y in (MODULE_Y0 + 1.27, MODULE_Y0 + 1.27 + MODULE_ROWS):
        sockets.append(bevel(MODULE_X0 + 15.5 * 2.54, y, 32 * 2.54, 5.08, 2.6, z, 0.1, '#17181b'))
    return [pcb] + sockets + [fpga, ddr, flash, jack, hole, osc] + coils + strip + keys + small


def _package(part, lit=False):
    name, value, key = part.footprint.split(':')[-1], part.value, getattr(part, 'key', '')
    if name == 'TestPad_D1.5':
        return testpad(value)
    if name == 'R_0805':
        return resistor(2.0, 1.25, 0.5, value.split(' ')[0])
    if name == 'R_1206':
        return resistor(3.2, 1.6, 0.55, value.split(' ')[0])
    if name == 'C_0805':
        return passive(2.0, 1.25, 0.95, ceramic_color(value))
    if name == 'C_1206':
        return passive(3.2, 1.6, 1.4, ceramic_color(value))
    if name == 'L_0603':
        return passive(1.6, 0.8, 0.8, '#2f3136')
    if name == 'LED_0805':
        return led0805(LED_COLOURS[key], lit)
    if name == 'SOIC-20W':
        return dual_row(7.5, 12.8, 10, 1.27, 2.35, 1.4, 0.42, 'ADM2587E', 'BRWZ', size=0.95)
    if name == 'SOIC-16':
        return dual_row(3.9, 9.9, 8, 1.27, 1.6, 1.05, 0.42, 'MCP3208', 'CI/SL', size=0.8)
    if name == 'SOIC-8':
        return dual_row(3.9, 4.9, 4, 1.27, 1.6, 1.05, 0.42, value[:9], size=0.55)
    if name == 'SOT-23':
        return sot(3, value[:6])
    if name == 'SOT-223':
        return sot223('GH12E')                          # AP2114H-3.3 marking
    if name == 'D_SMA':
        return diode(5.2, 2.6, 2.1, value[:8], (0.94, 3.1, 1.87))       # Vishay 88746: gap 1.88 max, pad 1.52 x 1.68 min
    if name == 'D_SMB':
        return diode(5.4, 3.6, 2.3, value[:8], (1.37, 3.53, 2.59))      # Littelfuse SMBJ table: gap 2.74 max, pad 2.16 x 2.26 min
    if name == 'D_SOD-123':
        return pcb_model.diode(3.6, 1.6, 1.05)
    if name == 'Fuse_Nano2':
        return fuse_nano2()
    if name == 'CP_Radial_D8':
        return ecap8(value)
    if name.startswith('MSTBA_'):
        return mstba(int(name.split('_')[1]), getattr(part, 'labels', None), getattr(part, 'label_rot', 0))
    if name == 'Relay_G5V-2':
        return relay_g5v2('5 VDC')
    if name == 'SIP-3_R78':
        return sip3_regulator()
    if name == 'SMD-4_Opto':
        return opto(2, '817', 9.0, 1.3, 1.5)             # Lite-On LTV-817S land pattern
    if name == 'KeySwitch_SK12':
        return key_switch()
    if name == 'PinHeader_2x32':
        return strip_2x32()
    if name.startswith('PinHeader_1x'):
        if getattr(part, 'shunt', False):
            pkg = header(2, 1, pin=3.4)
            shunt = bevel(0, 0, 5.0, 2.5, 2.5, 8.4, 0.3, '#c0392b', top='#d2463a')
            text(shunt, 0, 0, 8.4, 'TERM', 0.85, color='#ffe9e6', weight=800)
            pkg.objs = [pkg.objs[0], shunt]
            return pkg
        return header(int(name[-2:]), 1)
    raise ValueError('no package for %s %s %s' % (part.ref, value, name))


def make_package(part, lit=False):
    """The package, with its pin 1 mark moved outwards until it is clear of every pad."""
    pkg = _package(part, lit)
    if pkg.pin1 and pkg.pads:
        x, y = pkg.pin1
        boxes = [(min(q[0] for q in p.poly), min(q[1] for q in p.poly), max(q[0] for q in p.poly), max(q[1] for q in p.poly)) for p in pkg.pads]
        sx, sy = (-1 if x < 0 else 1, 0) if abs(x) >= abs(y) else (0, -1 if y < 0 else 1)
        while any(x0 - 0.42 < x < x1 + 0.42 and y0 - 0.42 < y < y1 + 0.42 for x0, y0, x1, y1 in boxes):
            x, y = x + 0.05 * sx, y + 0.05 * sy
        pkg.pin1 = (round(x, 3), round(y, 3))
    return pkg


pcb_model.make_package = make_package
