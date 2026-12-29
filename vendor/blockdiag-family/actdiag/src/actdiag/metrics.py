# -*- coding: utf-8 -*-
#  Copyright 2011 Takeshi KOMIYA
#
#  Licensed under the Apache License, Version 2.0 (the "License");
#  you may not use this file except in compliance with the License.
#  You may obtain a copy of the License at
#
#      http://www.apache.org/licenses/LICENSE-2.0
#
#  Unless required by applicable law or agreed to in writing, software
#  distributed under the License is distributed on an "AS IS" BASIS,
#  WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
#  See the License for the specific language governing permissions and
#  limitations under the License.
#
#  Little Screen Clip routes explicit ports around activity nodes.

from __future__ import division

from collections import namedtuple
from functools import cached_property

import blockdiag.metrics
from blockdiag.utils import XY, Box

from actdiag import elements


class DiagramMetrics(blockdiag.metrics.DiagramMetrics):
    def __init__(self, diagram, **kwargs):
        super(DiagramMetrics, self).__init__(diagram, **kwargs)

        if diagram.page_padding is None:
            if diagram.orientation == 'landscape':
                padding = self.node_width + self.span_width
                self.page_padding = [0, 0, 0, padding]
            else:
                padding = self.node_height + self.span_height
                self.page_padding = [padding, 0, 0, 0]

    def pagesize(self, width=None, height=None):
        if width:
            self.colwidth = width
        else:
            width = self.colwidth

        if height:
            self.colheight = height
        else:
            height = self.colheight

        return super(DiagramMetrics, self).pagesize(width, height)

    def frame(self, lanes):
        dummy = elements.DiagramNode(None)
        dummy.xy = XY(0, 0)
        dummy.colwidth = self.colwidth
        dummy.colheight = self.colheight
        cell = self.cell(dummy, use_padding=False)

        headerbox = Box(cell.topleft.x - self.span_width // 2,
                        (cell.topleft.y - self.node_height -
                         self.span_height - 2),
                        cell.topright.x + self.span_width // 2,
                        cell.topright.y - self.span_height // 2)

        outline = Box(headerbox[0], headerbox[1], headerbox[2],
                      cell.bottom.y + self.span_height // 2)

        separators = [(XY(headerbox[0], headerbox[3]),
                       XY(headerbox[2], headerbox[3]))]

        for lane in lanes[:-1]:
            x = lane.xy.x + lane.colwidth + 1

            m = self.cell(lane, use_padding=False)
            span_width = self.spreadsheet.span_width[x] // 2
            x1 = m.right.x + span_width

            xy = (XY(x1, outline[1]), XY(x1, outline[3]))
            separators.append(xy)

        Frame = namedtuple('Frame', 'headerbox outline separators')
        return Frame(headerbox, outline, separators)

    def lane_textbox(self, lane):
        headerbox = self.frame([]).headerbox
        m = self.cell(lane, use_padding=False)
        x1 = m.left.x
        x2 = m.right.x

        return Box(x1, headerbox[1], x2, headerbox[3])

    def lane_headerbox(self, lane):
        headerbox = self.frame([]).headerbox
        m = self.cell(lane)
        x1 = m.left.x - self.spreadsheet.span_width[lane.xy.x] // 2
        x2 = m.right.x + self.spreadsheet.span_width[lane.xy.x + 1] // 2

        return Box(x1, headerbox[1], x2, headerbox[3])

    def edge(self, edge):
        metrics = super(DiagramMetrics, self).edge(edge)
        if edge.from_side or edge.to_side:
            return PortEdgeMetrics(metrics)
        return metrics


class PortEdgeMetrics(blockdiag.metrics.EdgeMetrics):
    # Clockwise order and outward directions. Arrowheads point back into
    # the owning node along the authored side's normal.
    sides = ('top', 'right', 'bottom', 'left')
    outward = (XY(0, -1), XY(1, 0), XY(0, 1), XY(-1, 0))
    heads_by_side = ('down', 'left', 'up', 'right')

    def __init__(self, route):
        super(PortEdgeMetrics, self).__init__(route.edge, route.metrics)
        self.route = route

    @property
    def headshapes(self):
        return tuple(
            self.heads_by_side[self.sides.index(side)] if head and side else head
            for (head, side) in zip(self.route.headshapes,
                                    (self.edge.from_side, self.edge.to_side)))

    @property
    def labelbox(self):
        if not self.points or not self.edge.label:
            return self.route.labelbox
        start, end = max(zip(self.points, self.points[1:]), key=lambda pair:
                         abs(pair[0].x - pair[1].x)
                         + abs(pair[0].y - pair[1].y))
        half = self.cellsize * 2
        font = self.metrics.font_for(self.edge)
        longest_word = max((len(word) for word in self.edge.label.split()), default=0)
        width = min(self.node_width // 2, (longest_word + 1) * font.size // 2)
        x, y = (start.x + end.x) // 2, (start.y + end.y) // 2
        width = max(half, width)
        return Box(x - width, y - half - 2, x + width, y + half - 2)

    @property
    def _shaft(self):
        if not self.points:
            return self.route._shaft
        route = blockdiag.metrics.EdgeLines()
        route.moveTo(self.points[0])
        for point in self.points[1:]:
            route.lineTo(point)
        return route

    @cached_property
    def points(self):
        original = self.route._shaft.polylines
        if not original:
            return ()
        start, a = self.port(self.edge.node1, self.edge.from_side, original[0][0])
        end, b = self.port(self.edge.node2, self.edge.to_side, original[-1][-1])
        if start == end:
            return ()
        boxes = [self.cell(node).box for node in self.edge.node1.group.nodes
                 if node.drawable]
        gap = self.cellsize
        xs = {a.x, b.x, (a.x + b.x) // 2}
        ys = {a.y, b.y, (a.y + b.y) // 2}
        for box in boxes:
            xs.update((box.x1 - gap, box.x2 + gap))
            ys.update((box.y1 - gap, box.y2 + gap))
        # Check nearest gutters first to keep long flows bounded.
        xs = sorted(xs, key=lambda x: (abs(x - a.x) + abs(x - b.x), x))
        ys = sorted(ys, key=lambda y: (abs(y - a.y) + abs(y - b.y), y))
        candidates = [(a, XY(x, a.y), XY(x, b.y), b) for x in xs[:32]]
        candidates += [(a, XY(a.x, y), XY(b.x, y), b) for y in ys[:32]]
        return [start, *min(candidates, key=lambda path:
            (self.crossings(path, boxes),
             sum(abs(p.x - q.x) + abs(p.y - q.y)
                 for p, q in zip(path, path[1:])))), end]

    def port(self, node, side, original):
        shape = self.node(node)
        if not side:
            side = next((name for name in self.sides
                         if getattr(shape, name) == original), 'bottom')
        point = getattr(shape, side)
        normal = self.outward[self.sides.index(side)]
        gap = self.cellsize * 2
        return point, point.shift(x=normal.x * gap, y=normal.y * gap)

    @staticmethod
    def crossings(path, boxes):
        count = 0
        for p, q in zip(path, path[1:]):
            if p.x == q.x:
                low, high = sorted((p.y, q.y))
                count += sum(box.x1 < p.x < box.x2 and
                             low < box.y2 and box.y1 < high for box in boxes)
            else:
                low, high = sorted((p.x, q.x))
                count += sum(box.y1 < p.y < box.y2 and
                             low < box.x2 and box.x1 < high for box in boxes)
        return count
