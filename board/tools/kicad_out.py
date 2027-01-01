# -*- coding: utf-8 -*-
"""Writes the routed board as a KiCad PCB, its footprint library and its rules.

The file is a faithful dump of what the layout tools hold: every footprint with
its pads and nets, every track and via of the stored route, the ground zones on
the outer layers, the ground plane on In1 and the 3.3 V plane on In2 (KiCad
fills the zones), and the legend on both sides. The two isolated circuits have
zones of their own, and the rules ask for 3 mm between circuits.

The files are in the KiCad 7 text format. They are read back here by an
independent parser; kicad_check.py opens them with KiCad itself.
"""
import json
import math
import os
import uuid

import kit
import pcb_model as M

NAMESPACE = uuid.UUID('6b6e6f63-6b6f-6666-8000-0000000000c4')
OX, OY = 40.0, 40.0


def uid(*parts):
    return str(uuid.uuid5(NAMESPACE, '|'.join(str(p) for p in parts)))


def num(v):
    text = ('%.4f' % v).rstrip('0').rstrip('.')
    return '0' if text in ('', '-0') else text


def q(text):
    return '"%s"' % str(text).replace('\\', '\\\\').replace('"', '\\"')


class Out(object):
    def __init__(self, board):
        self.b = board
        self.H = board.height
        self.lines = []

    def xy(self, x, y):
        return '%s %s' % (num(OX + x), num(OY + self.H - y))

    def add(self, text):
        self.lines.append(text)


def pad_shape(pad):
    xs, ys = [p[0] for p in pad.poly], [p[1] for p in pad.poly]
    w, h = max(xs) - min(xs), max(ys) - min(ys)
    if len(pad.poly) == 4 or pad.slot:
        return 'rect', w, h
    return 'circle', max(w, h), max(w, h)           # the model draws a circle as a polygon


def footprint_name(part):
    return part.footprint


def pad_net(part, pin):
    """The net of a pad, under the name KiCad gives a pin that is left open."""
    name = part.nets.get(pin)
    if name != M.NC:
        return name
    return 'unconnected-(%s-%s-Pad%s)' % (part.ref, part.symbol.pin(pin).name, pin)


def silk_outline(pkg, gap=0.2):
    """The outline of a part in legend, broken where it would print on a pad."""
    x0, y0, x1, y1 = pkg.outline
    boxes = []
    for pad in pkg.pads:
        xs, ys = [p[0] for p in pad.poly], [p[1] for p in pad.poly]
        boxes.append((min(xs) - gap, min(ys) - gap, max(xs) + gap, max(ys) + gap))
    out = []
    for xa, ya, xb, yb in ((x0, y0, x1, y0), (x0, y1, x1, y1), (x0, y0, x0, y1), (x1, y0, x1, y1)):
        flat_ = ya == yb
        free = [(xa, xb)] if flat_ else [(ya, yb)]
        for bx0, by0, bx1, by1 in boxes:
            if (by0 < ya < by1) if flat_ else (bx0 < xa < bx1):
                lo, hi = (bx0, bx1) if flat_ else (by0, by1)
                free = [piece for a, b in free for piece in ((a, min(b, lo)), (max(a, hi), b)) if piece[1] - piece[0] > 0]
        out += [(a, ya, b, ya) if flat_ else (xa, a, xa, b) for a, b in free if b - a >= 0.3]
    return out


