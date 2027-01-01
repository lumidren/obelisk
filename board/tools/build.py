# -*- coding: utf-8 -*-
"""Builds everything that is made from the board's one source, design.py.

    python3 board/tools/build.py            KiCad files, lists, pin map, constraint file, report, drawing
    python3 board/tools/build.py --check    the same into a scratch folder; fails if the repository differs

It never routes. The copper comes from board/layout/obelisk-1.route.json
(pcb_route.py) and is refused if it belongs to another placement. Exit code 1
when any check fails.
"""
import csv
import filecmp
import json
import os
import sys
import tempfile

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import boards  # noqa: E402
import kicad_out  # noqa: E402
import kit  # noqa: E402
import parts  # noqa: E402
import pcb_check  # noqa: E402
import pcb_plot  # noqa: E402
import pcb_route as R  # noqa: E402
import silk_check  # noqa: E402

BOARD = os.path.dirname(HERE)
ROOT = os.path.dirname(BOARD)
NAME = 'obelisk-1'
CLOCK_BALL = 'U22'                      # 50 MHz oscillator of the module: its schematic, and the maker's own LED example


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, 'w', encoding='utf-8', newline='\n') as handle:
        handle.write(text)


def bom(d, board, path):
    groups = {}
    for p in d.parts:
        if p.key != 'TP':
            groups.setdefault((p.key, p.mpn, p.value if p.key in ('R0805', 'R1206') else ''), []).append(p)
    with open(path, 'w', encoding='utf-8', newline='') as handle:
        w = csv.writer(handle, lineterminator='\n')
        w.writerow(['References', 'Quantity', 'Description', 'Value', 'Part number', 'Footprint', 'Checked', 'What was checked, what is open', 'Datasheet'])
        for (key, mpn, value), items in groups.items():
            c = parts.CATALOGUE[key]
            w.writerow([' '.join(p.ref for p in items), len(items), c['desc'], value, mpn, c['fp'].split(':')[1], c['status'], c['note'], c['ds']])
        for item, n, desc, link in parts.EXTRAS:
            w.writerow(['', n, '%s: %s' % (item, desc.format(w=board.width, h=board.height)), '', '', '', '', 'not on the schematic', link])
    return groups


def pin_map(board, route):
    """For every port of the chip that leaves it: module pin, FPGA ball, net, and the copper of that net."""
    d, out = board.design, []
    for port, (header, n, ball, net) in d.pinmap.items():
        out.append({'port': port, 'header': header, 'pin': n, 'part': d.roles['J_' + header], 'ball': ball, 'net': net})
    return out


def chain(board, start):
    """The nets a level passes on its way out, from a module pin to a terminal: through resistors, then
    across an optocoupler or the relay drive. Each step names the part it goes through."""
    d = board.design
    follow = {'R0805': [(1, 2), (2, 1)], 'R1206': [(1, 2), (2, 1)], 'OPTO': [(1, 3)], 'NPN': [(1, 3)]}
    steps, net = [], start
    while True:
        nxt = None
        for p in d.parts:
            if p.ref in [s[1] for s in steps]:
                continue
            for a, b in follow.get(p.key, []):
                if p.nets.get(str(a)) == net and p.nets.get(str(b)) not in (None, kit.NC, 'GND', 'GND_FIELD', '+3V3'):
                    nxt = (net, p.ref, str(a), str(b), p.nets[str(b)])
        if not nxt:
            break
        steps.append(nxt)
        net = nxt[4]
    end = [(p.ref, pin) for p in d.parts for pin, n in p.nets.items() if n == net and p.key.startswith('TB')]
    return steps, net, end


