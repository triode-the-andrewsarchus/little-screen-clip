"""Read one snapshot in an offline namespace and emit integer database coordinates."""
import json
import os
import sys
from collections import deque

sys.path.insert(0, "/packages")
try:
    import klayout.db as db
except ImportError:
    sys.exit("KLayout bindings unavailable. Run scripts/prepare_klayout.sh.")


def load(path):
    options = db.LoadLayoutOptions()
    options.cif_keep_layer_names = True
    config = options.lefdef_config
    config.read_lef_with_def = False
    config.instance_property_name = "instance"
    options.lefdef_config = config
    layout = db.Layout()
    layout.read(path, options)
    return layout


def area(cell):
    bounds = cell.bbox()
    return bounds.width() * bounds.height()


def point(p):
    return (p.x, p.y)


def layer(name):
    return dict(name=name[:128], polygons=[], routes=[], labels=[])


class Preview:
    """Keep the cost independent of the expanded size of repeated cell arrays."""

    def __init__(self):
        self.vertices = 280_000
        self.lines = 60_000
        self.labels = 2048
        self.truncated = False

    def label(self, group, position, text):
        if self.labels:
            group["labels"].append((point(position), text[:128]))
            self.labels -= 1
        else:
            self.truncated = True

    def add(self, group, it):
        shape = it.shape()
        transform = it.itrans()
        if shape.is_text():
            self.label(group, transform * db.Point(shape.text_pos), shape.text_string)
            return
        # Without a technology LEF, DEF routes have no known width. Retain
        # their centerlines instead of converting them to empty polygons.
        route = shape.is_path() and shape.path_width == 0
        geometry = shape.path if route else shape.simple_polygon
        if geometry is None or geometry.num_points() > min(self.vertices, 16_384):
            self.truncated = True
            return
        points = [point(p) for p in geometry.transformed(transform).each_point()]
        self.vertices -= len(points)
        self.lines -= len(points) - 1 if route else 1
        if self.lines >= 0:
            group["routes" if route else "polygons"].append(points)

    def collect(self, layout, top):
        # Round-robin across layers to avoid exhausting the budget on one mask.
        queue = deque()
        groups = []
        indices = layout.layer_indexes()
        self.truncated = len(indices) > 255
        for index in indices[:255]:
            group = layer(str(layout.get_info(index)))
            groups.append(group)
            queue.append((group, top.begin_shapes_rec(index)))
        remaining = 80_000
        while queue and remaining and self.vertices > 1 and self.lines > 0:
            group, it = queue.popleft()
            if it.at_end():
                continue
            self.add(group, it)
            it.next()
            queue.append((group, it))
            remaining -= 1
        self.truncated |= bool(queue)
        return groups

    def placements(self, top):
        group = layer("Component origins")
        for instance in top.each_inst():
            if not self.labels:
                self.truncated = True
                break
            name = instance.property("instance")
            if name:
                self.label(group, instance.trans.disp, f"{name} · {instance.cell.name}")
        return group


def convert(path):
    layout = load(path)
    roots = layout.top_cells()
    if not roots:
        sys.exit("No layout cells in this file.")
    top = max(roots, key=area)
    view = Preview()
    groups = view.collect(layout, top)
    if path.endswith(".def"):
        groups.append(view.placements(top))
    bounds = top.bbox()
    return dict(title=top.name[:160], dbu=layout.dbu, cells=layout.cells(),
                roots=len(roots), layers=len(layout.layer_indexes()),
                size=[bounds.width(), bounds.height()], groups=groups,
                truncated=view.truncated)


try:
    # Native diagnostics go to fd 1, including expected unresolved DEF macros.
    with os.fdopen(os.dup(1), "w", encoding="utf-8") as output:
        os.dup2(2, 1)
        json.dump(convert(sys.argv[1]), output, separators=(",", ":"),
                  ensure_ascii=False, allow_nan=False)
except RuntimeError as error:
    sys.exit(str(error)[:512])
