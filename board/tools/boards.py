# -*- coding: utf-8 -*-
"""Where things sit on OBELISK-1, 164 x 142 mm, four layers.

  top edge      field side: supply, outputs, alarm, inputs. The watchdog relay
                and ten optocouplers stand on the line between it and the rest
  right         the FPGA module, plugged into two strips, turned by half a turn
                so that its supply pins face the converters
  below it      the eight loop inputs, each in a column of its own under its
                terminal, and the converter
  bottom left   24 V input; next to it the isolated field bus
  left          converters, relay drive, flash, and the name

Large parts and everything that stands on a line between two circuits are
placed here. The rest goes next to the pin it serves (pcb_model.auto_place).
"""
import math
import os
import sys

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import design  # noqa: E402
import packages as P  # noqa: E402
import pcb_model as M  # noqa: E402

ORDER = ('obelisk-1',)
W, H = 164.0, 142.0
LINE = 107.0                            # between LOGIC and FIELD
BUS = (30.0, 0.0, 58.0, 33.0)           # the island of the field bus
TOP, BOTTOM = H - 10.2, 10.2            # pin rows of the terminals
AI_X = [82.0 + (i - 2) * 5.08 for i in range(4)] + [112.5 + (i - 2) * 5.08 for i in range(4)]


def obelisk(board, x, y, h):
    """The mark: a stone with four sides, drawn in legend."""
    w, t = h * 0.16, h * 0.1
    lines = board.silk_lines
    lines.append(([(x - w, y), (x - t, y + h * 0.84), (x, y + h), (x + t, y + h * 0.84), (x + w, y), (x - w, y)], 0.35))
    lines.append(([(x - t, y + h * 0.84), (x + t * 0.25, y + h * 0.84), (x + t, y + h * 0.84)], 0.2))
    lines.append(([(x + t * 0.25, y + h * 0.84), (x + w * 0.3, y)], 0.25))
    lines.append(([(x, y + h), (x + t * 0.25, y + h * 0.84)], 0.2))
    for k in range(1, 15):                  # courses of stone on the side in shadow
        f = k / 15.0
        yy = y + h * 0.84 * f
        a, b = x + w * 0.3 + (t * 0.25 - w * 0.3) * f, x + w + (t - w) * f
        lines.append(([(a, yy), (b, yy)], 0.18))