def footprint_body(placed, nets, key, rot, with_nets=True):
    """The lines inside a footprint: outline, courtyard and pads, in footprint coordinates (y down)."""
    out = []
    pkg = placed.pkg
    x0, y0, x1, y1 = M.pkg_extent(pkg)
    out.append('    (fp_rect (start %s %s) (end %s %s) (stroke (width 0.05) (type solid)) (fill none) (layer "F.CrtYd") (tstamp %s))' % (
        num(x0 - 0.25), num(-y1 - 0.25), num(x1 + 0.25), num(-y0 + 0.25), uid(key, 'crtyd')))
    if pkg.outline:
        for i, (xa, ya, xb, yb) in enumerate(silk_outline(pkg)):
            out.append('    (fp_line (start %s %s) (end %s %s) (stroke (width 0.12) (type solid)) (layer "F.SilkS") (tstamp %s))' % (
                num(xa), num(-ya), num(xb), num(-yb), uid(key, 'silk', i)))
    if pkg.pin1:
        out.append('    (fp_circle (center %s %s) (end %s %s) (stroke (width 0.12) (type solid)) (fill solid) (layer "F.SilkS") (tstamp %s))' % (
            num(pkg.pin1[0]), num(-pkg.pin1[1]), num(pkg.pin1[0] + 0.2), num(-pkg.pin1[1]), uid(key, 'pin1')))
    for i, pad in enumerate(pkg.pads):
        shape, w, h = pad_shape(pad)
        cx, cy = pad.center
        at = '(at %s %s%s)' % (num(cx), num(-cy), (' %d' % rot) if rot else '')
        if pad.th:
            kind = 'np_thru_hole' if pad.pin.startswith('NP') else 'thru_hole'         # NP1, NP2: a bare locating hole
            shape = 'oval' if pad.slot else shape
            head = '(pad %s %s %s %s (size %s %s) (drill %s) (layers "*.Cu" "*.Mask")' % (q('' if kind[0] == 'n' else pad.pin), kind, shape, at, num(w), num(h), ('oval %s %s' % (num(pad.hole()[0]), num(pad.hole()[1]))) if pad.slot else num(pad.drill or 0.8))
        elif placed.part is not None and placed.part.footprint.endswith('TestPad_D1.5'):
            head = '(pad %s smd %s %s (size %s %s) (layers "F.Cu" "F.Mask")' % (q(pad.pin), shape, at, num(w), num(h))
        else:
            head = '(pad %s smd %s %s (size %s %s) (layers "F.Cu" "F.Paste" "F.Mask")' % (q(pad.pin), shape, at, num(w), num(h))
        net = ''
        if with_nets and placed.part is not None:
            name = pad_net(placed.part, pad.pin)
            if name:
                net = ' (net %d %s)' % (nets[name], q(name))
        out.append('    %s%s (tstamp %s))' % (head, net, uid(key, 'pad', i)))
    return out


def circuit_outline(board, d):
    """The outline of a circuit's area on the board: the edge of its grid cells, walked once round."""
    W, H, zone, _base = board.zone()
    inside = lambda i, j: 0 <= i < W and 0 <= j < H and zone[j * W + i] == d  # noqa: E731
    edges = {}
    for j in range(H):
        for i in range(W):
            if inside(i, j):
                for (di, dj), a, b in (((0, -1), (i, j), (i + 1, j)), ((1, 0), (i + 1, j), (i + 1, j + 1)), ((0, 1), (i + 1, j + 1), (i, j + 1)), ((-1, 0), (i, j + 1), (i, j))):
                    if not inside(i + di, j + dj):
                        assert a not in edges, 'the area of a circuit touches itself at a corner'
                        edges[a] = b
    start = at = min(edges)
    walk = []
    while True:
        walk.append(at)
        at = edges.pop(at)
        if at == start:
            break
    assert not edges, 'the area of a circuit is in two pieces'
    n = len(walk)
    corner = [p for k, p in enumerate(walk) if (p[0] - walk[k - 1][0]) * (walk[(k + 1) % n][1] - p[1]) != (p[1] - walk[k - 1][1]) * (walk[(k + 1) % n][0] - p[0])]
    # Cell k covers k - 0.5 to k + 0.5 pitches; at the rim of the board the zone ends with the board.
    clip = lambda v, top: min(max((v - 0.5) * M.G, 0.0), top)  # noqa: E731
    return [(clip(i, board.width), clip(j, board.height)) for i, j in corner]


