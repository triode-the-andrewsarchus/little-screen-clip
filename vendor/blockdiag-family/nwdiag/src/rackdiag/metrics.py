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
#  Little Screen Clip improves layout defaults for tall racks.

from __future__ import division

from collections import defaultdict

import blockdiag.metrics
from blockdiag.utils import XY, Box

from rackdiag import elements


class DiagramMetrics(blockdiag.metrics.DiagramMetrics):
    def __init__(self, diagram, **kwargs):
        span_height = self.span_height
        span_width = self.span_width
        self.span_height = 0
        self.span_width = 0
        super(DiagramMetrics, self).__init__(diagram, **kwargs)
        # Full-height racks are scaled to fit vertically. Give their
        # default labels more of each unit and reserve matching width.
        self.tall_default_font = (
            diagram.colheight >= 32 and diagram.fontsize is None)
        if self.tall_default_font and diagram.node_width is None:
            self.node_width = self.cellsize * 24

        labelheight = max(
            (self.textsize(r.display_label, font=self.font_for(r)).height +
             self.line_spacing * 2 for r in diagram.racks if r.display_label),
            default=0)

        # reset node_width FORCE
        self.spreadsheet.node_width = defaultdict(lambda: self.node_width)

        self.spreadsheet.set_span_height(0, span_height + labelheight)
        self.spreadsheet.set_span_height(diagram.colheight, span_height)
        self.spreadsheet.set_span_width(0, span_width)

        for rack in diagram.racks:
            start = rack.xy.x
            self.spreadsheet.set_span_width(start + rack.colwidth, span_width)

            if rack.colwidth > 1:
                node_width = self.node_width // rack.colwidth
                for x in range(start, start + rack.colwidth):
                    self.spreadsheet.set_node_width(x, node_width)

    def font_for(self, element):
        font = super(DiagramMetrics, self).font_for(element)
        if self.tall_default_font and (element is None or element.fontsize is None):
            font = font.duplicate()
            font.size = max(font.size, min(24, self.node_height * 2 // 5))
        return font

    def racklabel(self, rack):
        cell = self.cell(rack)
        textsize = self.textsize(rack.display_label, font=self.font_for(rack))
        y1 = cell.y1 - textsize.height - self.line_spacing * 2
        return Box(cell.x1, y1, cell.x2, cell.y1)

    def racknumber(self, rack, number):
        if rack.descending:
            y = rack.colheight - number - 1
        else:
            y = number

        dummy = elements.DiagramNode(None)
        dummy.xy = XY(rack.xy.x, y)
        dummy.colwidth = 1
        dummy.colheight = 1

        box = self.cell(dummy, use_padding=False).box
        return Box(0, box[1], box[0], box[3])
