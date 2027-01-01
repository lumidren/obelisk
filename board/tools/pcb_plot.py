# -*- coding: utf-8 -*-
"""Fab-style layout drawings of the routed boards, as SVG.

    python board/tools/pcb_plot.py            all boards -> docs/img/<board>-layout.svg

Top view. Top copper in red, bottom copper in blue, pads in gold, vias in grey,
legend in cream. The two inner planes are solid and are described in the
stack-up panel with what pcb_check.py measured on them.
Nothing here is drawn by hand: it is the stored route and the placed pads.
"""
import os
import sys

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
OUT = os.path.join(os.path.dirname(os.path.dirname(HERE)), 'docs', 'img')

BG = '#0c0d0f'
BOARD = '#141518'
TOP = '#e0483f'
BOTTOM = '#3f86d6'
PAD = '#d6ae45'
SILK = '#f4f1e8'
EDGE = '#d6ae45'
GRID = '#1b1d21'
INK = '#f4f1e8'
DIM = '#9a9486'
WARN = '#ffb000'
MONO = "'JetBrains Mono', Consolas, Menlo, 'DejaVu Sans Mono', monospace"
SANS = "Inter, 'Segoe UI', Arial, sans-serif"
TINT = ['#1d2733', '#4a3414', '#173d30', '#3a1d45', '#1c3a52', '#4a2222', '#333d18']


def poly(points, y_flip):
    return ' '.join('%.3f,%.3f' % (x, y_flip(y)) for x, y in points)