def write_pcb(board, route, path):
    d = board.design
    o = Out(board)
    names = sorted(set(n for p in board.placed for pad in p.pkg.pads for n in [pad_net(p.part, pad.pin)] if n))
    nets = dict((name, i + 1) for i, name in enumerate(names))
    o.add('(kicad_pcb (version 20221018) (generator obelisk_tools)')
    o.add('  (general (thickness 1.6))')
    o.add('  (paper "A4")')
    o.add('  (title_block (title %s) (date %s) (rev %s) (company "lumidren") (comment 1 %s))' % (q(d.title), q(d.date), q(d.revision), q(d.comment)))
    o.add('  (layers')
    for index, name, kind, user in ((0, 'F.Cu', 'signal', None), (1, 'In1.Cu', 'power', None), (2, 'In2.Cu', 'power', None), (31, 'B.Cu', 'signal', None), (34, 'B.Paste', 'user', None), (35, 'F.Paste', 'user', None),
                                    (36, 'B.SilkS', 'user', 'B.Silkscreen'), (37, 'F.SilkS', 'user', 'F.Silkscreen'), (38, 'B.Mask', 'user', None),
                                    (39, 'F.Mask', 'user', None), (40, 'Dwgs.User', 'user', 'User.Drawings'), (44, 'Edge.Cuts', 'user', None),
                                    (46, 'B.CrtYd', 'user', 'B.Courtyard'), (47, 'F.CrtYd', 'user', 'F.Courtyard'), (48, 'B.Fab', 'user', None),
                                    (49, 'F.Fab', 'user', None)):
        o.add('    (%d %s %s%s)' % (index, q(name), kind, (' ' + q(user)) if user else ''))
    o.add('  )')
    o.add('  (setup (pad_to_mask_clearance 0.05))')
    o.add('  (net 0 "")')
    for name in names:
        o.add('  (net %d %s)' % (nets[name], q(name)))
    # ---- footprints
    for p in board.placed:
        key = (board.name, p.ref)
        attr = 'through_hole' if any(pad.th for pad in p.pkg.pads) else 'smd'
        if p.ref.startswith('TP'):
            attr += ' exclude_from_bom'
        o.add('  (footprint %s (layer "F.Cu") (tstamp %s) (at %s%s) (attr %s)' % (
            q(p.part.footprint), uid(key, 'fp'), o.xy(p.cx, p.cy), (' %d' % p.rot) if p.rot else '', attr))
        o.add('    (fp_text reference %s (at 0 0%s) (layer "F.Fab") (effects (font (size 0.8 0.8) (thickness 0.12))) (tstamp %s))' % (
            q(p.ref), (' %d' % p.rot) if p.rot else '', uid(key, 'ref')))
        o.add('    (fp_text value %s (at 0 1.2%s) (layer "F.Fab") hide (effects (font (size 0.8 0.8) (thickness 0.12))) (tstamp %s))' % (
            q(p.part.value), (' %d' % p.rot) if p.rot else '', uid(key, 'val')))
        o.lines += footprint_body(p, nets, key, p.rot)
        o.add('  )')
    for i, (hx, hy, r) in enumerate(board.holes):
        o.add('  (footprint "obelisk:MountingHole_M3" (layer "F.Cu") (tstamp %s) (at %s) (attr board_only exclude_from_pos_files exclude_from_bom)' % (uid(board.name, 'hole', i), o.xy(hx, hy)))
        o.add('    (fp_text reference "H%d" (at 0 -3) (layer "F.Fab") (effects (font (size 0.8 0.8) (thickness 0.12))) (tstamp %s))' % (i + 1, uid(board.name, 'hole', i, 'ref')))
        o.add('    (fp_text value "M3" (at 0 3) (layer "F.Fab") hide (effects (font (size 0.8 0.8) (thickness 0.12))) (tstamp %s))' % uid(board.name, 'hole', i, 'val'))
        o.add('    (pad "" np_thru_hole circle (at 0 0) (size %s %s) (drill %s) (layers "*.Cu" "*.Mask") (tstamp %s))' % (num(2 * r), num(2 * r), num(2 * r), uid(board.name, 'hole', i, 'pad')))
        o.add('  )')
    for i, (fx, fy) in enumerate(board.fiducials):
        o.add('  (footprint "obelisk:Fiducial_1mm" (layer "F.Cu") (tstamp %s) (at %s) (attr smd board_only exclude_from_bom)' % (uid(board.name, 'fid', i), o.xy(fx, fy)))
        o.add('    (fp_text reference "FID%d" (at 0 -2) (layer "F.Fab") (effects (font (size 0.8 0.8) (thickness 0.12))) (tstamp %s))' % (i + 1, uid(board.name, 'fid', i, 'ref')))
        o.add('    (fp_text value "Fiducial" (at 0 2) (layer "F.Fab") hide (effects (font (size 0.8 0.8) (thickness 0.12))) (tstamp %s))' % uid(board.name, 'fid', i, 'val'))
        o.add('    (pad "" smd circle (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask") (solder_mask_margin 0.5) (clearance 0.7) (tstamp %s))' % uid(board.name, 'fid', i, 'pad'))
        o.add('  )')
    # ---- outline
    n = len(board.outline)
    for i in range(n):
        a, b = board.outline[i], board.outline[(i + 1) % n]
        o.add('  (gr_line (start %s) (end %s) (stroke (width 0.05) (type default)) (layer "Edge.Cuts") (tstamp %s))' % (o.xy(*a), o.xy(*b), uid(board.name, 'edge', i)))
    # ---- legend, both sides
    for i, (x, y, value, size, rot, weight, anchor, spacing) in enumerate(board.silk_texts):
        just = {'start': ' (justify left)', 'end': ' (justify right)', 'middle': ''}[anchor]
        o.add('  (gr_text %s (at %s%s) (layer "F.SilkS") (tstamp %s) (effects (font (size %s %s) (thickness %s))%s))' % (
            q(value), o.xy(x, y), (' %d' % rot) if rot else '', uid(board.name, 'silk', i), num(size * 0.9), num(size * 0.9), num(max(0.12, size * 0.16)), just))
    for i, (x, y, value, size, rot, weight, anchor, spacing) in enumerate(board.silk_back):
        o.add('  (gr_text %s (at %s) (layer "B.SilkS") (tstamp %s) (effects (font (size %s %s) (thickness %s)) (justify mirror)))' % (
            q(value), o.xy(x, y), uid(board.name, 'back', i), num(size * 0.9), num(size * 0.9), num(max(0.12, size * 0.16))))
    for i, (pts, width) in enumerate(board.silk_lines):
        for k, (a, b) in enumerate(zip(pts, pts[1:])):
            o.add('  (gr_line (start %s) (end %s) (stroke (width %s) (type solid)) (layer "F.SilkS") (tstamp %s))' % (o.xy(*a), o.xy(*b), num(width), uid(board.name, 'legend', i, k)))
    # ---- copper
    for i, (layer, pts, width, net) in enumerate(route.tracks):
        for k, (a, b) in enumerate(zip(pts, pts[1:])):
            o.add('  (segment (start %s) (end %s) (width %s) (layer "%s") (net %d) (tstamp %s))' % (
                o.xy(*a), o.xy(*b), num(width), 'F.Cu' if layer == 0 else 'B.Cu', nets[net], uid(board.name, 'seg', i, k)))
    for i, (x, y, net) in enumerate(route.vias):
        o.add('  (via (at %s) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net %d) (tstamp %s))' % (o.xy(x, y), nets[net], uid(board.name, 'via', i)))
    # ---- zones: ground on both outer layers and on In1, the board's supply plane on In2
    zones = [('GND', 'F.Cu', 0), ('GND', 'B.Cu', 0), ('GND', 'In1.Cu', 0), (board.planes[1], 'In2.Cu', 0)]
    for d in range(1, len(board.domain_names)):
        zones += [(board.ground(d), 'F.Cu', d), (board.ground(d), 'B.Cu', d)]
    shape = dict((d, circuit_outline(board, d)) for d in range(len(board.domain_names)))
    for index, (net, layer, d) in enumerate(zones):
        o.add('  (zone (net %d) (net_name %s) (layer "%s") (tstamp %s) (name %s) (hatch edge 0.5)' % (
            nets[net], q(net), layer, uid(board.name, 'zone', index, layer), q('%s %s' % (net, layer))))
        o.add('    (connect_pads %s(clearance 0.4)) (min_thickness 0.2) (filled_areas_thickness no)' % ('' if layer.startswith('In') else 'yes '))
        o.add('    (fill (thermal_gap 0.3) (thermal_bridge_width 0.3))')
        o.add('    (polygon (pts %s))' % ' '.join('(xy %s)' % o.xy(x, y) for x, y in shape[d]))
        o.add('  )')
    def rule_area(tag, i, layers, rect, tracks):
        x0, y0, x1, y1 = rect
        o.add('  (zone (net 0) (net_name "") (layers %s) (tstamp %s) (name %s) (hatch edge 0.5)' % (layers, uid(board.name, tag, i), q(tag)))
        o.add('    (connect_pads (clearance 0)) (min_thickness 0.25) (filled_areas_thickness no)')
        o.add('    (keepout (tracks %s) (vias %s) (pads allowed) (copperpour not_allowed) (footprints allowed))' % (tracks, tracks))
        o.add('    (fill (thermal_gap 0.5) (thermal_bridge_width 0.5))')
        o.add('    (polygon (pts (xy %s) (xy %s) (xy %s) (xy %s)))' % (o.xy(x0, y0), o.xy(x1, y0), o.xy(x1, y1), o.xy(x0, y1)))
        o.add('  )')
    for i, rect in enumerate(board.keepouts_top):
        rule_area('KEEP_TOP_FREE', i, '"F.Cu"', rect, 'not_allowed')
    o.add(')')
    text = '\n'.join(o.lines) + '\n'
    with open(path, 'w', encoding='utf-8', newline='\n') as handle:
        handle.write(text)
    return text, nets


