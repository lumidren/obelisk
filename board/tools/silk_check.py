# -*- coding: utf-8 -*-
"""Legend that would print on a pad or under a part: python board/tools/silk_check.py [board ...]"""
import math
import sys

sys.dont_write_bytecode = True
import boards  # noqa: E402


def text_box(item):
    x, y, value, size, rot, weight, anchor, spacing = item
    w, h = len(value) * (size * 0.6 + (spacing or 0.0)), size * 0.75
    x0 = {'start': 0.0, 'middle': -w / 2.0, 'end': -w}[anchor]
    pts = [(x0, -h / 2), (x0 + w, -h / 2), (x0 + w, h / 2), (x0, h / 2)]
    a = math.radians(rot or 0)
    pts = [(x + px * math.cos(a) - py * math.sin(a), y + px * math.sin(a) + py * math.cos(a)) for px, py in pts]
    return min(p[0] for p in pts), min(p[1] for p in pts), max(p[0] for p in pts), max(p[1] for p in pts)


def check(board):
    found = []
    for side, texts in (('front', board.silk_texts), ('back', board.silk_back)):
        for item in texts:
            x0, y0, x1, y1 = text_box(item)
            hit = set()
            for p in board.placed:
                for pad in p.pads:
                    if side == 'back' and not pad.th:
                        continue
                    xs, ys = [q[0] for q in pad.poly], [q[1] for q in pad.poly]
                    if side == 'back':                      # the back is drawn as you see it, turned over
                        xs = [board.width - x for x in xs]
                    if x1 > min(xs) and x0 < max(xs) and y1 > min(ys) and y0 < max(ys):
                        hit.add(p.ref)
            for hx, hy, r in board.holes:
                hx = board.width - hx if side == 'back' else hx
                if x1 > hx - r and x0 < hx + r and y1 > hy - r and y0 < hy + r:
                    hit.add('a mounting hole')
            if hit:
                found.append('%-5s %-28s at %.1f, %.1f size %.1f on %s' % (side, item[2], item[0], item[1], item[3], ' '.join(sorted(hit))))
            if x0 < 1.0 or y0 < 1.0 or x1 > board.width - 1.0 or y1 > board.height - 1.0:
                found.append('%-5s %-28s runs off the board' % (side, item[2]))
    return found


if __name__ == '__main__':
    bad = 0
    for name in sys.argv[1:] or ('base', 'dip', 'soic', 'tri'):
        found = check(boards.build(name))
        bad += len(found)
        print('%-5s %d legend(s) on pads' % (name, len(found)))
        for line in found:
            print('   ', line)
    sys.exit(1 if bad else 0)
