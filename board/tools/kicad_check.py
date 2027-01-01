# -*- coding: utf-8 -*-
"""Opens the KiCad files with KiCad 8 or newer and runs its ERC and DRC.

    python3 board/tools/kicad_check.py [--root DIR]

Needs kicad-cli and KiCad's Python module; DIR is a system root they live in,
when they are not installed in the system itself. Works on a copy: the zones
are filled there, and the design rules run on the filled board together with
the comparison against the schematic. Writes results/kicad.json and prints
every kind of finding. Not part of scripts/check.sh, which needs no KiCad.
"""
import collections
import json
import os
import shutil
import subprocess
import sys

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
NAME = 'obelisk-1'
FILL = '''
import pcbnew
b = pcbnew.LoadBoard('/tmp/obelisk-kicad/%s.kicad_pcb')
pcbnew.ZONE_FILLER(b).Fill(b.Zones())
pcbnew.SaveBoard('/tmp/obelisk-kicad/%s.kicad_pcb', b)
print('zones filled:', sum(1 for z in b.Zones() if z.IsFilled()), 'of', len(b.Zones()))
''' % (NAME, NAME)


def main():
    root = sys.argv[sys.argv.index('--root') + 1] if '--root' in sys.argv else ''
    run = lambda args: subprocess.run((['chroot', root] if root else []) + args, capture_output=True, text=True)  # noqa: E731
    version = run(['kicad-cli', 'version']).stdout.strip()
    if not version:
        raise SystemExit('kicad-cli is not there; give the folder it is installed in with --root')
    work = root + '/tmp/obelisk-kicad'
    shutil.rmtree(work, ignore_errors=True)
    shutil.copytree(os.path.join(ROOT, 'board', 'kicad'), work)
    for kind in ('kicad_pro', 'kicad_dru'):
        if not os.path.exists('%s/%s.%s' % (work, NAME, kind)):
            raise SystemExit('%s.%s is missing: KiCad would check with its own rules, not with the rules of this board' % (NAME, kind))
    filled = run(['python3', '-c', FILL])
    print('KiCad', version, '|', (filled.stdout + filled.stderr).strip().splitlines()[-1])
    inside = '/tmp/obelisk-kicad/'
    for args in (['sch', 'erc', '--severity-all', '--format', 'json', '-o', inside + 'erc.json', inside + NAME + '.kicad_sch'],
                 ['pcb', 'drc', '--severity-all', '--all-track-errors', '--schematic-parity', '--format', 'json', '-o', inside + 'drc.json', inside + NAME + '.kicad_pcb']):
        r = run(['kicad-cli'] + args)
        if r.returncode:
            raise SystemExit('KiCad failed: ' + r.stdout + r.stderr)
    with open(work + '/erc.json', encoding='utf-8') as handle:
        erc = [v for sheet in json.load(handle)['sheets'] for v in sheet['violations']]
    with open(work + '/drc.json', encoding='utf-8') as handle:
        drc = json.load(handle)
    out = {'version': version}
    for name, items in (('erc', erc), ('drc', drc['violations']), ('unconnected', drc['unconnected_items']), ('parity', drc.get('schematic_parity', []))):
        count = collections.Counter((v['severity'], v['type']) for v in items)
        out[name + '_errors'] = sum(n for (severity, _t), n in count.items() if severity == 'error')
        out[name + '_warnings'] = sum(n for (severity, _t), n in count.items() if severity == 'warning')
        print('%-12s %d errors, %d warnings' % (name, out[name + '_errors'], out[name + '_warnings']))
        for (severity, kind), n in sorted(count.items()):
            example = next(v for v in items if v['type'] == kind)
            print('    %-8s %4d  %-28s %s | %s' % (severity, n, kind, example['description'], ' / '.join(i['description'] + ' @%.1f,%.1f' % (i['pos']['x'], i['pos']['y']) for i in example['items'][:2])))
        out[name + '_kinds'] = ', '.join('%s %d' % (kind, n) for (_s, kind), n in sorted(count.items())) or 'none'
    # Are the rules of this board really in force? With 4 mm between the circuits instead of 3 there have to be errors.
    with open(work + '/' + NAME + '.kicad_dru', encoding='utf-8') as handle:
        rules = handle.read()
    with open(work + '/' + NAME + '.kicad_dru', 'w', encoding='utf-8') as handle:
        handle.write(rules.replace('(min 3mm)', '(min 4mm)'))
    run(['kicad-cli', 'pcb', 'drc', '--severity-all', '--format', 'json', '-o', inside + 'strict.json', inside + NAME + '.kicad_pcb'])
    with open(work + '/strict.json', encoding='utf-8') as handle:
        out['errors_with_4mm_rule'] = sum(1 for v in json.load(handle)['violations'] if v['type'] == 'clearance')
    print('with 4 mm asked for between circuits: %d errors' % out['errors_with_4mm_rule'])
    if not out['errors_with_4mm_rule']:
        raise SystemExit('the rules of this board are not in force')
    with open(os.path.join(ROOT, 'results', 'kicad.json'), 'w', encoding='utf-8', newline='\n') as handle:
        handle.write(json.dumps(out, indent=2, sort_keys=True) + '\n')
    sys.exit(1 if any(out[k + '_errors'] for k in ('erc', 'drc', 'unconnected', 'parity')) else 0)


if __name__ == '__main__':
    main()