def plot(board, route, found, number):
    W, H = board.width, board.height
    s = route.stats()
    errors = sum(len(found[k]) for k in ('shorts', 'close', 'opens', 'planes', 'isolation', 'pads', 'bodies', 'mechanics')) + len(route.failed)
    stack = [('L1  F.Cu', 'signal + ground pour, 35 um'), ('L2  In1.Cu', 'solid ground plane'), ('L3  In2.Cu', 'solid %s plane' % board.planes[1]),
             ('L4  B.Cu', 'signal + ground pour, 35 um'), ('Board', 'FR-4, 4 layers, 1.6 mm'), ('Finish', 'ENIG, matte black mask, white legend')]
    rows = [('Parts placed', '%d' % len(board.placed)), ('Pads', '%d' % sum(1 for _ in board.pads())),
            ('Connections routed', '%d of %d' % (s['routed'], s['connections'])),
            ('Vias', '%d' % s['vias']), ('Track length', '%.0f mm' % s['length']),
            ('Grid, clearance', '0.2 mm, 0.2 mm'), ('Signal / supply width', '0.20 / 0.60 - 1.00 mm'),
            ('Copper check', 'clean, 0 errors' if not errors else '%d ERRORS' % errors)]
    gaps = [('%s: barrels on it' % plane, '%d, in %d piece' % (info['barrels'], info['pieces_used']))
            for plane, info in sorted(found['plane_pieces'].items())]
    gaps += [('%s: antipads cut' % plane, '%d' % info['antipads']) for plane, info in sorted(found['plane_pieces'].items())]
    side = 5.0 + 4.0 * len(stack) + 5.0 + 5.0 + 4.0 * len(rows) + 5.0 + 5.0 + 4.0 * max(1, len(gaps)) + 5.0 + 4.0 * 7 + 2.0
    k = min(1.0, (H + 14.0) / side)
    pad_l, pad_r, pad_t = 16.0, 12.0 + 66.0 * k + 6.0, 22.0
    pad_b = max(16.0, side * k - H - 4.0 + 6.0)
    vw, vh = W + pad_l + pad_r, H + pad_t + pad_b
    flip = lambda y: H - y  # noqa: E731
    o = ['<svg xmlns="http://www.w3.org/2000/svg" viewBox="%.2f %.2f %.2f %.2f" width="%d" height="%d" role="img">' % (
        -pad_l, -pad_t, vw, vh, int(vw * 12), int(vh * 12))]
    o.append('<defs><pattern id="hatch" width="1.2" height="1.2" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">'
             '<path d="M0 0V1.2" stroke="%s" stroke-width="0.22" opacity="0.55"/></pattern>'
             '<marker id="arrow" viewBox="0 0 6 6" refX="5" refY="3" markerWidth="3" markerHeight="3" orient="auto-start-reverse">'
             '<path d="M0 0L6 3L0 6z" fill="%s"/></marker></defs>' % (WARN, DIM))
    o.append('<rect x="%.2f" y="%.2f" width="%.2f" height="%.2f" fill="%s"/>' % (-pad_l, -pad_t, vw, vh, BG))
    grid = []
    for x in range(0, int(W) + 1, 5):
        grid.append('M%d %.2fV%.2f' % (x, -2.0, H + 2.0))
    for y in range(0, int(H) + 1, 5):
        grid.append('M%.2f %dH%.2f' % (-2.0, y, W + 2.0))
    o.append('<path d="%s" stroke="%s" stroke-width="0.06" fill="none"/>' % (''.join(grid), GRID))
    o.append('<polygon points="%s" fill="%s" stroke="none"/>' % (poly(board.outline, flip), BOARD))
    # domains, tinted, clipped to the board; then the channel between them
    o.append('<clipPath id="board"><polygon points="%s"/></clipPath><g clip-path="url(#board)">' % poly(board.outline, flip))
    for name, (x0, y0, x1, y1) in board.paint:
        d = board.domain_names.index(name)
        o.append('<rect x="%.2f" y="%.2f" width="%.2f" height="%.2f" fill="%s" opacity="0.75"/>' % (x0, flip(y1), x1 - x0, y1 - y0, TINT[d % len(TINT)] if d else BOARD))
    o.append('<g fill="%s">%s</g>' % (BG, ''.join('<rect x="%.2f" y="%.2f" width="%.2f" height="%.2f"/>' % (x0, flip(y1), x1 - x0, y1 - y0)
                                                   for x0, y0, x1, y1 in board.barrier_rects())))
    o.append('<g fill="url(#hatch)">%s</g>' % ''.join('<rect x="%.2f" y="%.2f" width="%.2f" height="%.2f"/>' % (x0, flip(y1), x1 - x0, y1 - y0)
                                                        for x0, y0, x1, y1 in board.barrier_rects()))
    o.append('</g>')
    for layer, color, op in ((1, BOTTOM, 0.13), (0, TOP, 0.22)):
        rects = ''.join('<rect x="%.2f" y="%.2f" width="%.2f" height="%.2f"/>' % (x0, flip(y1), x1 - x0, y1 - y0)
                        for net in sorted(route.pours) for x0, y0, x1, y1 in route.pours[net].get(layer, []))
        o.append('<g fill="%s" opacity="%.2f">%s</g>' % (color, op, rects))
    for layer, color, op in ((1, BOTTOM, 0.9), (0, TOP, 0.88)):
        lines = ''.join('<polyline points="%s" stroke-width="%.2f"/>' % (poly(pts, flip), width) for lay, pts, width, net in route.tracks if lay == layer)
        o.append('<g fill="none" stroke="%s" stroke-linecap="round" stroke-linejoin="round" opacity="%.2f">%s</g>' % (color, op, lines))
    pads, drills = [], []
    for pad in board.pads():
        pads.append('<polygon points="%s"/>' % poly(pad.poly, flip))
        if pad.th:
            cx, cy = pad.center
            drills.append(pad.hole_svg(cx, flip(cy)))
    o.append('<g fill="%s" opacity="0.96">%s</g>' % (PAD, ''.join(pads)))
    o.append('<g fill="%s">%s</g>' % (BG, ''.join(drills)))
    vias = ''.join('<circle cx="%.3f" cy="%.3f" r="0.3"/>' % (x, flip(y)) for x, y, net in route.vias)
    holes = ''.join('<circle cx="%.3f" cy="%.3f" r="0.15"/>' % (x, flip(y)) for x, y, net in route.vias)
    o.append('<g fill="#c9d3de">%s</g><g fill="%s">%s</g>' % (vias, BG, holes))
    for hx, hy, r in board.holes:
        o.append('<circle cx="%.3f" cy="%.3f" r="%.3f" fill="none" stroke="%s" stroke-width="0.3"/>' % (hx, flip(hy), r + 1.2, PAD))
        o.append('<circle cx="%.3f" cy="%.3f" r="%.3f" fill="%s"/>' % (hx, flip(hy), r, BG))
    for fx, fy in board.fiducials:
        o.append('<circle cx="%.3f" cy="%.3f" r="0.5" fill="%s"/>' % (fx, flip(fy), PAD))
    for x0, y0, x1, y1 in board.keepouts_top:
        o.append('<rect x="%.2f" y="%.2f" width="%.2f" height="%.2f" fill="none" stroke="%s" stroke-width="0.12" stroke-dasharray="0.8 0.5"/>' % (x0, flip(y1), x1 - x0, y1 - y0, DIM))
        o.append('<text x="%.2f" y="%.2f" font-family="%s" font-size="1.1" fill="%s" text-anchor="middle">NO TOP COPPER UNDER THE MODULE</text>' % ((x0 + x1) / 2, flip(y0) - 1.0, SANS, DIM))
    silk = []
    for p in board.placed:
        if p.outline:
            x0, y0, x1, y1 = p.outline
            silk.append('<rect x="%.2f" y="%.2f" width="%.2f" height="%.2f"/>' % (x0, flip(y1), x1 - x0, y1 - y0))
    o.append('<g fill="none" stroke="%s" stroke-width="0.1" opacity="0.7">%s</g>' % (SILK, ''.join(silk)))
    refs = []
    for p in board.placed:
        if not p.outline or p.ref.startswith('TP'):
            continue
        x0, y0, x1, y1 = p.outline
        big = (x1 - x0) * (y1 - y0) > 20
        refs.append('<text x="%.2f" y="%.2f" font-size="%.2f">%s</text>' % (x0, flip(y1) - 0.25, 1.0 if big else 0.6, p.ref))
    o.append('<g fill="%s" font-family="%s" font-weight="700" opacity="0.9">%s</g>' % (SILK, MONO, ''.join(refs)))
    for x, y, value, size, rot, weight, anchor, spacing in board.silk_texts:
        o.append('<text x="%.2f" y="%.2f" font-family="%s" font-size="%.2f" font-weight="%d" fill="%s" text-anchor="%s" letter-spacing="%.2f" '
                 'dominant-baseline="central" transform="rotate(%d %.2f %.2f)">%s</text>' % (
                     x, flip(y), MONO, size, weight, SILK, anchor, spacing, -rot, x, flip(y), value))
    o.append('<g stroke="%s" fill="none" stroke-linecap="round" stroke-linejoin="round">%s</g>' % (SILK, ''.join(
        '<polyline points="%s" stroke-width="%.2f"/>' % (poly(pts, flip), width) for pts, width in board.silk_lines)))
    o.append('<polygon points="%s" fill="none" stroke="%s" stroke-width="0.25"/>' % (poly(board.outline, flip), EDGE))
    o.append(dimension(0, H + 5.5, W, H + 5.5, '%.1f mm' % W, flip, horizontal=True))
    o.append(dimension(-6.0, 0, -6.0, H, '%.1f mm' % H, flip, horizontal=False))
    note = 'Drawing made by pcb_plot.py from the stored route.'
    if board.holes:
        note = '%d x mounting hole %.1f mm for M3.  %s' % (len(board.holes), 2 * board.holes[0][2], note)
    o.append('<text x="0" y="%.2f" font-family="%s" font-size="1.4" fill="%s">%s</text>' % (H + 10.5, SANS, DIM, note))
    o.append('<text x="0" y="-13" font-family="%s" font-size="4.2" font-weight="800" fill="%s" letter-spacing="0.4">%s  /  LAYOUT</text>' % (SANS, INK, board.title))
    o.append('<text x="0" y="-8" font-family="%s" font-size="1.7" fill="%s">Top view. Top copper red, bottom copper blue, pads gold, vias grey, legend cream. Drawn from the stored route, not by hand.</text>' % (SANS, DIM))
    o.append('<g transform="translate(%.2f %.2f) scale(%.4f)">' % (W + 12.0, -4.0, k))
    y = 0.0
    o.append(panel(0, y, 66.0, 'STACK-UP', stack))
    y += 5.0 + 4.0 * len(stack) + 5.0
    o.append(panel(0, y, 66.0, 'ROUTE', rows))
    y += 5.0 + 4.0 * len(rows) + 5.0
    o.append(panel(0, y, 66.0, 'INNER PLANES, REBUILT BY THE CHECKER', gaps))
    y += 5.0 + 4.0 * max(1, len(gaps)) + 5.0
    o.append(title_block(0, y, 66.0, board, number))
    o.append('</g></svg>')
    return '\n'.join(o) + '\n'


