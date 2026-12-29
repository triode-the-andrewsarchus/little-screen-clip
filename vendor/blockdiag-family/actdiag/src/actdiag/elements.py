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
#  Little Screen Clip adds authored activity edge sides.

import blockdiag.elements


class DiagramNode(blockdiag.elements.DiagramNode):
    lane = None


class DiagramEdge(blockdiag.elements.DiagramEdge):
    from_side = None
    to_side = None

    def set_from(self, value):
        self.from_side = self.port_side(value)

    def set_to(self, value):
        self.to_side = self.port_side(value)

    @staticmethod
    def port_side(value):
        if value not in ('top', 'right', 'bottom', 'left'):
            raise ValueError("Unknown ActDiag edge side: %s" % value)
        return value


class NodeGroup(blockdiag.elements.NodeGroup):
    def __init__(self, _id):
        super(NodeGroup, self).__init__(_id)

        self.color = '#ffff99'


class Diagram(blockdiag.elements.Diagram):
    _DiagramNode = DiagramNode
    _NodeGroup = NodeGroup

    def __init__(self):
        super(Diagram, self).__init__()

        self.orientation = 'portrait'
        self.lanes = []
