"""Read metafile headers and count framed records before invoking an importer."""
from collections import Counter


def record_counts(d, counts, labels):
    for code, count in counts.most_common(128):
        name = labels.get(code, f"Record 0x{code:04X}")
        d.row(name, str(count), f"Record type {code} · {count} occurrences")
    if len(counts) > 128:
        d.limited = True


EMF = {
    1: "Header", 3: "Polygon", 4: "Polyline", 14: "End", 27: "Move to",
    33: "Save state", 34: "Restore state", 35: "Transform", 37: "Select object",
    38: "Pen", 39: "Brush", 40: "Delete object", 42: "Ellipse", 43: "Rectangle",
    54: "Line to", 59: "Begin path", 60: "End path", 62: "Fill path", 64: "Stroke path",
    70: "Comment", 81: "Bitmap", 82: "Font", 83: "Text", 84: "Unicode text",
    85: "Bézier", 86: "Polygon", 87: "Polyline",
}
WMF = {
    0: "End", 0x20B: "Window origin", 0x20C: "Window extent", 0x214: "Move to",
    0x213: "Line to", 0x12D: "Select object", 0x1F0: "Delete object", 0x2FA: "Pen",
    0x2FB: "Font", 0x2FC: "Brush", 0x324: "Polygon", 0x325: "Polyline",
    0x418: "Ellipse", 0x41B: "Rectangle", 0x521: "Text", 0xA32: "Extended text",
    0xF43: "Bitmap",
}


def emf_header(d, raw):
    kind, size, left, top, right, bottom = struct.unpack_from("<II4i", raw)
    length, expected = struct.unpack_from("<II", raw, 48)
    if (kind != 1 or size < 88 or raw[40:44] != b" EMF" or length != len(raw)
            or expected < 2):
        raise ValueError("Invalid enhanced metafile header")
    d.row("Bounds", f"{right-left+1} × {bottom-top+1} units", f"Origin {left}, {top}")
    x, y, x1, y1 = struct.unpack_from("<4i", raw, 24)
    d.row("Frame", f"{(x1-x)/100:g} × {(y1-y)/100:g} mm")
    return expected


def wmf_header(d, raw):
    offset = 0
    if raw.startswith(b"\xd7\xcd\xc6\x9a"):
        left, top, right, bottom, units = struct.unpack_from("<4hH", raw, 6)
        d.row("Placeable bounds", f"{right-left} × {bottom-top} units",
              f"Origin {left}, {top} · {units} units per inch")
        offset = 22
    kind, size, version, words, objects, largest, _ = struct.unpack_from("<HHHIHIH", raw, offset)
    # Some encoders include the optional 22-byte prefix in the total.
    if (kind not in (1, 2) or size != 9 or version not in (0x100, 0x300)
            or words * 2 not in (len(raw), len(raw) - offset)):
        raise ValueError("Invalid Windows metafile header")
    d.row("Object table", f"{objects} slots", f"Largest record · {largest*2} bytes")
    return offset + 18


def windows(d, raw, ext):
    if ext == "emf":
        expected = emf_header(d, raw)
        # The EMF header is itself the first record.
        offset, end, labels = 0, 14, EMF
    else:
        offset = wmf_header(d, raw)
        expected, end, labels = None, 0, WMF

    counts = Counter()
    for index in range(250000):
        if ext == "emf":
            code, length = struct.unpack_from("<II", raw, offset)
            if length < 8 or length % 4:
                raise ValueError("Invalid EMF record length")
        else:
            words, code = struct.unpack_from("<IH", raw, offset)
            length = words * 2
            if words < 3:
                raise ValueError("Invalid WMF record length")
        offset += length
        if offset > len(raw):
            raise ValueError("Truncated metafile record")
        counts[code] += 1
        if code == end:
            if offset != len(raw) or expected not in (None, index + 1):
                raise ValueError("Inconsistent metafile trailer")
            d.row("Records", str(index + 1), f"{len(counts)} record types")
            record_counts(d, counts, labels)
            return
    raise ValueError("Metafile exceeds the record limit")


def cgm_elements(raw):
    offset = 0
    for _ in range(250000):
        header, = struct.unpack_from(">H", raw, offset)
        offset += 2
        element, size = header >> 5, header & 31
        if size < 31:
            offset += size + (size & 1)
        else:
            for _ in range(4096):
                part, = struct.unpack_from(">H", raw, offset)
                size = part & 0x7fff
                offset += 2 + size + (size & 1)
                if not part & 0x8000:
                    break
            else:
                raise ValueError("CGM partition limit exceeded")
        if offset > len(raw):
            raise ValueError("Truncated CGM element")
        yield element
        if element == 2:
            return
    raise ValueError("CGM element limit exceeded")


def cgm(d, raw):
    elements = cgm_elements(raw)
    if next(elements) != 1:
        raise ValueError("Expected a binary CGM Begin Metafile element")
    counts = Counter(elements)
    if not counts[3] or counts[3] != counts[4] or counts[3] != counts[5]:
        raise ValueError("Incomplete CGM picture")
    d.row("Pictures", str(counts[3]), "Binary Computer Graphics Metafile")
    primitives = Counter({key & 127: n for key, n in counts.items() if key >> 7 == 4})
    d.row("Graphics primitives", str(sum(primitives.values())))
    record_counts(d, primitives, {
        1: "Polyline", 2: "Disjoint polyline", 3: "Markers", 4: "Text", 5: "Restricted text",
        6: "Append text", 7: "Polygon", 8: "Polygon set", 9: "Cell array", 11: "Rectangle",
        12: "Circle", 13: "Circular arc", 17: "Ellipse", 18: "Elliptical arc",
    })
