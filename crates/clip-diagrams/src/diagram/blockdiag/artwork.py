"""Transparent semantic SVG groups for the native block and activity editors.

The engine enqueues draw calls, then inserts line jumps while replaying them.
Queue begin/end commands around those calls. Grouping paths earlier (e.g.
drawing each edge on a sub-surface) would bypass the common crossing pass.
"""


def draw_box(box):
    return box.x, box.y, box.width, box.height


def semantic_svg(svg):
    class SemanticSVG(svg.SVGImageDraw):
        container_ids = None
        page = None

        def containers(self, boxes):
            self.container_ids = boxes

        def begin_target(self, key):
            self.page = self.svg
            self.svg = svg.g(id=key)

        def end_target(self):
            if self.svg.elements:
                self.page.addElement(self.svg)
            self.svg, self.page = self.page, None

        def rectangle(self, box, **kwargs):
            # Headers and background fills do not have separate draw methods.
            # Match the renderer's exact metrics, never text or output order.
            key = None
            if self.container_ids and self.page is None:
                key = self.container_ids.pop(draw_box(box), None)
            if key:
                self.begin_target(key)
            super().rectangle(box, **kwargs)
            if key:
                self.end_target()

    return SemanticSVG


def area_boxes(drawing, activities, areas, tag):
    boxes = {}
    for area in areas:
        if activities:
            box = drawing.metrics.lane_headerbox(area)
        elif area.shape == 'box':
            box = drawing.metrics.original_metrics.group(area).marginbox
        elif area.shape == 'line':
            box = drawing.metrics.group(area).marginbox
        else:
            continue
        bounds = draw_box(box)
        if bounds in boxes:
            boxes[bounds] = None
        elif not area.id or area.id.startswith('clip-node-'):
            # The engine assigns generated IDs to anonymous groups. Resolve a
            # direct member instead of treating the ID as a source name.
            child = next((n for n in area.nodes if n.drawable), None)
            if child:
                boxes[bounds] = tag('owner', child.id)
        else:
            boxes[bounds] = tag('area', area.id)
    if activities:
        boxes[draw_box(drawing.metrics.frame(areas).outline)] = 'bd-frame'
    return boxes


def mark_targets(drawing, activities):
    areas = list(drawing.diagram.lanes if activities else drawing.groups)
    if (len(areas) > 32 or len(list(drawing.nodes)) > 64
            or next(itertools.islice(drawing.edges, 256, 257), None) is not None):
        return

    drawer = drawing.drawer
    seen = set()
    budget = 65536

    def tag(kind, *parts):
        nonlocal budget
        if any(not isinstance(p, str) or not 0 < len(p.encode('utf8')) <= 128 for p in parts):
            return None
        key = 'bd-' + kind + '-' + '-'.join(p.encode('utf8').hex() for p in parts)
        if key in seen or len(key) > budget:
            return None
        budget -= len(key)
        seen.add(key)
        return key

    drawer.containers(area_boxes(drawing, activities, areas, tag))

    def mark(original, kind, parts):
        def draw(item, **options):
            key = tag(kind, *parts(item))
            if key:
                drawer.begin_target(key)
            original(item, **options)
            if key:
                drawer.end_target()
        return draw

    def endpoints(edge):
        return edge.node1.id, edge.node2.id

    drawing.node = mark(drawing.node, 'node', lambda node: (node.id,))
    drawing.edge = mark(drawing.edge, 'edge', endpoints)
    drawing.edge_label = mark(drawing.edge_label, 'caption', endpoints)
    drawing.group_label = mark(drawing.group_label, 'title', lambda group: (group.id,))
