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
#  Little Screen Clip preserves wrapped field geometry and labels.

from __future__ import division

from blockdiag.utils import XY, unquote

from packetdiag import parser
from packetdiag.elements import Diagram, DiagramNode, FieldItem


class DiagramTreeBuilder:
    def build(self, tree):
        self.diagram = Diagram()
        self.instantiate(tree)

        return self.diagram

    def instantiate(self, tree):
        for stmt in tree.stmts:
            if isinstance(stmt, parser.Attr):
                self.diagram.set_attribute(stmt)
            elif isinstance(stmt, parser.FieldItem):
                item = FieldItem(stmt.begin, stmt.end, unquote(stmt.label))
                item.set_attributes(stmt.attrs)

                if item.number is None:
                    if len(self.diagram.fields) == 0:
                        item.number = 0
                    else:
                        last_item = self.diagram.fields[-1]
                        item.number = last_item.number + last_item.colwidth

                self.diagram.fields.append(item)

            elif isinstance(stmt, parser.AttrPlugin):
                self.diagram.set_plugin(stmt.name, stmt.attrs)


class DiagramLayoutManager:
    def __init__(self, diagram):
        self.diagram = diagram

    def split_field_by_column(self):
        row_width = self.diagram.colwidth
        if not 1 <= row_width <= 16384:
            raise ValueError("Packet column width is outside the preview budget")
        for field in self.diagram.fields:
            start = field.number
            end = start + field.colwidth
            if (field.colwidth < 1 or field.colheight < 1
                    or (end - 1) // row_width + field.colheight > 16384):
                raise ValueError("Packet field dimensions are outside the preview budget")
            if start % row_width + field.colwidth <= row_width:
                yield field
                continue

            parts = []
            while start < end:
                column = start % row_width
                part = field.duplicate()
                part.number = start
                part.colwidth = min(row_width - column, end - start)
                # A two-dimensional field may coalesce complete consecutive
                # rows. Partial rows must never paint over their neighbors.
                part.colheight = 1 if column else min(
                    field.colheight, max(1, (end - start) // row_width))
                start += part.colwidth * part.colheight
                before = bool(parts)
                after = start < end
                if self.diagram.scale_direction == "left_to_right":
                    part.separated_left, part.separated_right = before, after
                else:
                    part.separated_right, part.separated_left = before, after
                parts.append(part)

            if field.colheight > 1:
                label_part = max(parts, key=lambda part: part.colheight * part.colwidth)
                for part in parts:
                    if part is not label_part:
                        part.label = ''
            yield from parts

    def run(self):
        filled = {}
        self.diagram.fields[:] = list(self.split_field_by_column())
        for field in self.diagram.fields:
            x = field.number % self.diagram.colwidth
            y = field.number // self.diagram.colwidth

            for row in range(y, y + field.colheight):
                for left, right in filled.setdefault(row, []):
                    if x < right and left < x + field.colwidth:
                        raise AttributeError("Field '%s' overlaps another field" %
                                             field.label)
                filled[row].append((x, x + field.colwidth))

            if self.diagram.scale_direction == "right_to_left":
                x = self.diagram.colwidth - x - field.colwidth

            field.xy = XY(x, y)

        self.diagram.fixiate()


class ScreenNodeBuilder:
    @classmethod
    def build(cls, tree):
        DiagramNode.clear()
        Diagram.clear()

        return cls(tree).run()

    def __init__(self, tree):
        self.diagram = DiagramTreeBuilder().build(tree)

    def run(self):
        DiagramLayoutManager(self.diagram).run()
        return self.diagram
