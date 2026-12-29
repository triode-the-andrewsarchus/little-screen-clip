"""Passive Clip Studio, Sketch and IDML readers in the pinned-input sandbox."""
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
                    sheets=self.sheets, rows=self.rows, limited=self.limited)
        out = sys.stdout.buffer
        out.write(json.dumps(data, ensure_ascii=False, allow_nan=False).encode() + b"\n")
        for image in self.images.values():
            out.write(image)


def clip_database(f):
    if f.read(8) != b"CSFCHUNK":
        raise ValueError("Missing Clip Studio header")
    size = os.fstat(f.fileno()).st_size
    f.seek(24)
    for _ in range(65536):
        kind, length = struct.unpack(">8sQ", f.read(16))
        if not kind.startswith(b"CHNK") or length > size - f.tell():
            raise ValueError("Invalid Clip Studio chunk")
        if kind == b"CHNKSQLi":
            if length > 128 << 20:
                raise ValueError("Clip Studio database exceeds 128 MiB")
            return f.read(length)
        f.seek(length, 1)
    raise ValueError("Missing Clip Studio database")


def clip(d):
    db = sqlite3.connect(":memory:")
    with open("/input", "rb") as f:
        db.deserialize(clip_database(f))
    db.execute("PRAGMA trusted_schema=OFF")
    db.execute("PRAGMA query_only=ON")
    db.setlimit(sqlite3.SQLITE_LIMIT_LENGTH, 20 << 20)
    width, height, dpi = db.execute("SELECT CanvasWidth, CanvasHeight, CanvasResolution FROM Canvas LIMIT 1").fetchone()
    d.title = "Clip Studio Paint"
    d.summary = f"{width:g} × {height:g} px · {dpi:g} dpi"
    d.page("Canvas")
    d.row("Canvas", d.summary, "Saved canvas preview", 0)
    tables = {r[0].lower() for r in db.execute("SELECT name FROM sqlite_schema WHERE type='table' LIMIT 512")}
    if "canvaspreview" in tables:
        for (image,) in db.execute("SELECT ImageData FROM CanvasPreview WHERE length(ImageData) <= 16777216 LIMIT 1"):
            d.preview(0, image)
    columns = {row[1] for row in db.execute("PRAGMA table_info(Layer)")}
    wanted = [s for s in ("LayerName", "LayerVisibility", "LayerOpacity", "LayerFolder", "LayerComposite") if s in columns]
    if "LayerName" in wanted:
        for values in db.execute(f"SELECT {','.join(wanted)} FROM Layer LIMIT 12001"):
            layer = dict(zip(wanted, values))
            name = layer.pop("LayerName") or "Unnamed layer"
            label = "Group" if layer.get("LayerFolder") else "Layer"
            if layer.get("LayerVisibility") == 0:
                label += " · hidden"
            d.row(name, label, "\n".join(f"{k}  {v}" for k, v in layer.items()), 0)
    d.summary += f" · {len(d.rows)-1} layer records"


def rgb(c):
    return [max(0, min(255, round(255 * c[k]))) for k in ("red", "green", "blue")]


def sketch_layer(d, layer, sheet, x, y, path):
    frame = layer.get("frame", {})
    x += frame.get("x", 0)
    y += frame.get("y", 0)
    w, h = frame.get("width", 0), frame.get("height", 0)
    name = layer.get("name", "Layer")
    kind = layer.get("_class", "Layer")
    detail = f"{path} / {name}\n{x:g}, {y:g} · {w:g} × {h:g}"
    style = layer.get("style", {})
    font = style.get("textStyle", {}).get("encodedAttributes", {}).get("MSAttributedStringFontAttribute", {}).get("attributes", {})
    if font.get("name"):
        d.fonts.add(font["name"])
    if kind == "text":
        detail += "\n" + layer.get("attributedString", {}).get("string", "")
    color = next((rgb(f["color"]) for f in style.get("fills", []) if f.get("isEnabled", True) and "color" in f), None)
    if not layer.get("isVisible", True):
        kind += " · hidden"
    d.row(name, kind, detail, sheet, [x,y,w,h], color)
    for child in layer.get("layers", []):
        sketch_layer(d, child, sheet, x, y, (path + " / " + name)[-512:])