def read_back(text, board, route):
    """Parses the written file with kit's independent reader and compares it with the layout."""
    problems = []
    if not kit.balanced(text):
        return ['unbalanced brackets in the board file']
    top = kit.parse_sexpr(text)[0]
    fps = kit.children(top, 'footprint')
    by_ref = {}
    for fp in fps:
        ref = None
        for t in kit.children(fp, 'fp_text'):
            if t[1] == 'reference':
                ref = str(t[2])
        by_ref[ref] = fp
    for p in board.placed:
        fp = by_ref.get(p.ref)
        if fp is None:
            problems.append('%s is missing from the board file' % p.ref)
            continue
        pads = kit.children(fp, 'pad')
        if len(pads) != len(p.pkg.pads):
            problems.append('%s has %d pads in the file, %d in the layout' % (p.ref, len(pads), len(p.pkg.pads)))
        for pad in pads:
            net = kit.child(pad, 'net')
            want = pad_net(p.part, str(pad[1]))
            have = str(net[2]) if net else None
            if have != want:
                problems.append('%s pad %s is on %s in the file, %s in the design' % (p.ref, pad[1], have, want))
    segments = sum(len(pts) - 1 for _l, pts, _w, _n in route.tracks)
    if len(kit.children(top, 'segment')) != segments:
        problems.append('segments: %d in the file, %d in the route' % (len(kit.children(top, 'segment')), segments))
    if len(kit.children(top, 'via')) != len(route.vias):
        problems.append('vias: %d in the file, %d in the route' % (len(kit.children(top, 'via')), len(route.vias)))
    return problems


