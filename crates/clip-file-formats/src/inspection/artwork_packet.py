"""Shared packet writer for artwork readers in the pinned-input sandbox."""
import base64
import json
import math
import os
import sqlite3
import struct
import sys
import urllib.parse
import xml.etree.ElementTree as ET
import zipfile


class Drawing:
    def __init__(self):
        self.rows = []
        self.sheets = []
        self.reading_order = []
        self.images = {}
        self.swatches = {}
        self.fonts = set()
        self.text_limit = 4 << 20
        self.remaining = 32 << 20
        self.limited = False

    def page(self, name):
        if len(self.sheets) >= 256:
            raise ValueError("Too many layout sheets")
        self.sheets.append(str(name)[:256])
        return len(self.sheets) - 1

    def row(self, name, kind, detail="", sheet=None, bounds=None, color=None):
        self.text_limit -= min(len(str(detail)),32768) + min(len(str(name)),512) + min(len(str(kind)),512)
        if len(self.rows) >= 12000 or self.text_limit < 0:
            self.limited = True
            return
        if bounds and not all(math.isfinite(n) and abs(n) <= 1e8 for n in bounds):
            bounds = None
            self.limited = True
        info = dict(sheet=sheet, bounds=bounds, color=color)
        detail = str(detail)
        if len(detail) > 32768:
            self.limited = True
        self.rows.append((str(name)[:512], str(kind)[:512], detail[:32768], info))

    def preview(self, sheet, data):
        if not data or sheet in self.images:
            return
        if sum(map(len, self.images.values())) + len(data) <= 16 << 20 and len(self.images) < 12:
            self.images[sheet] = data
        else:
            self.limited = True

    def entry(self, archive, key):
        info = archive.getinfo(key)
        self.remaining -= info.file_size
        if self.remaining < 0 or info.file_size > 16 << 20:
            raise ValueError("Design package exceeds metadata limits")
        return archive.read(info)

    def emit(self):
        for name, rgb in self.swatches.items():
            self.row(name, "Swatch", rgb, color=rgb)
        for font in sorted(self.fonts):
            self.row(font, "Font")
        previews = [(i, len(b)) for i, b in self.images.items()]
        data = dict(title=self.title, summary=self.summary, previews=previews,
                    sheets=self.sheets, rows=self.rows, limited=self.limited,
                    reading_order=self.reading_order)
        out = sys.stdout.buffer
        out.write(json.dumps(data, ensure_ascii=False, allow_nan=False).encode() + b"\n")
        for image in self.images.values():
            out.write(image)
