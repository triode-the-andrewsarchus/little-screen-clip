"""Disposable outline reader. /input is a read-only bind of a guarded font."""
import io
import itertools
import sys

try:
    from fontTools import agl, t1Lib
    from fontTools.fontBuilder import FontBuilder
    from fontTools.pens.recordingPen import RecordingPen
    from fontTools.pens.t2CharStringPen import T2CharStringPen
    from fontTools.pens.transformPen import TransformPen
except ImportError:
    sys.exit("Install Python fontTools to preview Type 1 and FontForge outlines.")


def read_type1(kind):
    font = t1Lib.T1Font("/input", kind="PFB" if kind == "pfb" else "OTHER")
    glyphs = font.getGlyphSet()
    info = font.font.get("FontInfo", {}).copy()
    info["FontName"] = font.font["FontName"]
    info["Version"] = info.get("version", "")
    info["Copyright"] = info.get("Notice", "")
    matrix = font.font["FontMatrix"]
    records = {}
    for key, glyph in glyphs.items():
        pen = RecordingPen()
        glyph.draw(pen)
        records[key] = (key, -1, round(glyph.width * matrix[0] * 1000), pen, [])
    info["Description"] = "Type 1 outlines. Unicode mapping uses Adobe glyph names. Hints and companion metrics are omitted."
    return info, records, tuple(n * 1000 for n in matrix)


def contours(lines, pen, quadratic):
    opened = False
    for line in lines:
        if line.strip() == "EndSplineSet":
            break
        fields = line.split()
        if len(fields) < 3:
            continue
        if fields[2] == "m":
            if opened:
                pen.closePath()
            pen.moveTo(tuple(map(float, fields[:2])))
            opened = True
        elif fields[2] == "l":
            pen.lineTo(tuple(map(float, fields[:2])))
        elif len(fields) >= 7 and fields[6] == "c":
            a, b, end = [tuple(map(float, fields[i:i+2])) for i in (0, 2, 4)]
            if quadratic:
                pen.qCurveTo(a, end)
            else:
                pen.curveTo(a, b, end)
    if opened:
        pen.closePath()


def read_glyph(lines, name, gid, quadratic):
    pen, refs = RecordingPen(), []
    code, width = -1, 0
    foreground = True
    for row in lines:
        if row.strip() == "EndChar":
            break
        if row.startswith("Encoding:"):
            parts = row.split()
            code = int(parts[2])
            gid = int(parts[3] if len(parts) > 3 else parts[1])
        elif row.startswith("Width:"):
            width = int(row.split()[1])
        elif row.strip() in ("Back", "Fore") or row.startswith("Layer:"):
            foreground = row.strip() in ("Fore", "Layer: 1")
        elif not foreground:
            continue
        elif row.strip() == "SplineSet" or (":" not in row and row.split()[2:3] == ["m"]):
            # SFD 1 starts directly with a move after Fore.
            contours(itertools.chain([row], lines), pen, quadratic)
        elif row.startswith("Refer:"):
            parts = row.split()
            refs.append((int(parts[1]), tuple(map(float, parts[4:10]))))
    return gid, (name, code, width, pen, refs)


def read_sfd():
    info = {}
    records = {}
    lines = iter(open("/input", encoding="utf-8", errors="replace"))
    if not next(lines).startswith("SplineFontDB:"):
        raise ValueError("Expected a FontForge SplineFontDB source")
    quadratic = False
    for line in lines:
        key, _, value = line.strip().partition(": ")
        if key == "Layer" and value.startswith("1 "):
            quadratic = value.split()[1] == "1"
        if key in ("Order2", "Ascent", "Descent", "FamilyName", "FullName",
                   "Weight", "FontName", "Version", "Copyright"):
            info[key] = value
        if key != "StartChar":
            continue
        order2 = quadratic or info.get("Order2") == "1"
        gid, glyph = read_glyph(lines, value, len(records), order2)
        records[gid] = glyph
    info["Description"] = "FontForge foreground outlines and components. Other layers, hints, anchors, kerning and layout rules are omitted."
    return info, records, (1, 0, 0, 1, 0, 0)


def replay(records, key, pen, active, budget):
    if key in active or len(active) >= 24:
        raise ValueError("Circular or deeply nested glyph")
    _, _, _, drawing, refs = records[key]
    # Depth alone does not bound wide, repeated component graphs.
    budget[0] -= 1 + len(drawing.value)
    if budget[0] < 0:
        raise ValueError("Glyph expansion exceeds the preview budget")
    drawing.replay(pen)
    for target, matrix in refs:
        replay(records, target, TransformPen(pen, matrix), active | {key}, budget)


def build(info, records, matrix):
    asc = int(info.get("Ascent", 800))
    desc = int(info.get("Descent", 200))
    if not 16 <= asc + desc <= 16384 or not 1 <= len(records) <= 65534:
        raise ValueError("Unsupported font size or glyph count")
    fb = FontBuilder(asc + desc, isTTF=False)
    strings = {".notdef": T2CharStringPen(0, None).getCharString()}
    widths = {".notdef": (0, 0)}
    cmap = {}
    budget = [2_000_000]
    for index, (key, (name, code, width, _, _)) in enumerate(records.items()):
        label = ".notdef" if name == ".notdef" else "g%d" % index
        pen = T2CharStringPen(width, None)
        replay(records, key, TransformPen(pen, matrix), set(), budget)
        strings[label] = pen.getCharString()
        widths[label] = (max(0, width), 0)
        if code < 0:
            text = agl.toUnicode(name)
            code = ord(text) if len(text) == 1 else -1
        if 0 <= code <= 0x10FFFF and not 0xD800 <= code <= 0xDFFF and label != ".notdef":
            cmap.setdefault(code, label)
    if not cmap:
        raise ValueError("No Unicode glyph mappings in this source")
    fb.setupGlyphOrder(list(strings))
    fb.setupCharacterMap(cmap)
    fb.setupCFF("Preview", {}, strings, {})
    fb.setupHorizontalMetrics(widths)
    fb.setupHorizontalHeader(ascent=asc, descent=-desc)
    fields = {1: "FamilyName", 2: "Weight", 4: "FullName", 5: "Version",
              6: "FontName", 0: "Copyright", 10: "Description"}
    fb.setupNameTable({i: str(info[k])[:4096] for i, k in fields.items() if info.get(k)})
    fb.setupOS2(sTypoAscender=asc, sTypoDescender=-desc,
                usWinAscent=asc, usWinDescent=desc)
    fb.setupPost()
    fb.font.recalcTimestamp = False
    fb.font["head"].created = fb.font["head"].modified = 2082844800
    data = io.BytesIO()
    fb.save(data)
    sys.stdout.buffer.write(data.getvalue())


try:
    kind = sys.argv[1]
    build(*(read_sfd() if kind == "sfd" else read_type1(kind)))
except Exception as error:
    sys.exit("Cannot read font outlines: " + str(error)[:300])