def write_library(boards_, folder):
    """One .kicad_mod per footprint, from the same pad geometry the boards use."""
    os.makedirs(folder, exist_ok=True)
    seen = {}
    for board in boards_:
        for p in board.placed:
            name = p.part.footprint.split(':')[1]
            if name not in seen:
                seen[name] = p
    for name, p in sorted(seen.items()):
        attr = 'through_hole' if any(pad.th for pad in p.pkg.pads) else 'smd'
        if p.ref.startswith('TP'):
            attr += ' exclude_from_bom'
        lines = ['(footprint %s (version 20221018) (generator obelisk_tools) (layer "F.Cu") (attr %s)' % (q(name), attr),
                 '    (fp_text reference "REF**" (at 0 0) (layer "F.Fab") (effects (font (size 0.8 0.8) (thickness 0.12))) (tstamp %s))' % uid('lib', name, 'ref'),
                 '    (fp_text value %s (at 0 1.2) (layer "F.Fab") hide (effects (font (size 0.8 0.8) (thickness 0.12))) (tstamp %s))' % (q(name), uid('lib', name, 'val'))]
        lines += footprint_body(p, {}, ('lib', name), 0, with_nets=False)
        lines.append(')')
        with open(os.path.join(folder, name + '.kicad_mod'), 'w', encoding='utf-8', newline='\n') as handle:
            handle.write('\n'.join(lines) + '\n')
    hole = boards_[0].holes[0][2]
    for name, attr, pad in (('MountingHole_M3', 'exclude_from_pos_files exclude_from_bom',
                             '(pad "" np_thru_hole circle (at 0 0) (size %s %s) (drill %s) (layers "*.Cu" "*.Mask"))' % (num(2 * hole), num(2 * hole), num(2 * hole))),
                            ('Fiducial_1mm', 'smd exclude_from_bom', '(pad "" smd circle (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask") (solder_mask_margin 0.5) (clearance 0.7))')):
        with open(os.path.join(folder, name + '.kicad_mod'), 'w', encoding='utf-8', newline='\n') as handle:
            handle.write('(footprint %s (version 20221018) (generator obelisk_tools) (layer "F.Cu") (attr board_only %s)\n    %s\n)\n' % (q(name), attr, pad))
    return sorted(seen)


