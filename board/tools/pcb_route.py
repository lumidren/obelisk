# -*- coding: utf-8 -*-
"""A small grid router for the OBELISK boards.

It routes the netlist of design.py between the pads placed by boards.py. The
boards are four layers: signals on the two outer layers, a solid ground plane
on inner layer 1 and a 3.3 V plane on inner layer 2.

Signals are routed with A* on a 0.2 mm grid, eight directions, with a penalty
for each turn so that tracks come out as long straight runs and 45 degree
bends. Supply nets are routed wide and neck down at pins.

Plane nets: every surface pad of a plane net gets a short stub and a via
(fanout); a through-hole pad reaches its plane through its own barrel. A pad
that found no room for a via is joined by a track to copper of its net that
does reach the plane. Afterwards both outer layers are flooded with ground,
keeping clearance, and islands that touch no ground copper are dropped.

pcb_check.py does not trust any of this: it rebuilds the copper, cuts the
antipads out of both inner planes and proves the connections from the result.

The router started in earlier board projects of mine and was adapted here.
"""
import array
import ctypes
import math

G = 0.2                 # grid pitch, mm (the same grid as pcb_model.G)
CLEAR = 1               # clearance in cells (0.2 mm) around copper of another net
VIA_R = 1               # via copper radius in cells (0.6 mm pad)
VIA_COST = 9.0
BLOCK = 255
SHARED = 254

TOLL = 40.0             # what one cell of another net's track costs the ripping search
HIST = 15.0             # what a cell's price rises by each time a track is pushed off it

DIRS = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)]


class Job(ctypes.Structure):
    """The argument of search() in route_kernel.rs, field for field."""
    _fields_ = [('w', ctypes.c_int32), ('h', ctypes.c_int32), ('net', ctypes.c_uint8), ('side', ctypes.c_uint8), ('rip', ctypes.c_uint8),
                ('via_r', ctypes.c_int32), ('wide', ctypes.c_int32), ('limit', ctypes.c_int32),
                ('via_cost', ctypes.c_double), ('weight', ctypes.c_double), ('toll', ctypes.c_double), ('gx', ctypes.c_double), ('gy', ctypes.c_double),
                ('sx', ctypes.c_double), ('sy', ctypes.c_double), ('neck', ctypes.c_double),
                ('own', ctypes.c_void_p * 2), ('keep', ctypes.c_void_p * 2), ('base_own', ctypes.c_void_p * 2), ('base_keep', ctypes.c_void_p * 2),
                ('zone', ctypes.c_void_p), ('smd', ctypes.c_void_p), ('hist', ctypes.c_void_p), ('tree', ctypes.c_void_p),
                ('starts', ctypes.c_void_p), ('n_starts', ctypes.c_int32)]


def kernel(_loaded=[]):
    """route_kernel.rs as a loaded library, compiled with plain rustc into the temp folder when its source has changed."""
    if not _loaded:
        import hashlib
        import os
        import subprocess
        import tempfile
        source = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'route_kernel.rs')
        with open(source, 'rb') as handle:
            tag = hashlib.sha256(handle.read()).hexdigest()[:16]
        path = os.path.join(tempfile.gettempdir(), 'obelisk-route-kernel-%s.%s' % (tag, 'dll' if os.name == 'nt' else 'so'))
        if not os.path.exists(path):
            subprocess.check_call(['rustc', '--edition', '2021', '-O', '--crate-type', 'cdylib', '--crate-name', 'route_kernel', '-o', path, source])
        lib = ctypes.CDLL(path)
        lib.search.restype = ctypes.c_int32
        lib.search.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
        lib.mark.restype = None
        lib.mark.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_int32, ctypes.c_int32, ctypes.c_void_p, ctypes.c_int32,
                             ctypes.c_uint8, ctypes.c_int32, ctypes.c_uint8, ctypes.c_uint8]
        _loaded.append(lib)
    return _loaded[0]