def sketch_page(d,z,key,keys):
    page = json.loads(d.entry(z, key))
    sheet = d.page(page.get("name", key))
    d.row(d.sheets[sheet], "Page", key, sheet)
    for layer in page.get("layers", []):
        sketch_layer(d, layer, sheet, 0, 0, d.sheets[sheet])
        for prefix in ("previews/", "artboards/"):
            path = prefix + layer.get("do_objectID", "") + ".png"
            if path in keys and layer.get("_class") == "artboard":
                art = d.page(layer["name"])
                d.row(layer["name"], "Saved artboard", path, art)
                d.preview(art, d.entry(z, path))
                break


def sketch(d, z):
    meta = json.loads(d.entry(z, "meta.json"))
    document = json.loads(d.entry(z, "document.json"))
    d.title = "Sketch"
    d.fonts.update(f for f in meta.get("fonts", []) if isinstance(f, str))
    for c in document.get("swatches", {}).get("objects", []):
        d.swatches[c["name"]] = rgb(c["value"])
    for i, c in enumerate(document.get("assets", {}).get("colors", [])):
        d.swatches[f"Color {i+1}"] = rgb(c)
    keys = {i.filename for i in z.infolist()}
    pages = [p["_ref"].removesuffix(".json")+".json" for p in document.get("pages", [])]
    pages = pages or sorted(k for k in keys if k.startswith("pages/") and k.endswith(".json"))
    for key in pages:
        sketch_page(d,z,key,keys)
    if "previews/preview.png" in keys:
        d.preview(0, d.entry(z, "previews/preview.png"))
    count = sum(kind.partition(" · ")[0] == "artboard" for _,kind,_,_ in d.rows)
    d.summary = f"{len(pages)} pages · {count} artboards · {len(d.fonts)} fonts · {len(d.swatches)} colors"


def tag(node):
    return node.tag.split("}")[-1]


def numbers(raw):
    return list(map(float, raw.split()))


IDENTITY = (1, 0, 0, 1, 0, 0)


def transformed_items(root):
    """Accumulate each parent transform once, including nested groups."""
    stack = [(root, IDENTITY)]
    while stack:
        item, transform = stack.pop()
        if "ItemTransform" in item.attrib:
            a, b, c, d, tx, ty = transform
            e, f, g, h, x, y = numbers(item.get("ItemTransform"))
            transform = (a*e + c*f, b*e + d*f, a*g + c*h, b*g + d*h,
                         a*x + c*y + tx, b*x + d*y + ty)
        yield item, transform
        stack.extend((child, transform) for child in reversed(item))


def frame_bounds(node, transform):
    a, b, c, d, tx, ty = transform
    if "GeometricBounds" in node.attrib:
        top, left, bottom, right = numbers(node.get("GeometricBounds"))
        points = [(left, top), (left, bottom), (right, top), (right, bottom)]
    else:
        points = [numbers(p.get("Anchor")) for p in node.iter() if tag(p) == "PathPointType" and p.get("Anchor")]
    if not points:
        return None
    xs = [x*a + y*c + tx for x, y in points]
    ys = [x*b + y*d + ty for x, y in points]
    return [min(xs), min(ys), max(xs)-min(xs), max(ys)-min(ys)]