def scope(board, route):
    """What the microscope shows: outline, pads, tracks and vias, and the way of each output through the board."""
    d = board.design
    r2 = lambda v: round(v, 2)  # noqa: E731
    used = set()
    ways = []
    for i in range(6):
        port = 'out_pins[%d]' % i
        header, n, ball, net = d.pinmap[port]
        steps, last, end = chain(board, net)
        nets = [net] + [s[4] for s in steps]
        used.update(nets)
        ways.append({'bit': i, 'port': port, 'ball': ball, 'header': header, 'pin': n, 'part': d.roles['J_' + header], 'nets': nets,
                     'through': [{'part': s[1], 'in': s[2], 'out': s[3], 'value': next(p.value for p in d.parts if p.ref == s[1])} for s in steps],
                     'terminal': {'part': end[0][0], 'pin': end[0][1], 'title': d.connectors[end[0][0]][0], 'label': d.connectors[end[0][0]][1][int(end[0][1]) - 1]}})
    pads = []
    for p in board.placed:
        for pad in p.pads:
            xs, ys = [q[0] for q in pad.poly], [q[1] for q in pad.poly]
            pads.append([p.ref, pad.pin, pad.net or '', r2(min(xs)), r2(min(ys)), r2(max(xs) - min(xs)), r2(max(ys) - min(ys)), 1 if pad.th else 0])
    bodies = [[p.ref, p.part.value, r2(p.outline[0]), r2(p.outline[1]), r2(p.outline[2] - p.outline[0]), r2(p.outline[3] - p.outline[1])] for p in board.placed if p.outline]
    return {'board': board.title, 'width': board.width, 'height': board.height, 'layout': route.placement, 'ways': ways,
            'circuits': [[name] + list(rect) for name, rect in board.paint], 'module': [r2(v) for v in board.module_box],
            'tracks': [[layer, r2(width), net, [[r2(x), r2(y)] for x, y in pts]] for layer, pts, width, net in route.tracks],
            'vias': [[r2(x), r2(y), net] for x, y, net in route.vias], 'pads': pads, 'bodies': bodies}


def constraints(board):
    o = ['# Pins of the OBELISK-1 board for the XC7A100T-1FGG676C on its module.', '# Written by board/tools/build.py from the netlist. Yosys and nextpnr have read it, Vivado has not.', '',
         'set_property -dict { PACKAGE_PIN %s IOSTANDARD LVCMOS33 } [get_ports clk50]' % CLOCK_BALL, 'create_clock -period 20.000 [get_ports clk50]', '']
    for port, (_header, _n, ball, net) in board.design.pinmap.items():
        o.append('set_property -dict { PACKAGE_PIN %-4s IOSTANDARD LVCMOS33 } [get_ports {%s}]   ;# %s' % (ball, port, net))
    o += ['', '# After loading, pins without a function are pulled down. While the chip loads, a pin of its own, PUDC_B, decides', '# about pull-ups, and the module leaves it open. The board counts on neither: no heartbeat, no relay, no load.', 'set_property BITSTREAM.CONFIG.UNUSEDPIN PULLDOWN [current_design]', '']
    return '\n'.join(o)