class Route(object):
    def __init__(self, board, planes):
        self.board = board
        self.planes = set(planes)
        self.W = int(round(board.width / G)) + 1
        self.H = int(round(board.height / G)) + 1
        self.N = self.W * self.H
        self.own = [bytearray(self.N), bytearray(self.N)]
        self.keep = [bytearray(self.N), bytearray(self.N)]
        self.net_id, self.net_name = {}, {}
        # the isolated zone: cells inside it carry only isolated nets, cells outside only the others
        self.zone = bytearray(board.zone()[2])
        self.isonet = bytearray(256)
        self.wide = dict(board.wide)
        self.tracks = []        # (layer, [(x, y)], width_mm, net)
        self.vias = []          # (x, y, net)
        self.failed = []
        self.connections = 0
        self.routed = 0
        self.pours = {}             # net -> {layer: rects}
        self.pour_mask = {}         # (net, layer) -> cell mask
        self.fanout_missed = []
        self.journal = None         # what was marked since snapshot(), so that a net can be taken back
        self.ripping = False
        self.hist = array.array('f', bytes(8 * self.N))
        self.smd = bytearray(self.N)    # cells of small surface pads: no via may sit in them

    # ---------------------------------------------------------- cells
    def cell(self, x, y):
        i = int(round(x / G))
        j = int(round(y / G))
        return min(max(i, 0), self.W - 1), min(max(j, 0), self.H - 1)

    def idx(self, i, j):
        return j * self.W + i

    def nid(self, net):
        if net not in self.net_id:
            k = len(self.net_id) + 1
            self.net_id[net], self.net_name[k] = k, net
            self.isonet[k] = self.board.domain(net)
        return self.net_id[net]

    def poly_cells(self, poly, grow=0.0):
        xs, ys = [p[0] for p in poly], [p[1] for p in poly]
        i0, j0 = self.cell(min(xs) - grow, min(ys) - grow)
        i1, j1 = self.cell(max(xs) + grow, max(ys) + grow)
        out = []
        for j in range(j0, j1 + 1):
            for i in range(i0, i1 + 1):
                x, y = i * G, j * G
                if inside(poly, x, y) or (grow and near_poly(poly, x, y, grow)):
                    out.append(self.idx(i, j))
        if not out:
            cx, cy = sum(xs) / len(xs), sum(ys) / len(ys)
            i, j = self.cell(cx, cy)
            out.append(self.idx(i, j))
        return out

    def mark(self, layer, cells, n, clear=CLEAR):
        own, keep, W = self.own[layer], self.keep[layer], self.W
        if self.journal is not None:
            self.journal.append((layer, cells, n))
        kernel().mark((ctypes.c_uint8 * self.N).from_buffer(own), (ctypes.c_uint8 * self.N).from_buffer(keep), W, self.H,
                      (ctypes.c_int32 * len(cells))(*cells), len(cells), n, clear, BLOCK, SHARED)

    def block(self, layer, cells):
        for c in cells:
            self.own[layer][c] = BLOCK
            self.keep[layer][c] = BLOCK

    def ok(self, n, layer, c):
        o = self.own[layer][c]
        if o == n:
            return True
        if o:
            return False
        if self.zone[c] != self.isonet[n]:
            return False
        k = self.keep[layer][c]
        return k == 0 or k == n

    def ok_wide(self, n, layer, c, r):
        W = self.W
        i, j = c % W, c // W
        if i < r or j < r or i >= W - r or j >= self.H - r:
            return False
        own, keep, zone, side = self.own[layer], self.keep[layer], self.zone, self.isonet[n]
        for dj in range(-r, r + 1):
            base = (j + dj) * W + i
            for di in range(-r, r + 1):
                k = base + di
                o = own[k]
                if o == n:
                    continue
                if o or zone[k] != side:
                    return False
                v = keep[k]
                if v and v != n:
                    return False
        return True

    def disk(self, c, r):
        W = self.W
        i, j = c % W, c // W
        out = []
        for dj in range(-r, r + 1):
            for di in range(-r, r + 1):
                if di * di + dj * dj <= r * r + r and 0 <= i + di < W and 0 <= j + dj < self.H:
                    out.append((j + dj) * W + i + di)
        return out

    # ---------------------------------------------------------- setup
    def prepare(self):
        b = self.board
        edge = 0.5
        for j in range(self.H):
            for i in range(self.W):
                x, y = i * G, j * G
                if x < edge or y < edge or x > b.width - edge or y > b.height - edge or not inside(b.outline, x, y) or \
                        dist_to_poly(b.outline, x, y) < edge:
                    c = self.idx(i, j)
                    for layer in (0, 1):
                        self.own[layer][c] = BLOCK
                        self.keep[layer][c] = BLOCK
        for hx, hy, r in b.holes:
            cells = self.poly_cells(ring_poly(hx, hy, r + 1.7))
            for layer in (0, 1):
                self.block(layer, cells)
        for fx, fy in b.fiducials:                      # nothing may show in the opening of the mask
            cells = self.poly_cells(ring_poly(fx, fy, 1.3))
            for layer in (0, 1):
                self.block(layer, cells)
        for slot in b.slots:
            cells = self.poly_cells(slot, grow=0.45)
            for layer in (0, 1):
                self.block(layer, cells)
        for x0, y0, x1, y1 in b.route_keepouts:
            cells = self.poly_cells([(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
            for layer in (0, 1):
                self.block(layer, cells)
        for x0, y0, x1, y1 in b.keepouts_top:
            x0, y0, x1, y1 = x0 - 0.05, y0 - 0.05, x1 + 0.05, y1 + 0.05
            self.block(0, self.poly_cells([(x0, y0), (x1, y0), (x1, y1), (x0, y1)]))
        self.pad_cells = {}
        for pad in b.pads():
            n = self.nid(pad.net) if pad.net else SHARED - 1
            cells = self.poly_cells(pad.poly, grow=0.1)     # a pad edge is never more than 0.1 mm past its cells
            self.pad_cells[id(pad)] = cells
            if not pad.th and len(cells) * G * G <= 12.0:
                for c in cells:
                    self.smd[c] = 1
            layers = (0, 1) if pad.th else (0,)
            for layer in layers:
                self.mark(layer, cells, n)
            if pad.th and pad.drill:
                pass

    # ---------------------------------------------------------- planes
    def fanout(self):
        """A via beside every surface pad of a plane net.

        Pads that a hand-drawn track already joins to each other share one via: the pads of small parts
        are served first, and a pad that by then reaches its plane through the drawn track is done."""
        drawn = set(id(p) for net in self.planes for p in self.pre.get(net, (None, []))[1])
        count = {}
        for pad in self.board.pads():
            count[pad.ref] = count.get(pad.ref, 0) + 1
        pads = sorted(self.board.pads(), key=lambda p: 1 if (id(p) in drawn and count[p.ref] > 2) else 0)
        for pad in pads:
            if pad.net not in self.planes or pad.th:
                continue
            n = self.nid(pad.net)
            self.connections += 1
            if id(pad) in drawn and self.pad_cells[id(pad)][0] in self.plane_tree(pad.net):
                self.routed += 1
                continue
            cells = self.pad_cells[id(pad)]
            area = len(cells) * G * G
            px, py = pad.center
            if area > 12.0:
                # an exposed pad or a large ground pad: vias inside it
                xs, ys = [p[0] for p in pad.poly], [p[1] for p in pad.poly]
                w, h = max(xs) - min(xs), max(ys) - min(ys)
                nx, ny = max(1, int(w / 2.2)), max(1, int(h / 2.2))
                for a in range(nx):
                    for bb in range(ny):
                        vx = min(xs) + w * (a + 0.5) / nx
                        vy = min(ys) + h * (bb + 0.5) / ny
                        self.place_via(n, *self.cell(vx, vy), force=True)
                self.routed += 1
                continue
            best = self.via_spot(n, pad)
            if best is None:
                self.fanout_missed.append(pad)
                self.connections -= 1           # join_plane() counts it when it joins the pad by a track
                continue
            (i, j), path = best
            self.place_via(n, i, j)
            self.commit(n, 0, path, 0)
            self.routed += 1

    def via_spot(self, n, pad):
        px, py = pad.center
        ci, cj = self.cell(px, py)
        best = None
        for r in range(2, 27):
            ring_cells = []
            for dj in range(-r, r + 1):
                for di in range(-r, r + 1):
                    if max(abs(di), abs(dj)) != r:
                        continue
                    ring_cells.append((di * di + dj * dj, ci + di, cj + dj))
            ring_cells.sort()
            for _, i, j in ring_cells:
                if not (0 < i < self.W - 1 and 0 < j < self.H - 1):
                    continue
                c = self.idx(i, j)
                if self.on_smd(c) or not (self.ok_wide(n, 0, c, VIA_R) and self.ok_wide(n, 1, c, VIA_R)):
                    continue
                path = self.straight(n, 0, ci, cj, i, j)
                if path is not None:
                    return (i, j), path
        return best

    def on_smd(self, c):
        """True when a via at this cell would overlap a small surface pad (solder would wick into it)."""
        smd, W = self.smd, self.W
        return smd[c] or smd[c - 1] or smd[c + 1] or smd[c - W] or smd[c + W] or smd[c - W - 1] or smd[c - W + 1] or smd[c + W - 1] or smd[c + W + 1]

    def straight(self, n, layer, i0, j0, i1, j1):
        steps = max(abs(i1 - i0), abs(j1 - j0))
        path = []
        for s in range(steps + 1):
            i = i0 + int(round((i1 - i0) * s / float(steps or 1)))
            j = j0 + int(round((j1 - j0) * s / float(steps or 1)))
            c = self.idx(i, j)
            if not self.ok(n, layer, c):
                return None
            path.append((layer, i, j))
        return path

    def place_via(self, n, i, j, force=False):
        c = self.idx(i, j)
        cells = self.disk(c, VIA_R)
        for layer in (0, 1):
            self.mark(layer, cells, n)
        self.vias.append((i * G, j * G, self.net_name[n]))

    # ---------------------------------------------------------- tracks laid by hand
    def preroute(self):
        """Lays down the tracks that boards.py draws by hand, before anything is searched for.

        board.preroutes is a list of (net, pads, points): points are (layer, x, y) in millimetres on the grid,
        joined by horizontal, vertical or 45 degree runs; the same place on the other layer is a via. pads is a
        list of (ref, pin, end): that pad is joined to the first (end 0) or last (end -1) point, which must lie
        on it. Each cell is checked against the clearance rules as it is laid; a clash is an error in the drawing."""
        self.pre = {}
        self.escape = {}
        drawn = [(item, False) for item in getattr(self.board, 'preroutes', ())] + [(item, True) for item in getattr(self.board, 'escapes', ())]
        for (net, pads, points), is_escape in drawn:
            n = self.nid(net)
            path = []
            for layer, x, y in points:
                i, j = int(round(x / G)), int(round(y / G))
                if not path:
                    path.append((layer, i, j))
                    continue
                pl, pi, pj = path[-1]
                if layer != pl:
                    if (i, j) != (pi, pj):
                        raise ValueError('preroute of %s changes layer away from where it stands' % net)
                    path.append((layer, i, j))
                    continue
                di, dj = i - pi, j - pj
                steps = max(abs(di), abs(dj))
                if steps and not (abs(di) in (0, steps) and abs(dj) in (0, steps)):
                    raise ValueError('preroute of %s bends at an angle that is not a multiple of 45 degrees' % net)
                for k in range(1, steps + 1):
                    path.append((layer, pi + di // steps * k, pj + dj // steps * k))
            for k, (layer, i, j) in enumerate(path):
                c = self.idx(i, j)
                via = (k > 0 and path[k - 1][0] != layer) or (k + 1 < len(path) and path[k + 1][0] != layer)
                cells = self.disk(c, VIA_R) if via else [c]
                for lay in ((0, 1) if via else (layer,)):
                    for cc in cells:
                        if not self.ok(n, lay, cc):
                            raise ValueError('preroute of %s is not clear at (%.1f, %.1f) on layer %d' % (net, i * G, j * G, lay))
            self.commit(n, None, path, 0)
            if is_escape:
                # a way out for one pad: the search for this pad may start anywhere along it
                ref, pin, end = pads[0]
                pad = self.board.pad(ref, pin)
                if self.idx(path[0][1], path[0][2]) not in self.pad_cells[id(pad)]:
                    raise ValueError('escape of %s does not start on %s.%s' % (net, ref, pin))
                self.stub(n, pad, path[0])
                self.escape.setdefault(id(pad), set()).update(layer * self.N + self.idx(i, j) for layer, i, j in path)
                continue
            cells, done = self.pre.setdefault(net, (set(), []))
            for layer, i, j in path:
                cells.add(layer * self.N + self.idx(i, j))
            for ref, pin, end in pads:
                pad = self.board.pad(ref, pin)
                node = path[0] if end == 0 else path[-1]
                if self.idx(node[1], node[2]) not in self.pad_cells[id(pad)]:
                    raise ValueError('preroute of %s does not end on %s.%s' % (net, ref, pin))
                self.stub(n, pad, node)
                if pad not in done:
                    done.append(pad)

    def auto_escapes(self, beyond=1.0):
        """A short straight track out of every signal pin of every part with five pads or more, laid before any
        net is searched for. Without it a neighbour's track can close the only way out of a fine-pitch pin, and
        this router never takes a track back. The search for that pin may then start anywhere along its stub."""
        drawn = set(id(p) for cells, pads in self.pre.values() for p in pads) | set(self.escape)
        W = self.W
        for part in self.board.placed:
            if len(part.pads) < 5:
                continue
            mx = sum(p.center[0] for p in part.pads) / len(part.pads)
            my = sum(p.center[1] for p in part.pads) / len(part.pads)
            for pad in part.pads:
                if pad.th or not pad.net or pad.net in self.planes or id(pad) in drawn:
                    continue
                n = self.nid(pad.net)
                xs, ys = [q[0] for q in pad.poly], [q[1] for q in pad.poly]
                w, h = max(xs) - min(xs), max(ys) - min(ys)
                dx, dy = pad.center[0] - mx, pad.center[1] - my
                if abs(w - h) < 0.05:
                    across = abs(dx) > abs(dy)
                else:
                    across = w > h
                if across:
                    di, dj = (1 if dx > 0 else -1), 0
                    reach = w / 2.0 + beyond
                else:
                    di, dj = 0, (1 if dy > 0 else -1)
                    reach = h / 2.0 + beyond
                i, j = self.cell(*pad.center)
                if self.idx(i, j) not in self.pad_cells[id(pad)]:
                    continue
                path, own_cells = [(0, i, j)], set(self.pad_cells[id(pad)])
                for step in range(1, int(round(reach / G)) + 1):
                    ii, jj = i + di * step, j + dj * step
                    if not (0 < ii < W - 1 and 0 < jj < self.H - 1) or not self.ok(n, 0, self.idx(ii, jj)):
                        break
                    path.append((0, ii, jj))
                outside = [p for p in path if self.idx(p[1], p[2]) not in own_cells]
                if len(outside) < 3:
                    continue
                self.commit(n, None, path, 0)
                self.stub(n, pad, path[0])
                self.escape.setdefault(id(pad), set()).update(layer * self.N + self.idx(a, b) for layer, a, b in path)

    # ---------------------------------------------------------- signals
    def route_all(self, first=()):
        """first: nets to route before the others, the ones an earlier attempt could not finish."""
        nets = {}
        for pad in self.board.pads():
            if pad.net and pad.net not in self.planes:
                nets.setdefault(pad.net, []).append(pad)
        rank = dict((net, i) for i, net in enumerate(first))
        order = sorted(nets.items(), key=lambda kv: (rank.get(kv[0], len(rank)), -self.wide.get(kv[0], 0), mst_length(kv[1])))
        import time
        started, done = time.time(), 0
        for net, pads in order:
            if len(pads) < 2:
                continue
            t0 = time.time()
            self.route_net(net, pads)
            done += 1
            if getattr(self, 'log', None) and (time.time() - t0 > 4.0 or done % 10 == 0):
                self.log('    %3d of %d nets, %4.0f s  (%s: %d pads, %.1f s)' % (done, len(order), time.time() - started, net, len(pads), time.time() - t0))

    def route_net(self, net, pads):
        n = self.nid(net)
        r = self.wide.get(net, 0)
        pre = getattr(self, 'pre', {}).get(net)
        if pre and pre[1]:
            # part of this net is already laid by hand: start from that copper and the pads it joins
            tree_pads = [p for p in pads if p in pre[1]]
            tree = set(pre[0])
            for p in tree_pads:
                for c in self.pad_cells[id(p)]:
                    tree.add(c)
                    if p.th:
                        tree.add(self.N + c)
            self.connections += len(tree_pads) - 1
            self.routed += len(tree_pads) - 1
            rest = [p for p in pads if p not in tree_pads]
        else:
            tree_pads = [pads[0]]
            tree = set()
            for c in self.pad_cells[id(pads[0])]:
                tree.add(c)
                if pads[0].th:
                    tree.add(self.N + c)
            rest = pads[1:]
        escape = getattr(self, 'escape', {})
        for p in tree_pads:
            tree.update(escape.get(id(p), ()))
        while rest:
            # the pad nearest to the tree goes next
            rest.sort(key=lambda p: min((p.center[0] - q.center[0]) ** 2 + (p.center[1] - q.center[1]) ** 2 for q in tree_pads))
            pad = rest.pop(0)
            self.connections += 1
            target = min(tree_pads, key=lambda q: (pad.center[0] - q.center[0]) ** 2 + (pad.center[1] - q.center[1]) ** 2)
            out = escape.get(id(pad), ())
            if self.ripping:
                path, width_r = self.astar_through(n, pad, tree, target.center, out), r
                if path is not None:
                    self.rip(self.in_the_way(n, path), path, n)
            else:
                path, width_r = (self.astar(n, pad, tree, target.center, r, limit=120000, starts=out), r) if r else (self.astar(n, pad, tree, target.center, 0, starts=out), 0)
                if path is None and r:
                    path, width_r = self.astar(n, pad, tree, target.center, 0, starts=out), r      # commit() necks it down where the width is not clear
            if path is None:
                # left out of the tree: a later pad that reached it would only be joined to this one
                self.failed.append((pad.ref, pad.pin, net))
                if getattr(self, 'log', None):
                    self.log('    open: %s.%s %s' % (pad.ref, pad.pin, net))
                continue
            self.commit(n, None, path, width_r)
            # A path starts and ends on a grid cell inside a pad. On a fine-pitch pad that cell can sit
            # a few hundredths of a millimetre inside the copper, so each end gets a stub to the pad centre.
            if self.idx(path[0][1], path[0][2]) in self.pad_cells[id(pad)]:
                self.stub(n, pad, path[0])
            end_layer, ei, ej = path[-1]
            end_cell = self.idx(ei, ej)
            for q in tree_pads:
                if end_cell in self.pad_cells[id(q)] and (q.th or end_layer == 0):
                    self.stub(n, q, path[-1])
                    break
            for layer, i, j in path:
                tree.add(layer * self.N + self.idx(i, j))
            for c in self.pad_cells[id(pad)]:
                tree.add(c)
                if pad.th:
                    tree.add(self.N + c)
            tree.update(out)
            tree_pads.append(pad)
            self.routed += 1

    # ---------------------------------------------------------- taking tracks back
    def snapshot(self):
        """Everything laid so far (pads, plane vias, hand-drawn tracks, escapes) is fixed; everything after it can be ripped."""
        self.base_own = [bytearray(a) for a in self.own]
        self.base_keep = [bytearray(a) for a in self.keep]
        self.base_tracks, self.base_vias = len(self.tracks), len(self.vias)
        self.journal = []
        self.hist = array.array('f', bytes(8 * self.N))
        self.ripped = []

    def rip(self, ids, path=(), by=0):
        """Takes back all that was laid for these nets since the snapshot and queues them to be routed again. The
        cells they were in the way at get dearer, so that two nets do not push each other out for ever."""
        if not ids:
            return
        for layer, i, j in path:
            c = self.idx(i, j)
            if not self.ok(by, layer, c):
                self.hist[layer * self.N + c] += HIST
        names = set(self.net_name[k] for k in ids)
        kept = [m for m in self.journal if m[2] not in ids]
        self.own = [bytearray(a) for a in self.base_own]
        self.keep = [bytearray(a) for a in self.base_keep]
        self.journal = None
        for layer, cells, n in kept:
            self.mark(layer, cells, n)
        self.journal = kept
        self.tracks = self.tracks[:self.base_tracks] + [t for t in self.tracks[self.base_tracks:] if t[3] not in names]
        self.vias = self.vias[:self.base_vias] + [v for v in self.vias[self.base_vias:] if v[2] not in names]
        self.failed = [f for f in self.failed if f[2] not in names]
        self.ripped += sorted(names - set(self.ripped))

    def in_the_way(self, n, path):
        """The nets whose tracks a path runs into, or comes too close to."""
        W, N = self.W, self.N
        hit = set()
        for k, (layer, i, j) in enumerate(path):
            c = self.idx(i, j)
            via = (k > 0 and path[k - 1][0] != layer) or (k + 1 < len(path) and path[k + 1][0] != layer)
            for lay in ((0, 1) if via else (layer,)):
                own = self.own[lay]
                for cc in (self.disk(c, VIA_R) if via else (c,)):
                    if self.ok(n, lay, cc):
                        continue
                    ci, cj = cc % W, cc // W
                    for dj in range(-CLEAR, CLEAR + 1):
                        for di in range(-CLEAR, CLEAR + 1):
                            if 0 <= ci + di < W and 0 <= cj + dj < self.H:
                                o = own[(cj + dj) * W + ci + di]
                                if o and o != n and o < SHARED - 1 and self.base_own[lay][(cj + dj) * W + ci + di] != o:
                                    hit.add(o)
        return hit

    def astar_through(self, n, pad, tree, goal, starts=()):
        """The path search of the ripping phase. Fixed copper is a wall; a track that can be taken back is only a toll."""
        return self.search(n, pad, tree, goal, 0, 20000000, 1.2, starts, rip=True)

    def rip_up(self, log=None, rounds=400):
        """Finishes what route_all left open: each unfinished net is laid again, through other nets if it must, and
        every net it pushed out is laid again after it, until none is left."""
        nets = {}
        for pad in self.board.pads():
            if pad.net and pad.net not in self.planes:
                nets.setdefault(pad.net, []).append(pad)
        self.ripping = True
        for net in sorted(set(f[2] for f in self.failed)):
            self.rip(set([self.nid(net)]))
        count = 0
        while self.ripped and count < rounds:
            net = self.ripped.pop(0)
            self.route_net(net, nets[net])
            count += 1
            if log and count % 20 == 0:
                log('    rip-up: %d nets laid again, %d waiting' % (count, len(self.ripped)))
        for net in self.ripped:             # out of rounds: say honestly what is open
            self.failed += [(p.ref, p.pin, net) for p in nets[net][1:]]
        self.ripping = False
        if log:
            log('    rip-up: %d nets laid again, %d connections open' % (count, len(self.failed)))

    def stub(self, n, pad, node):
        layer, i, j = node
        x, y = i * G, j * G
        cx, cy = pad.center
        if abs(x - cx) + abs(y - cy) > 1e-6:
            self.tracks.append((layer, [(cx, cy), (x, y)], 0.2, self.net_name[n]))

    def astar(self, n, pad, tree, goal, r, limit=400000, weight=1.3, starts=()):
        return self.search(n, pad, tree, goal, r, limit, weight, starts)

    def search(self, n, pad, tree, goal, r, limit, weight, starts=(), rip=False):
        """Weighted A* from a pad, or from its escape, to any cell of the tree. One state per cell and layer: the
        direction a cell was first reached from is remembered and turns are charged against it, which keeps
        tracks straight without multiplying the search by eight. The loop itself is in route_kernel.rs."""
        N = self.N
        lib = kernel()
        ptr = lambda a, kind=ctypes.c_uint8: (kind * len(a)).from_buffer(a)      # noqa: E731
        mask = bytearray(2 * N)
        for node in tree:
            mask[node] = 1
        nodes = sorted(set([layer * N + c for c in self.pad_cells[id(pad)] for layer in ((0, 1) if pad.th else (0,))]) | set(starts))
        first = (ctypes.c_int32 * len(nodes))(*nodes)
        out = (ctypes.c_int32 * (2 * N))()
        base_own, base_keep = (self.base_own, self.base_keep) if rip else (self.own, self.keep)
        job = Job(w=self.W, h=self.H, net=n, side=self.isonet[n], rip=1 if rip else 0, via_r=VIA_R, wide=r, limit=limit,
                  via_cost=VIA_COST, weight=weight, toll=TOLL, gx=goal[0] / G, gy=goal[1] / G,
                  sx=pad.center[0] / G, sy=pad.center[1] / G, neck=(1.6 / G) ** 2, n_starts=len(nodes))
        arrays = [ptr(a) for a in (*self.own, *self.keep, *base_own, *base_keep, self.zone, self.smd, mask)]
        address = [ctypes.addressof(a) for a in arrays]
        job.own[:], job.keep[:], job.base_own[:], job.base_keep[:] = address[0:2], address[2:4], address[4:6], address[6:8]
        job.zone, job.smd, job.tree = address[8:11]
        job.hist, job.starts = self.hist.buffer_info()[0], ctypes.addressof(first)
        length = lib.search(ctypes.byref(job), out)
        if not length:
            return None
        return [(node // N, node % N % self.W, node % N // self.W) for node in out[:length]]

    def commit(self, n, layer_override, path, r):
        """Lays a path down as tracks. A supply net asked for at width r keeps that width only
        where the whole width is clear; elsewhere it necks down, cell by cell."""
        runs, last = [], None
        for layer, i, j in path:
            if layer_override is not None:
                layer = layer_override
            c = self.idx(i, j)
            rr = 0
            if r:
                rr = r if self.ok_wide(n, layer, c, r) else 1 if r > 1 and self.ok_wide(n, layer, c, 1) else 0
            if last is not None and layer != last:
                self.place_via(n, i, j)             # a via where the layer changes
            if not runs or runs[-1][0] != layer:
                runs.append((layer, rr, [(i, j)]))
            elif runs[-1][1] == rr:
                runs[-1][2].append((i, j))
            elif rr > runs[-1][1]:
                runs[-1][2].append((i, j))          # the step between two widths is drawn at the narrower one
                runs.append((layer, rr, [(i, j)]))
            else:
                runs.append((layer, rr, [runs[-1][2][-1], (i, j)]))
            last = layer
            self.mark(layer, self.disk(c, rr) if rr else [c], n)
        for layer, rr, pts in runs:
            if len(pts) < 2:
                continue
            simple = [pts[0]]
            for k in range(1, len(pts) - 1):
                a, b, c = simple[-1], pts[k], pts[k + 1]
                if (b[0] - a[0]) * (c[1] - b[1]) != (b[1] - a[1]) * (c[0] - b[0]):
                    simple.append(b)
            simple.append(pts[-1])
            self.tracks.append((layer, [(i * G, j * G) for i, j in simple], 0.2 + 0.4 * rr, self.net_name[n]))

    # ---------------------------------------------------------- pours
    def pour(self, net, layers=(0, 1), clear=2):
        """Floods a ground net over its own domain on both layers, keeping clear of other
        copper, and drops every island that touches no copper of the net."""
        n = self.nid(net)
        d = self.isonet[n]
        W, H, N = self.W, self.H, self.N
        zone = self.zone
        self.pours[net] = {}
        for layer in layers:
            own = self.own[layer]
            grown = bytearray(N)
            for c in range(N):
                o = own[c]
                if o == BLOCK or (o and o != n):
                    grown[c] = 1
            for _ in range(clear):
                nxt = bytearray(grown)
                for c in range(N):
                    if grown[c]:
                        i, j = c % W, c // W
                        if i > 0:
                            nxt[c - 1] = 1
                        if i < W - 1:
                            nxt[c + 1] = 1
                        if j > 0:
                            nxt[c - W] = 1
                        if j < H - 1:
                            nxt[c + W] = 1
                grown = nxt
            fill = bytearray(N)
            for c in range(N):
                if not grown[c] and zone[c] == d:
                    fill[c] = 1
            seen = bytearray(N)
            keepc = bytearray(N)
            for c in range(N):
                if fill[c] and not seen[c]:
                    stack, comp, anchored = [c], [], False
                    seen[c] = 1
                    while stack:
                        x = stack.pop()
                        comp.append(x)
                        if own[x] == n:
                            anchored = True
                        i, j = x % W, x // W
                        for y in ((x - 1) if i > 0 else -1, (x + 1) if i < W - 1 else -1, (x - W) if j > 0 else -1, (x + W) if j < H - 1 else -1):
                            if y >= 0 and fill[y] and not seen[y]:
                                seen[y] = 1
                                stack.append(y)
                    if anchored and len(comp) > 30:
                        for x in comp:
                            keepc[x] = 1
            self.pours[net][layer] = rects(keepc, W, H)
            self.pour_mask[(net, layer)] = keepc

    def ground_groups(self, net):
        """The pieces a ground net is in, counting its pads, tracks, vias and both pours.
        Returns (groups of pads, the node set of the largest piece)."""
        n = self.nid(net)
        W, N = self.W, self.N
        parent = {}

        def find(a):
            root = a
            while parent.get(root, root) != root:
                root = parent[root]
            while parent.get(a, a) != root:
                parent[a], a = root, parent[a]
            return root
        cells = [None, None]
        for layer in (0, 1):
            own, mask = self.own[layer], self.pour_mask.get((net, layer)) or bytearray(N)
            here = bytearray(N)
            for c in range(N):
                if own[c] == n or mask[c]:
                    here[c] = 1
            cells[layer] = here
            off = layer * N
            for c in range(N):
                if not here[c]:
                    continue
                i = c % W
                for k in (c + 1 if i < W - 1 else -1, c + W if c + W < N else -1):
                    if k >= 0 and here[k]:
                        ra, rb = find(off + c), find(off + k)
                        if ra != rb:
                            parent[ra] = rb
                if own[c] == n:         # diagonal steps join track, via and pad copper only, never two pour cells
                    for k in (c + W + 1 if i < W - 1 and c + W + 1 < N else -1, c + W - 1 if i > 0 and c + W - 1 < N else -1):
                        if k >= 0 and own[k] == n:
                            ra, rb = find(off + c), find(off + k)
                            if ra != rb:
                                parent[ra] = rb
        for x, y, vnet in self.vias:
            if vnet == net:
                c = self.idx(*self.cell(x, y))
                ra, rb = find(c), find(N + c)
                if ra != rb:
                    parent[ra] = rb
        pads = [p for p in self.board.pads() if p.net == net]
        for pad in pads:
            if pad.th:
                for c in self.pad_cells[id(pad)]:
                    ra, rb = find(c), find(N + c)
                    if ra != rb:
                        parent[ra] = rb
        groups = {}
        for pad in pads:
            groups.setdefault(find(self.pad_cells[id(pad)][0]), []).append(pad)
        if not groups:
            return [], set()
        main = max(groups, key=lambda r: len(groups[r]))
        tree = set()
        for layer in (0, 1):
            off = layer * N
            here = cells[layer]
            for c in range(N):
                if here[c] and find(off + c) == main:
                    tree.add(off + c)
        return [g for r, g in groups.items() if r != main], tree

    def stitch(self, net, log=None):
        """Joins every ground pad the pours left on its own to the main ground copper with a track."""
        for _round in range(40):
            self.pour(net)
            loose, tree = self.ground_groups(net)
            if not loose:
                return []
            n = self.nid(net)
            joined = 0
            for group in loose:
                done = False
                for pad in sorted(group, key=lambda p: (not p.th, p.ref, p.pin)):
                    path = self.astar(n, pad, tree, self.board_centre(tree, pad), 0, limit=400000)
                    if path is not None:
                        self.commit(n, None, path, 0)
                        done = True
                        break
                joined += 1 if done else 0
            if log:
                log('    %s: %d loose ground group(s), %d joined' % (net, len(loose), joined))
            if not joined:
                break
        self.pour(net)
        loose, _tree = self.ground_groups(net)
        return [(pad.ref, pad.pin, net) for group in loose for pad in group]

    def plane_tree(self, net):
        """Every outer-layer cell of a plane net that reaches its plane: vias, through-hole
        pads, and the pads and tracks that touch them."""
        n = self.nid(net)
        W, H, N = self.W, self.H, self.N
        seeds = []
        for x, y, vnet in self.vias:
            if vnet == net:
                c = self.idx(*self.cell(x, y))
                seeds += [c, N + c]
        for pad in self.board.pads():
            if pad.net == net and pad.th:
                for c in self.pad_cells[id(pad)]:
                    seeds += [c, N + c]
        tree, stack = set(seeds), list(seeds)
        while stack:
            node = stack.pop()
            layer, c = divmod(node, N)
            i, j = c % W, c // W
            own = self.own[layer]
            for dj in (-1, 0, 1):
                jj = j + dj
                if jj < 0 or jj >= H:
                    continue
                for di in (-1, 0, 1):
                    ii = i + di
                    if ii < 0 or ii >= W:
                        continue
                    k = jj * W + ii
                    if own[k] == n and layer * N + k not in tree:
                        tree.add(layer * N + k)
                        stack.append(layer * N + k)
        return tree

    def join_plane(self, net, log=None):
        """Pads of a plane net that got no via are joined by a track to copper that has one."""
        n = self.nid(net)
        failed = []
        tree = self.plane_tree(net)
        loose = [p for p in self.board.pads() if p.net == net and not p.th and self.pad_cells[id(p)][0] not in tree]
        for pad in loose:
            if self.pad_cells[id(pad)][0] in tree:
                continue
            self.connections += 1
            if not tree:
                failed.append((pad.ref, pad.pin, net))
                continue
            path = self.astar(n, pad, tree, self.board_centre(tree, pad), 0, limit=400000)
            if path is None:
                path = self.astar(n, pad, tree, self.board_centre(tree, pad), 0, limit=3000000, weight=1.6)
            if path is None:
                failed.append((pad.ref, pad.pin, net))
                continue
            self.commit(n, None, path, 0)
            self.routed += 1
            tree = self.plane_tree(net)
        if log and loose:
            log('    %s: %d pad(s) without a via, %d joined by track' % (net, len(loose), len(loose) - len(failed)))
        return failed

    def board_centre(self, tree, pad):
        """A point of the main ground copper near the pad: the A* heuristic aims at it."""
        px, py = pad.center
        best, where = None, (px, py)
        W, N = self.W, self.N
        for node in tree:
            c = node % N
            x, y = (c % W) * G, (c // W) * G
            d = (x - px) ** 2 + (y - py) ** 2
            if best is None or d < best:
                best, where = d, (x, y)
        return where

    def stats(self):
        length = 0.0
        for layer, pts, width, net in self.tracks:
            for a, b in zip(pts, pts[1:]):
                length += math.hypot(b[0] - a[0], b[1] - a[1])
        return dict(connections=self.connections, routed=self.routed, failed=len(self.failed),
                    vias=len(self.vias), length=length, tracks=len(self.tracks))


def rects(mask, W, H):
    """Run-length rectangles of a cell mask, merged down the rows. In mm, cell-centred."""
    out = []
    active = {}
    for j in range(H + 1):
        runs = []
        if j < H:
            i = 0
            base = j * W
            while i < W:
                if mask[base + i]:
                    s = i
                    while i < W and mask[base + i]:
                        i += 1
                    runs.append((s, i - 1))
                else:
                    i += 1
        nxt = {}
        for run in runs:
            if run in active:
                nxt[run] = active.pop(run)
            else:
                nxt[run] = j
        for (s, e), j0 in active.items():
            out.append(((s - 0.5) * G, (j0 - 0.5) * G, (e + 0.5) * G, (j - 0.5) * G))
        active = nxt
    return out


def inside(poly, x, y):
    c = False
    n = len(poly)
    for k in range(n):
        x1, y1 = poly[k]
        x2, y2 = poly[(k + 1) % n]
        if (y1 > y) != (y2 > y):
            t = (y - y1) / (y2 - y1)
            if x < x1 + t * (x2 - x1):
                c = not c
    return c


def seg_dist(px, py, ax, ay, bx, by):
    dx, dy = bx - ax, by - ay
    t = 0.0 if dx == dy == 0 else max(0.0, min(1.0, ((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)))
    return math.hypot(px - ax - t * dx, py - ay - t * dy)


def dist_to_poly(poly, x, y):
    return min(seg_dist(x, y, poly[k][0], poly[k][1], poly[(k + 1) % len(poly)][0], poly[(k + 1) % len(poly)][1]) for k in range(len(poly)))


def near_poly(poly, x, y, d):
    return dist_to_poly(poly, x, y) <= d


def ring_poly(cx, cy, r, n=24):
    return [(cx + r * math.cos(2 * math.pi * k / n), cy + r * math.sin(2 * math.pi * k / n)) for k in range(n)]


def mst_length(pads):
    pts = [p.center for p in pads]
    if len(pts) < 2:
        return 0.0
    used = [pts[0]]
    rest = pts[1:]
    total = 0.0
    while rest:
        best = min(((math.hypot(a[0] - b[0], a[1] - b[1]), b) for a in used for b in rest))
        total += best[0]
        used.append(best[1])
        rest.remove(best[1])
    return total


def placement_key(board):
    """Changes whenever a pad, its net, the board outline or a domain changes: everything the router starts from."""
    import hashlib
    digest = hashlib.sha256()
    for pad in board.pads():
        digest.update(('%s|%s|%s|%s|%s|%s;' % (pad.ref, pad.pin, pad.net, pad.th, pad.drill,
                                              ','.join('%.3f:%.3f' % p for p in pad.poly))).encode())
    digest.update(repr((board.outline, board.holes, board.slots, board.layers, board.planes, board.paint, sorted(board.net_domain.items()),
                        board.keepouts_top, board.route_keepouts, sorted(board.wide.items()), getattr(board, 'preroutes', []), getattr(board, 'escapes', []))).encode())
    return digest.hexdigest()[:16]


def grounds(board):
    return [g for g in (board.ground(i) for i in range(len(board.domain_names))) if g]


def route_path(board):
    import os
    here = os.path.dirname(os.path.abspath(__file__))
    return os.path.join(os.path.dirname(here), 'layout', '%s.route.json' % board.name)


def attempt(board, first=(), log=None):
    r = Route(board, board.planes)
    r.log = log
    r.prepare()
    r.preroute()
    r.fanout()
    r.auto_escapes()
    for net in sorted(r.planes):
        r.failed += r.join_plane(net, log)
    planes_open = list(r.failed)
    r.snapshot()
    r.plane_connections = r.connections
    r.route_all(first)
    if len(r.failed) > len(planes_open):
        r.failed = [f for f in r.failed if f not in planes_open]
        r.rip_up(log)
        r.failed += planes_open
    count = {}
    for pad in board.pads():
        if pad.net and pad.net not in r.planes:
            count[pad.net] = count.get(pad.net, 0) + 1
    r.connections = r.plane_connections + sum(k - 1 for k in count.values())
    r.routed = r.connections - len(r.failed)
    for g in grounds(board):
        r.pour(g)
    return r


def route_fresh(board, log=print, tries=None):
    """Routes the board; while connections stay open, routes it again with the nets that
    failed moved to the front of the queue. Returns the best attempt."""
    import os
    tries = tries or int(os.environ.get('OBELISK_TRIES', 6))
    best, first = None, [n for n in os.environ.get('OBELISK_FIRST', '').split(',') if n] or list(getattr(board, 'route_first', ()))
    for k in range(tries):
        r = attempt(board, first, log)
        open_nets = sorted(set(f[2] for f in r.failed))
        log('  attempt %d: %d of %d connections, %d open in %s' % (k + 1, r.routed, r.connections, len(r.failed), open_nets or 'no net'))
        if best is None or len(r.failed) < len(best.failed):
            best = r
        if not r.failed:
            break
        new = [n for n in open_nets if n not in first]
        if not new:
            first = open_nets + [n for n in first if n not in open_nets]
        else:
            first = new + first
    return best


def trim(board, tracks, vias):
    """Cuts off track ends that lead nowhere: what is left of an escape when its net turned off earlier.

    Tracks become steps of one grid cell between points; a point is held if it lies on a pad of the net or on
    a via, and loose ends are taken back step by step until every end is held."""
    pads = {}
    for pad in board.pads():
        if pad.net:
            pads.setdefault((pad.net, 0), []).append(pad.poly)
            if pad.th:
                pads.setdefault((pad.net, 1), []).append(pad.poly)
    key = lambda p: (round(p[0], 3), round(p[1], 3))      # noqa: E731
    held = set((net, key((x, y))) for x, y, net in vias)
    edges, at = {}, {}                                      # (net, layer, a, b) -> (width, order); point -> edges
    for layer, pts, width, net in tracks:
        for a, b in zip(pts, pts[1:]):
            on_grid = all(abs(v / G - round(v / G)) < 1e-6 for v in (*a, *b))
            n = max(1, int(round(max(abs(b[0] - a[0]), abs(b[1] - a[1])) / G))) if on_grid else 1
            step = [key((a[0] + (b[0] - a[0]) * k / n, a[1] + (b[1] - a[1]) * k / n)) for k in range(n + 1)]
            for p, q in zip(step, step[1:]):
                e = (net, layer) + ((p, q) if p < q else (q, p))
                if p != q and (e not in edges or edges[e][0] < width):
                    edges[e] = (width, edges[e][1] if e in edges else len(edges))
    for e in edges:
        for p in e[2:]:
            at.setdefault((e[0], e[1], p), set()).add(e)

    def loose(net, layer, p):
        if len(at.get((net, layer, p), ())) != 1 or (net, p) in held:
            return False
        return not any(inside(poly, *p) or near_poly(poly, p[0], p[1], 0.02) for poly in pads.get((net, layer), ()))
    todo = [k for k in at if loose(*k)]
    while todo:
        net, layer, p = todo.pop()
        if not loose(net, layer, p):
            continue
        e = at[(net, layer, p)].pop()
        q = e[3] if e[2] == p else e[2]
        at[(net, layer, q)].discard(e)
        del edges[e]
        if loose(net, layer, q):
            todo.append((net, layer, q))
    # back to long straight runs of one width
    out, used = [], set()
    for e in sorted(edges, key=lambda e: edges[e][1]):
        if e in used:
            continue
        net, layer, a, b = e
        used.add(e)
        width, line = edges[e][0], [a, b]
        for end in (1, 0):
            while True:
                p = line[-1] if end else line[0]
                q = line[-2] if end else line[1]
                more = [f for f in at[(net, layer, p)] if f not in used and edges[f][0] == width]
                if not more or len(at[(net, layer, p)]) != 2:
                    break
                used.add(more[0])
                n = more[0][3] if more[0][2] == p else more[0][2]
                line.insert(len(line) if end else 0, n)
        short = [line[0]]
        for p, n in zip(line[1:], line[2:]):
            o = short[-1]
            if abs((p[0] - o[0]) * (n[1] - p[1]) - (p[1] - o[1]) * (n[0] - p[0])) > 1e-6:
                short.append(p)
        out.append((layer, short + [line[-1]], width, net))
    return out


def save(board, r):
    import json
    import os
    r.tracks = trim(board, r.tracks, r.vias)
    r.vias = list(dict.fromkeys((round(x, 2), round(y, 2), net) for x, y, net in r.vias))
    summary = r.stats()
    summary['length'] = round(summary['length'], 1)
    data = {'board': board.name, 'placement': placement_key(board),
            'router': 'A* on a 0.2 mm grid, two signal layers, ground and 3.3 V on inner planes by via; see pcb_route.py',
            'planes': sorted(r.planes), 'summary': summary, 'open': [list(f) for f in r.failed],
            'tracks': [[layer, [[round(x, 2), round(y, 2)] for x, y in pts], round(width, 2), net] for layer, pts, width, net in r.tracks],
            'vias': [[round(x, 2), round(y, 2), net] for x, y, net in r.vias],
            'pours': dict((net, dict((str(layer), [[round(v, 2) for v in rect] for rect in rects_]) for layer, rects_ in layers.items()))
                          for net, layers in sorted(r.pours.items()))}
    path = route_path(board)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, 'w', encoding='utf-8', newline='\n') as handle:
        json.dump(data, handle, separators=(',', ':'))
    return Result(data)


def load(board, strict=True):
    """The stored route of a board. Refuses a route made for a different placement."""
    import json
    import os
    path = route_path(board)
    if not os.path.exists(path):
        raise SystemExit('%s has no stored route: run pcb_route.py %s' % (board.name, board.name))
    with open(path, encoding='utf-8') as handle:
        data = json.load(handle)
    if strict and data.get('placement') != placement_key(board):
        raise SystemExit('the stored route of %s was made for a different placement: run pcb_route.py %s' % (board.name, board.name))
    return Result(data)


class Result(object):
    """What the checker and the drawings need from a route."""

    def __init__(self, data):
        self.tracks = [(layer, [tuple(p) for p in pts], width, net) for layer, pts, width, net in data['tracks']]
        self.vias = [tuple(v) for v in data['vias']]
        self.pours = dict((net, dict((int(layer), [tuple(r) for r in rects_]) for layer, rects_ in layers.items()))
                          for net, layers in data['pours'].items())
        self.failed = [tuple(f) for f in data['open']]
        self.planes = data['planes']
        self.grounds = self.planes
        self.summary = data['summary']
        self.placement = data.get('placement')

    def stats(self):
        return self.summary


if __name__ == '__main__':
    import sys
    import time
    sys.dont_write_bytecode = True
    import boards
    for name in (sys.argv[1:] or list(boards.ORDER)):
        started = time.time()
        board = boards.build(name)
        print('%s: routing' % name, flush=True)
        r = route_fresh(board, log=lambda text: print(text, flush=True))
        result = save(board, r)
        print('%s: %s  open %d  %.0f s' % (name, result.summary, len(result.failed), time.time() - started), flush=True)