def build(name='obelisk-1'):
    d = design.build()
    r = d.roles
    board = M.Board(name, 'OBELISK-1', W, H, d, holes=[(4.5, 4.5, 1.6), (W - 4.5, 4.5, 1.6), (4.5, H - 4.5, 1.6), (W - 4.5, H - 4.5, 1.6)])
    board.domains([('FIELD', (-1.0, LINE, W + 1.0, H + 1.0)), ('BUS', BUS)], d.domains)
    board.rails = set(['GND', '+3V3', '+5V', '+5V_M', '+24V', 'VF', 'VF_SAFE'])
    board.wide = dict([(n, 2) for n in ('24V_IN', '24V_FUSED', '+24V', '+5V_M', 'VF', 'VF_SAFE')] + [(n, 1) for n in ('+5V', 'GND_FIELD', 'GND_BUS', 'VISO', 'VISO_IN')] +
                      [('OUT%d' % i, 1) for i in range(6)])
    board.lit = set(r[k] for k in ('LED_PWR', 'LED_ARM', 'LED_DO0', 'LED_DO3', 'LED_DI0'))
    fixed = {
        'J_FLD': (16.0, TOP, 180), 'J_OUTA': (38.0, TOP, 180), 'J_OUTB': (63.0, TOP, 180), 'J_IN': (103.5, TOP, 180),
        'J_PWR': (16.0, BOTTOM, 0), 'J_BUS': (44.0, BOTTOM, 0), 'J_AIA': (82.0, BOTTOM, 0), 'J_AIB': (112.5, BOTTOM, 0),
        'K1': (14.0, LINE + 5.1, 180), 'U_485': (44.0, BUS[3], 270),
        'F1': (11.0, 18.6, 0), 'D_TVS': (22.0, 18.8, 0), 'D_REV': (10.0, 24.0, 0), 'C_BULK': (21.6, 26.4, 0),
        'U_5': (10.0, 37.0, 0), 'U_5M': (24.0, 37.0, 0), 'U_33': (65.0, 25.0, 90),
        'U_FLASH': (67.0, 38.4, 0), 'U_ADC': (97.2, 29.4, 90), 'U_REF': (118.0, 28.6, 0),
        'SW_KEY': (150.0, 17.0, 0), 'J_CON': (134.6, 8.0, 0),
        'D_PUMP': (34.0, 96.0, 0), 'Q_ARM': (27.0, 96.0, 0), 'Q_OK': (21.4, 96.0, 0), 'LED_ARM': (10.0, 94.0, 0), 'LED_PWR': (38.0, 48.0, 0), 'R_PWR': (33.4, 48.0, 0),
        'D_BUS': (44.0, 16.4, 0), 'JP_TERM': (52.6, 19.0, 90), 'C_FLD': (6.0, 117.0, 90),
    }
    fixed = dict((r[k], v) for k, v in fixed.items())
    sx, sy = design.strip_xy('U4', 1), design.strip_xy('U4', 64)
    fixed[r['J_U4']] = ((sx[0] + sy[0]) / 2.0, (sx[1] + sy[1]) / 2.0, 180)
    sx, sy = design.strip_xy('U2', 1), design.strip_xy('U2', 64)
    fixed[r['J_U2']] = ((sx[0] + sy[0]) / 2.0, (sx[1] + sy[1]) / 2.0, 180)
    for i, x in enumerate(design.DO_X):
        fixed[r['U_DO%d' % i]] = (x, LINE, 90)
        fixed[r['Q_DO%d' % i]] = (x + 1.2, 117.4, 0)
        fixed[r['D_DO%d' % i]] = (x + 1.6, 121.6, 0)
        fixed[r['LED_DO%d' % i]] = (x + 1.6, 125.0, 180)
    for i, x in enumerate(design.DI_X):
        fixed[r['U_DI%d' % i]] = (x, LINE, 270)
        fixed[r['LED_DI%d' % i]] = (x + 1.0, 125.0, 0)
    for i, x in enumerate(AI_X):
        fixed[r['R_AI%d' % i]] = (x - 1.25, 16.7, 90)
        fixed[r['RS_AI%d' % i]] = (x + 1.25, 16.7, 90)
        fixed[r['D_AI%d' % i]] = (x - 0.1, 21.2, 180)
    for k, name_ in enumerate(('24V', '5V', '5V M', '3V3', 'VREF', '0V')):
        fixed[r['TP_' + name_]] = (8.0 + 7.0 * k, 54.0, 0)

    # room for the legend
    for i in range(6):
        board.reserve(design.DO_X[i] - 3.9, 120.7, design.DO_X[i] - 2.0, 122.5)
    for i in range(4):
        board.reserve(design.DI_X[i] - 3.0, 124.1, design.DI_X[i] - 1.4, 125.9)
    board.reserve(3.0, 60.0, 72.0, 90.0)                    # the name
    board.reserve(12.6, 92.9, 18.6, 95.0)                   # ARMED
    board.reserve(40.6, 47.0, 47.0, 49.2)                   # POWER
    board.reserve(5.0, 50.6, 46.0, 56.0)                    # test pads
    board.reserve(126.0, 109.5, W - 2.0, H - 2.0)           # the circuits and their limits
    board.reserve(124.5, 1.0, 141.0, 12.5)                  # console
    board.reserve(141.0, 26.0, 160.0, 30.0)                 # key
    # nothing tall under the module, and nothing at all between its strips: it can be pulled without tools
    x0, y0 = design.MODULE_AT[0] - P.MODULE_W / 2.0, design.MODULE_AT[1] - P.MODULE_H / 2.0
    board.module_box = (x0, y0, x0 + P.MODULE_W, y0 + P.MODULE_H)
    board.reserve(x0, y0 + 6.5, x0 + P.MODULE_W, y0 + P.MODULE_H - 6.5)
    for o in P.module_objs():
        board.extra_objs.append(o.transform(lambda p: (x0 + P.MODULE_W - p[0], y0 + P.MODULE_H - p[1], p[2]), 180))

    by_ref = dict((p.ref, p) for p in d.parts)
    for ref, (title, labels) in d.connectors.items():
        part = by_ref[ref]
        x, y, rot = fixed[ref]
        s, n = (1, len(labels)) if rot == 0 else (-1, len(labels))
        part.label_rot = 180 if rot == 180 else 0
        if part.key == 'HEADER3':
            for i, t in enumerate(labels):
                board.silk_texts.append((x + (i - 1) * 2.54, y - 2.6, t, 1.0, 0, 800, 'middle', 0.0))
            board.silk_texts.append((x, y + 2.9, title, 0.95, 0, 800, 'middle', 0.04))
            continue
        pitch_y = y + s * 2.0
        half = max(n * 5.08 / 2.0 + 1.0, len(title) * 0.5)
        board.silk_texts.append((x, pitch_y + s * 1.25, title, 1.1, 0, 800, 'middle', 0.1))
        board.reserve(x - half, min(pitch_y, pitch_y + s * 2.1), x + half, max(pitch_y, pitch_y + s * 2.1))
    for ref, spot in sorted(fixed.items(), key=lambda kv: kv[0]):
        part = by_ref[ref]
        clear = 0.5 if part.key in ('ADM2587E', 'OPTO', 'MCP3208', 'FLASH') else 0.3
        board.place(ref, part, M.make_package(part, ref in board.lit), spot[0], spot[1], spot[2], clear=clear)
    M.auto_place(board, [p for p in d.parts if p.ref not in fixed], board.lit, gap=0.5)
    for p in board.placed:
        bx = p.bbox
        if p.ref not in (r['J_U2'], r['J_U4']) and bx[0] < board.module_box[2] and bx[2] > board.module_box[0] and bx[1] < board.module_box[3] and bx[3] > board.module_box[1]:
            if p.top > P.MODULE_Z - 2.5:
                raise ValueError('%s is too tall to stand under the module' % p.ref)

    # ---- legend
    obelisk(board, 12.0, 61.0, 28.0)
    board.silk_texts += [
        (20.0, 80.6, 'OBELISK-1', 7.0, 0, 800, 'start', 0.5),
        (20.4, 74.6, 'EVERY LAYER.  NO BLACK BOXES.', 1.7, 0, 700, 'start', 0.12),
        (20.4, 70.6, 'RISC-V CONTROLLER   REV A', 1.3, 0, 700, 'start', 0.1),
        (20.4, 67.4, 'NOT A SAFETY DEVICE.  24 V DC ONLY.', 1.1, 0, 700, 'start', 0.05),
        (150.0, 28.0, 'UPDATE KEY', 1.2, 0, 800, 'middle', 0.1),
        (142.0, 134.0, 'FIELD SIDE', 2.2, 0, 800, 'middle', 0.2),
        (142.0, 130.0, 'ISOLATED FROM THE CONTROLLER', 1.0, 0, 700, 'middle', 0.04),
        (142.0, 126.8, 'OUTPUTS SWITCH TO 0V, 100 mA EACH', 1.0, 0, 700, 'middle', 0.04),
        (142.0, 124.2, 'V+ OF 0 1 2 3 5 GOES THROUGH THE RELAY', 1.0, 0, 700, 'middle', 0.04),
        (142.0, 121.6, 'RELAY OPEN: OUTPUTS DEAD, ALARM ON', 1.0, 0, 700, 'middle', 0.04),
        (13.2, 93.9, 'ARMED', 1.1, 0, 800, 'start', 0.04),
        (41.4, 48.0, 'POWER', 1.1, 0, 800, 'start', 0.04),
    ]
    for i in range(6):
        board.silk_texts.append((design.DO_X[i] - 2.9, 121.6, str(i), 1.3, 0, 800, 'middle', 0.0))
    for i in range(4):
        board.silk_texts.append((design.DI_X[i] - 2.2, 125.0, str(i), 1.3, 0, 800, 'middle', 0.0))
    board.silk_back = [
        (W / 2.0, 84.0, 'OBELISK-1', 12.0, 0, 800, 'middle', 1.6),
        (W / 2.0, 73.6, 'Every layer. No black boxes.', 3.4, 0, 600, 'middle', 0.1),
        (W / 2.0, 66.0, 'DESIGNED FROM THE LOGIC GATES UP', 1.9, 0, 700, 'middle', 0.2),
        (W / 2.0, 60.6, '24 V DC ONLY   NEVER MAINS   NOT CERTIFIED', 1.6, 0, 800, 'middle', 0.12),
        (W / 2.0, 50.0, 'lumidren', 5.6, 0, 400, 'middle', 0.14),
        (W / 2.0, 44.0, 'github.com/lumidren/obelisk', 1.5, 0, 600, 'middle', 0.05),
    ]
    board.fiducials = [(W - 12.0, 6.0), (5.4, 86.0), (W - 8.0, H - 12.0)]
    return board


if __name__ == '__main__':
    b = build()
    print('%d parts placed, %d circuits' % (len(b.placed), len(b.domain_names)))