def spread(d, xml, path, stories, colors):
    kind = "Master" if path.startswith("MasterSpreads/") else "Spread"
    name = next((p.get("Name") for p in xml.iter() if p.get("Name") and tag(p) in ("Spread", "MasterSpread")), None)
    sheet = d.page(f"{kind} {name or len(d.sheets)+1}")
    d.row(d.sheets[sheet], kind, path, sheet)
    for item, transform in transformed_items(xml):
        role = tag(item)
        if role == "Link":
            uri = urllib.parse.unquote(item.get("LinkResourceURI", ""))
            d.row(uri.removeprefix("file:"), "Linked asset", uri, sheet)
        elif role in ("Page", "Rectangle", "TextFrame", "Oval", "Polygon", "GraphicLine"):
            bounds = frame_bounds(item, transform)
            title = item.get("Name") or item.get("Self", role)
            detail = stories.get(item.get("ParentStory"), "")
            if bounds:
                detail += "\nBounds (pt) · " + "  ".join(f"{n:.2f}" for n in bounds)
            d.row(title, role, detail, sheet, bounds, colors.get(item.get("FillColor")))


def resources(d, xml, colors):
    for item in xml.iter():
        if tag(item) == "Font":
            d.fonts.add(item.get("FullName") or item.get("Name") or item.get("Self", "Font"))
        if tag(item) != "Color":
            continue
        v = numbers(item.get("ColorValue", ""))
        space = item.get("Space")
        color = None
        if space == "RGB" and len(v) == 3:
            color = [round(max(0,min(255,x))) for x in v]
        if space == "CMYK" and len(v) == 4:
            color = [max(0,min(255, round(255 * (1-x/100) * (1-v[3]/100)))) for x in v[:3]]
        name = item.get("Name", item.get("Self", "Color"))
        if color:
            colors[item.get("Self", name)] = color
            d.swatches[name] = color
        else:
            d.row(name, "Color", f"{space} {v}")


def idml_resources(d,z,keys):
    stories, colors = {}, {}
    for path in sorted(keys):
        if path in ("Resources/Fonts.xml", "Resources/Graphic.xml"):
            resources(d, ET.fromstring(d.entry(z, path)), colors)
        if path.startswith("Stories/") and path.endswith(".xml"):
            xml = ET.fromstring(d.entry(z, path))
            key = next((s.get("Self") for s in xml.iter() if tag(s) == "Story" and s.get("Self")), path)
            stories[key] = "".join("\n" if tag(n) == "Br" else n.text or ""
                                   for n in xml.iter() if tag(n) in ("Content", "Br"))[:32768]
    return stories, colors


def xmp_preview(d,z,keys):
    if "META-INF/metadata.xml" in keys:
        xml = ET.fromstring(d.entry(z,"META-INF/metadata.xml"))
        for item in xml.iter():
            if tag(item) == "image" and item.text:
                d.preview(0, base64.b64decode(item.text))
                break


def idml(d, z):
    design = ET.fromstring(d.entry(z, "designmap.xml"))
    keys = {i.filename for i in z.infolist()}
    stories, colors = idml_resources(d,z,keys)
    order = [n.get("src") for n in design if tag(n) in ("Spread","MasterSpread") and n.get("src")]
    paths = [k for k in keys if k.startswith(("Spreads/", "MasterSpreads/")) and k.endswith(".xml")]
    order += sorted(set(paths).difference(order))
    for path in sorted(dict.fromkeys(order), key=lambda p:p.startswith("MasterSpreads/")):
        spread(d, ET.fromstring(d.entry(z,path)), path, stories, colors)
    for name, text in stories.items():
        d.row(name, "Story", text)
    for layer in design.iter():
        if tag(layer) == "Layer":
            d.row(layer.get("Name"), "Layer", layer.get("Self"))
    xmp_preview(d,z,keys)
    pages = sum(row[1] == "Page" for row in d.rows)
    d.title = "InDesign · IDML"
    d.summary = f"{pages} pages including masters · {len(stories)} stories · {len(d.fonts)} fonts · frame bounds in points"


def main(ext):
    d = Drawing()
    if ext == "clip":
        clip(d)
    else:
        with zipfile.ZipFile("/input") as z:
            if len(z.infolist()) > 20000:
                raise ValueError("Too many design package entries")
            (sketch if ext == "sketch" else idml)(d, z)
    d.emit()


try:
    main(sys.argv[1])
except (KeyError, ValueError, sqlite3.Error, ET.ParseError, struct.error, zipfile.BadZipFile) as exc:
    sys.exit(str(exc))
