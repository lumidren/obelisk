# -*- coding: utf-8 -*-
"""Quick placement preview: python preview.py <board> <out.png>. A working aid, not a deliverable."""
import os, subprocess, sys, tempfile
sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import boards, pcb_model as M
from browser import CHROME, SWITCHES
COL = ['#1d2733', '#5b3a1a', '#1f4d3a', '#4a2456', '#254a66', '#5c2b2b', '#3d4a1f']
def svg(board, route=None, scale=10):
    W, H = board.width, board.height
    f = lambda y: H - y
    o = ['<svg xmlns="http://www.w3.org/2000/svg" viewBox="-12 -12 %g %g" width="%d" height="%d">' % (W + 24, H + 24, (W + 24) * scale, (H + 24) * scale),
         '<rect x="-12" y="-12" width="%g" height="%g" fill="#0b0d10"/>' % (W + 24, H + 24)]
    Wc, Hc, zone, base = board.zone()
    G = M.G
    # zones as runs
    for j in range(Hc):
        i = 0
        while i < Wc:
            v = zone[j * Wc + i]; s = i
            while i < Wc and zone[j * Wc + i] == v: i += 1
            col = '#000000' if v == 255 else COL[v % len(COL)]
            o.append('<rect x="%.2f" y="%.2f" width="%.2f" height="%.2f" fill="%s"/>' % ((s - 0.5) * G, f((j + 0.5) * G), (i - s) * G, G, col))
    o.append('<polygon points="%s" fill="none" stroke="#e7c84a" stroke-width="0.2"/>' % ' '.join('%.2f,%.2f' % (x, f(y)) for x, y in board.outline))
    for k in board.keepouts_top:
        o.append('<rect x="%.2f" y="%.2f" width="%.2f" height="%.2f" fill="none" stroke="#888" stroke-dasharray="0.6 0.4" stroke-width="0.1"/>' % (k[0], f(k[3]), k[2] - k[0], k[3] - k[1]))
    if route:
        for net, layers in route.pours.items():
            for layer, rects in layers.items():
                for x0, y0, x1, y1 in rects:
                    o.append('<rect x="%.2f" y="%.2f" width="%.2f" height="%.2f" fill="%s" opacity="0.25"/>' % (x0, f(y1), x1 - x0, y1 - y0, '#e0483f' if int(layer) == 0 else '#3f86d6'))
        for layer, pts, width, net in route.tracks:
            o.append('<polyline points="%s" fill="none" stroke="%s" stroke-width="%.2f" stroke-linecap="round" stroke-linejoin="round" opacity="0.9"/>' % (
                ' '.join('%.2f,%.2f' % (x, f(y)) for x, y in pts), '#ff5a4d' if layer == 0 else '#4d9bff', width))
        for x, y, net in route.vias:
            o.append('<circle cx="%.2f" cy="%.2f" r="0.3" fill="#e8e8e8"/>' % (x, f(y)))
    for p in board.placed:
        x0, y0, x1, y1 = p.bbox
        o.append('<rect x="%.2f" y="%.2f" width="%.2f" height="%.2f" fill="#ffffff" fill-opacity="0.07" stroke="#9fb3c8" stroke-width="0.08"/>' % (x0, f(y1), x1 - x0, y1 - y0))
        for pad in p.pads:
            o.append('<polygon points="%s" fill="%s"/>' % (' '.join('%.2f,%.2f' % (x, f(y)) for x, y in pad.poly), '#d9a93a' if pad.net else '#777'))
        o.append('<text x="%.2f" y="%.2f" font-size="%.2f" fill="#e5ecf4" font-family="Consolas" text-anchor="middle">%s</text>' % (
            (x0 + x1) / 2, f((y0 + y1) / 2) + 0.4, 1.3 if (x1 - x0) * (y1 - y0) > 30 else 0.8, p.ref))
    for hx, hy, r in board.holes:
        o.append('<circle cx="%.2f" cy="%.2f" r="%.2f" fill="#000" stroke="#e7c84a" stroke-width="0.2"/>' % (hx, f(hy), r))
    for x, y, value, size, rot, weight, anchor, spacing in board.silk_texts:
        o.append('<text transform="translate(%.2f %.2f) rotate(%d)" font-size="%.2f" font-weight="%d" fill="#fff" font-family="Consolas" text-anchor="%s" dominant-baseline="central">%s</text>' % (x, f(y), -rot, size, weight, anchor, value))
    for pts, width in board.silk_lines:
        o.append('<polyline points="%s" fill="none" stroke="#fff" stroke-width="%.2f"/>' % (' '.join('%.2f,%.2f' % (x, f(y)) for x, y in pts), width))
    o.append('</svg>')
    return '\n'.join(o), int((W + 24) * scale), int((H + 24) * scale)
def shot(text, w, h, out):
    work = os.path.join(tempfile.gettempdir(), 'obelisk-preview'); os.makedirs(work, exist_ok=True)
    p = os.path.join(work, 'p.svg'); open(p, 'w', encoding='utf-8').write(text)
    subprocess.run([CHROME] + SWITCHES + ['--hide-scrollbars', '--force-device-scale-factor=1', '--user-data-dir=' + os.path.join(work, 'chrome'),
                    '--window-size=%d,%d' % (w, h), '--screenshot=' + out, 'file:///' + p.replace('\\', '/').lstrip('/')], check=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=120)
if __name__ == '__main__':
    name, out = sys.argv[1], sys.argv[2]
    b = boards.build(name)
    route = None
    if len(sys.argv) > 3:
        import pcb_route as R
        route = R.load(b)
    t, w, h = svg(b, route)
    shot(t, w, h, out)
    print(out)