def dimension(x0, y0, x1, y1, label, flip, horizontal):
    yy0, yy1 = flip(y0), flip(y1)
    out = ['<line x1="%.2f" y1="%.2f" x2="%.2f" y2="%.2f" stroke="%s" stroke-width="0.12" marker-start="url(#arrow)" marker-end="url(#arrow)"/>' % (
        x0, yy0, x1, yy1, DIM)]
    if horizontal:
        out.append('<text x="%.2f" y="%.2f" font-family="%s" font-size="1.6" fill="%s" text-anchor="middle">%s</text>' % ((x0 + x1) / 2, yy0 + 2.6, SANS, DIM, label))
    else:
        cy = (yy0 + yy1) / 2
        out.append('<text x="%.2f" y="%.2f" font-family="%s" font-size="1.6" fill="%s" text-anchor="middle" transform="rotate(-90 %.2f %.2f)">%s</text>' % (
            x0 - 1.4, cy, SANS, DIM, x0 - 1.4, cy, label))
    return ''.join(out)


def panel(x, y, w, head, rows):
    h = 5.0 + 4.0 * len(rows) + 1.0
    out = ['<rect x="%.2f" y="%.2f" width="%.2f" height="%.2f" fill="#141518" stroke="#34363b" stroke-width="0.15" rx="0.8"/>' % (x, y, w, h),
           '<text x="%.2f" y="%.2f" font-family="%s" font-size="1.6" font-weight="800" fill="%s" letter-spacing="0.3">%s</text>' % (x + 2, y + 3.4, SANS, PAD, head)]
    for i, (key, v) in enumerate(rows):
        yy = y + 7.8 + i * 4.0
        out.append('<text x="%.2f" y="%.2f" font-family="%s" font-size="1.45" fill="%s">%s</text>' % (x + 2, yy, SANS, DIM, key))
        out.append('<text x="%.2f" y="%.2f" font-family="%s" font-size="1.45" font-weight="700" fill="%s" text-anchor="end">%s</text>' % (x + w - 2, yy, MONO, INK, v))
    return ''.join(out)