def main():
    check = '--check' in sys.argv
    work = tempfile.mkdtemp(prefix='obelisk-board-') if check else None
    out = os.path.join(work, 'board') if check else BOARD
    board = boards.build(NAME)
    d = board.design
    folder = os.path.join(out, 'kicad')
    os.makedirs(folder, exist_ok=True)
    problems = d.check()
    kit.layout(d, 760.0)
    problems += kit.read_back(d)
    schematic, library = kit.kicad_schematic(d), kit.kicad_library(d)
    problems += kit.check_written(schematic, library, d)
    write(os.path.join(folder, NAME + '.kicad_sch'), schematic)
    write(os.path.join(folder, 'obelisk.kicad_sym'), library)
    write(os.path.join(out, 'schematic.svg'), kit.svg_sheet(d))
    kit.write_netlist(d, os.path.join(out, 'netlist.csv'))
    groups = bom(d, board, os.path.join(out, 'bom.csv'))
    problems += ['not true: ' + text for text, ok in d.claims if not ok]
    route = R.load(board)
    found = pcb_check.check(board, route)
    errors = sum(len(found[k]) for k in pcb_check.ERROR_KEYS) + len(route.failed)
    if errors:
        pcb_check.report(board, route, found)
        problems.append('copper check: %d error(s)' % errors)
    problems += ['legend: ' + line for line in silk_check.check(board)]
    text, _nets = kicad_out.write_pcb(board, route, os.path.join(folder, NAME + '.kicad_pcb'))
    problems += kicad_out.read_back(text, board, route)
    kicad_out.write_project(board, folder, NAME)
    kicad_out.write_library([board], os.path.join(folder, 'obelisk.pretty'))
    placed = kicad_out.placement_csv(board, os.path.join(out, 'placement.csv'))
    write(os.path.join(out, 'layout.svg'), pcb_plot.plot(board, route, found, 'OB-1-PCB-A'))
    write(os.path.join(out, 'pinmap.json'), json.dumps(pin_map(board, route), indent=1) + '\n')
    write(os.path.join(out, 'obelisk-1.xdc'), constraints(board))
    write(os.path.join(out, 'scope.json'), json.dumps(scope(board, route), separators=(',', ':')) + '\n')
    s = route.stats()
    count = lambda st: sum(1 for k, _m, _v in groups if parts.CATALOGUE[k]['status'] == st)  # noqa: E731
    numbers = {
        'parts': len(d.parts), 'nets': len(d.nets()), 'bom_lines': len(groups), 'placements': placed, 'width_mm': '%g' % board.width, 'height_mm': '%g' % board.height,
        'connections': s['connections'], 'routed': s['routed'], 'vias': s['vias'], 'track_mm': round(s['length']), 'copper_errors': errors,
        'shorts': len(found['shorts']), 'clearance_errors': len(found['close']), 'opens': len(found['opens']), 'isolation_errors': len(found['isolation']),
        'smallest_clearance_mm': '%.2f' % found['smallest_pad_clearance'], 'smallest_isolation_gap_mm': '%.2f' % min(found['gaps'].values()),
        'netlist_statements': len(d.claims), 'lines_confirmed': count('confirmed'), 'lines_second_source': count('second'), 'lines_partly': count('partly'), 'lines_generic': count('generic'),
        'chip_pins_used': len(d.pinmap),
    }
    results = os.path.join(work if check else ROOT, 'results', 'board.json')
    write(results, json.dumps(numbers, indent=2, sort_keys=True) + '\n')
    lines = ['# What was checked on OBELISK-1', '', 'Written by `board/tools/build.py`. Every line is the output of a check that ran.', '',
             '| Check | Result |', '|---|---|',
             '| Parts, nets | %d, %d |' % (len(d.parts), len(d.nets())), '| Connections routed | %d of %d |' % (s['routed'], s['connections']),
             '| Shorts, clearance, opens, plane faults | %d, %d, %d, %d |' % (len(found['shorts']), len(found['close']), len(found['opens']), len(found['planes'])),
             '| Overlapping pads, overlapping bodies, mechanics | %d, %d, %d |' % (len(found['pads']), len(found['bodies']), len(found['mechanics'])),
             '| Copper of one circuit inside another | %d |' % len(found['isolation']),
             '| Smallest track-to-pad clearance | %.2f mm |' % found['smallest_pad_clearance']]
    lines += ['| Smallest gap %s | %.2f mm |' % (pair, gap) for pair, gap in sorted(found['gaps'].items())]
    lines += ['| KiCad files read back by a second parser | %s |' % ('match' if not problems else 'see below'), '',
              'KiCad\'s own checks are in `results/kicad.json`; `board/tools/kicad_check.py` runs them.', '', 'True of the netlist, and so of the copper, because the copper equals the netlist:', '']
    lines += ['- %s%s' % ('' if ok else 'FAILED: ', text) for text, ok in d.claims]
    lines += ['', '## Open before anybody orders this', '',
              '- **Current of the module.** Its manual asks for 5 V and shows a 5 V supply; it does not say how much it draws. The converter gives 0.5 A. Measure it first.',
              '- **Pins while the chip loads.** The module leaves PUDC_B (ball P15) open in its schematic, so the pins may be pulled up weakly during loading. The loads stay off, because the relay needs a heartbeat, and the bus driver is held off by 4.7 kohm. The alarm lamp may glow.',
              '- **No Vivado.** Open tools placed and routed the chip with this pin list (`results/fpga.json`). The maker\'s own tool has not seen it, and no FPGA has run it. What is asked of an FPGA engineer is in `fpga/README.md`.']
    lines += ['- **%s** (%s): %s.' % (parts.CATALOGUE[k]['mpn'], parts.CATALOGUE[k]['status'], parts.CATALOGUE[k]['note']) for k in dict.fromkeys(g[0] for g in groups) if parts.CATALOGUE[k]['status'] in ('second', 'partly')]
    lines += ['- Problem: ' + p for p in problems]
    write(os.path.join(out, 'REPORT.md'), '\n'.join(lines) + '\n')
    print('board: %d parts, %d of %d connections, %d vias, %.0f mm of track, copper errors %d, gap between circuits %s mm' % (
        len(d.parts), s['routed'], s['connections'], s['vias'], s['length'], errors, numbers['smallest_isolation_gap_mm']))
    if check:
        for base, _dirs, files in os.walk(work):
            for f in files:
                made = os.path.join(base, f)
                kept = os.path.join(ROOT, os.path.relpath(made, work))
                if not os.path.exists(kept) or not filecmp.cmp(made, kept, shallow=False):
                    problems.append('%s is stale (run board/tools/build.py)' % os.path.relpath(kept, ROOT))
    for p in problems:
        print('  PROBLEM ' + p)
    sys.exit(1 if problems else 0)


if __name__ == '__main__':
    main()
