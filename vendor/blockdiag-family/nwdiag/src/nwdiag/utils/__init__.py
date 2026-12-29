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
#  Little Screen Clip adds measured label fitting.

from blockdiag.imagedraw.textfolder import splitlabel


def fitted_label_font(drawer, box, label, font, spacing):
    """Fit complete equipment/field labels before falling back to wrapping."""
    lines = tuple(splitlabel(label))
    if font.size < 2 or not lines:
        return font
    width = max(1, box.width - 4)
    height = max(1, box.height - len(lines) * spacing - 1)
    fitted = font.duplicate()
    while fitted.size > 1:
        sizes = [drawer.textlinesize(line, fitted) for line in lines]
        scale = min(width / max(1, max(size.width for size in sizes)),
                    height / max(1, sum(size.height for size in sizes)))
        if scale >= 1:
            return fitted
        fitted.size = max(1, min(fitted.size - 1, int(fitted.size * scale)))
    return fitted