def title_block(x, y, w, board, number):
    rows = [('PROJECT', 'OBELISK'), ('BOARD', board.title), ('DRAWING', number), ('REV', 'A'),
            ('DRAWN', 'lumidren'), ('DATE', board.design.date), ('STATUS', 'NOT BUILT. DO NOT ORDER YET')]
    h = 4.0 * len(rows) + 2.0
    out = ['<rect x="%.2f" y="%.2f" width="%.2f" height="%.2f" fill="none" stroke="%s" stroke-width="0.2"/>' % (x, y, w, h, DIM)]
    for i, (key, v) in enumerate(rows):
        yy = y + 1.0 + i * 4.0
        if i:
            out.append('<line x1="%.2f" y1="%.2f" x2="%.2f" y2="%.2f" stroke="#34363b" stroke-width="0.1"/>' % (x, yy, x + w, yy))
        out.append('<text x="%.2f" y="%.2f" font-family="%s" font-size="1.2" fill="%s" letter-spacing="0.2">%s</text>' % (x + 2, yy + 2.6, SANS, DIM, key))
        out.append('<text x="%.2f" y="%.2f" font-family="%s" font-size="%.2f" font-weight="800" fill="%s">%s</text>' % (
            x + 17, yy + 2.7, MONO, 1.2 if key == 'STATUS' else 1.5, WARN if key == 'STATUS' else INK, v))
    return ''.join(out)


def main(names=None):
    import boards
    import pcb_check
    import pcb_route as R
    os.makedirs(OUT, exist_ok=True)
    for i, name in enumerate(names or list(boards.ORDER)):
        board = boards.build(name)
        route = R.load(board)
        found = pcb_check.check(board, route)
        path = os.path.join(OUT, '%s-layout.svg' % name)
        with open(path, 'w', encoding='utf-8', newline='\n') as handle:
            handle.write(plot(board, route, found, 'KO-%s-PCB-01' % name.upper()))
        print('%-22s %7.0f kB' % (os.path.basename(path), os.path.getsize(path) / 1024.0))


if __name__ == '__main__':
    main(sys.argv[1:] or None)