def write_project(board, folder, name):
    classes = [{'name': 'Default', 'clearance': 0.2, 'track_width': 0.2, 'via_diameter': 0.6, 'via_drill': 0.3,
                'bus_width': 12, 'diff_pair_gap': 0.25, 'diff_pair_via_gap': 0.25, 'diff_pair_width': 0.2, 'line_style': 0,
                'microvia_diameter': 0.3, 'microvia_drill': 0.1, 'pcb_color': 'rgba(0, 0, 0, 0.000)', 'schematic_color': 'rgba(0, 0, 0, 0.000)', 'wire_width': 6}]
    for circuit in board.domain_names[1:]:
        classes.append(dict(classes[0], name=circuit))
    patterns = [{'netclass': board.domain_names[d], 'pattern': net} for net, d in sorted(board.net_domain.items())]
    for p in board.placed:                          # an open pin belongs to the circuit it stands in
        for pad in p.pads:
            d = board.zone_at(*pad.center)
            if p.part.nets.get(pad.pin) == M.NC and 0 < d < len(board.domain_names):
                patterns.append({'netclass': board.domain_names[d], 'pattern': pad_net(p.part, pad.pin)})
    project = {
        'board': {'design_settings': {'rules': {'min_clearance': 0.15, 'min_copper_edge_clearance': 0.3, 'min_hole_clearance': 0.25,
                                                'min_hole_to_hole': 0.25, 'min_through_hole_diameter': 0.3, 'min_track_width': 0.2,
                                                'min_via_annular_width': 0.13, 'min_via_diameter': 0.6}}},
        'meta': {'filename': name + '.kicad_pro', 'version': 1},
        'net_settings': {'classes': classes, 'meta': {'version': 3}, 'netclass_patterns': patterns},
    }
    with open(os.path.join(folder, name + '.kicad_pro'), 'w', encoding='utf-8', newline='\n') as handle:
        json.dump(project, handle, indent=2, sort_keys=True)
        handle.write('\n')
    dru = ['(version 1)', '',
           '# The same limits the layout tools worked to.',
           '(rule "copper to copper"', '  (constraint clearance (min 0.15mm)))', '',
           '(rule "copper to board edge"', '  (constraint edge_clearance (min 0.3mm)))', '',
           '# The isolated circuits. An optocoupler, the relay and the transceiver reach across.']
    for circuit in board.domain_names[1:]:
        dru += ['(rule "%s to the rest"' % circuit, '  (condition "A.NetClass == \'%s\' && B.NetClass != \'%s\'")' % (circuit, circuit),
                '  (constraint clearance (min 3mm)))', '']
    with open(os.path.join(folder, name + '.kicad_dru'), 'w', encoding='utf-8', newline='\n') as handle:
        handle.write('\n'.join(dru))
    with open(os.path.join(folder, 'fp-lib-table'), 'w', encoding='utf-8', newline='\n') as handle:
        handle.write('(fp_lib_table\n  (lib (name "obelisk")(type "KiCad")(uri "${KIPRJMOD}/obelisk.pretty")(options "")(descr "Footprints generated by board/tools/build.py"))\n)\n')
    with open(os.path.join(folder, 'sym-lib-table'), 'w', encoding='utf-8', newline='\n') as handle:
        handle.write('(sym_lib_table\n  (lib (name "obelisk")(type "KiCad")(uri "${KIPRJMOD}/obelisk.kicad_sym")(options "")(descr "Symbols generated by board/tools/build.py"))\n)\n')


def placement_csv(board, path):
    """Pick-and-place file: centre of the pads of every fitted surface-mount part."""
    rows = ['Designator,Value,Footprint,Mid X (mm),Mid Y (mm),Rotation (deg),Layer']
    for p in sorted(board.placed, key=lambda p: (p.ref.rstrip('0123456789'), int(''.join(c for c in p.ref if c.isdigit()) or 0))):
        if p.ref.startswith('TP') or any(pad.th for pad in p.pkg.pads):
            continue
        x0, y0, x1, y1 = p.pad_box
        rows.append('%s,%s,%s,%.3f,%.3f,%d,Top' % (p.ref, p.part.value.replace(',', ' '), p.part.footprint.split(':')[1], (x0 + x1) / 2.0, (y0 + y1) / 2.0, p.rot))
    with open(path, 'w', encoding='utf-8', newline='\n') as handle:
        handle.write('\n'.join(rows) + '\n')
    return len(rows) - 1
