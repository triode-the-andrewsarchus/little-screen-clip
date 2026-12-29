# Appended to artwork_packet.py. The only input is a single pinned document.
import io
import zlib
from datetime import datetime, timezone


def affinity(d, f, ext):
    # The #Inf thumbnail pointer belongs to the current save. A signature scan
    # can accidentally select a placed picture or an older undo revision.
    magic, version, flags, kind, info, fat, thumb, _, _, date, revision, _ = struct.unpack(
        "<4sHH4s4s5QII", f.read(64))
    if (magic != b"\0\xffKA" or info != b"#Inf" or kind != b"nsrP"
            or not 7 <= version <= 12 or flags & 3):
        raise ValueError("Unsupported Affinity document header")
    d.title = "Affinity " + {"afphoto": "Photo", "afdesign": "Designer", "afpub": "Publisher"}[ext]
    d.summary = f"Container v{version} · revision {revision}"
    d.row("Document", d.title, d.summary, 0)
    if 0 < date < 253402300800:
        d.row("Document timestamp", datetime.fromtimestamp(date, timezone.utc).isoformat(), sheet=0)
    f.seek(fat)
    tag, previous, _, _, _, _, files, _, _, dirs, _ = struct.unpack("<4s5Q3IHB", f.read(59))
    if tag not in (b"#FAT", b"#FT2", b"#FT3", b"#FT4"):
        raise ValueError("Missing Affinity document index")
    d.row("Current index", f"{files} entries · {dirs} folders",
          f"{tag.decode()} at byte {fat}\nEarlier save available: {'yes' if previous else 'no'}", 0)
    if thumb:
        affinity_preview(d, f, thumb)


def affinity_preview(d, f, thumb):
    if thumb > os.fstat(f.fileno()).st_size - 29:
        d.limited = True
        return
    f.seek(thumb)
    tag, count, block, offset, _, length, _ = struct.unpack("<8s5IB", f.read(29))
    if (tag != b"\xff" * 4 + b"Thmb" or not count or offset < 29 or length > 16 << 20
            or offset + length > 16 + block):
        d.limited = True
        return
    f.seek(thumb + offset)
    png = f.read(length)
    if len(png) != length or length < 24 or not png.startswith(b"\x89PNG\r\n\x1a\n"):
        d.limited = True
        return
    width, height = struct.unpack_from(">II", png, 16)
    d.preview(0, png)
    d.row("Saved thumbnail", f"{width} × {height} px", "Dimensions of the embedded PNG preview", 0)


def pixlr(d, f):
    # Legacy Pixlr uses a single zlib stream with big-endian layer records.
    decoder = zlib.decompressobj()
    raw = decoder.decompress(f.read((64 << 20) + 1), 128 << 20)
    if not decoder.eof or decoder.unused_data:
        raise ValueError("Incomplete or oversized Pixlr stream")
    version, mode, width, height, count = struct.unpack_from(">HHIIH", raw)
    if version not in (1, 2, 3) or mode > 2 or not (0 < width <= 32768 and 0 < height <= 32768 and 0 < count <= 8192):
        raise ValueError("Unsupported Pixlr header")
    d.title = "Pixlr"
    d.summary = f"{width} × {height} px · {count} layer{'s' if count != 1 else ''}"
    d.row("Canvas", d.summary, f"PXD v{version} · color mode {mode}", 0)
    cursor = pixlr_layers(d, raw, count, 18 if version == 3 else 14)
    if cursor < len(raw):
        pixlr_composite(d, raw, cursor, version, mode, width, height)


def pixlr_layers(d, raw, count, cursor):
    for i in range(count):
        size, chars = struct.unpack_from(">IH", raw, cursor)
        end = cursor + 4 + size
        start = cursor + 6 + chars
        if end > len(raw) or start + 20 > end:
            raise ValueError("Truncated Pixlr layer")
        name = raw[cursor+6:start].decode("utf-8", "replace")
        kind, x, y, w, h, opacity, visible, blend = struct.unpack_from(">BiiIIBBB", raw, start)
        label = {0: "Bitmap", 1: "Text", 2: "Shape"}.get(kind, "Layer")
        if not visible:
            label += " · hidden"
        detail = f"Position {x}, {y} · {w} × {h} px\nOpacity {opacity}% · blend mode {blend}"
        d.row(name or f"Layer {i+1}", label, detail, 0)
        cursor = end
    return cursor


def pixlr_composite(d, raw, cursor, version, mode, width, height):
    if version == 3:
        offset, = struct.unpack_from(">I", raw, 14)
    else:
        length, = struct.unpack_from(">I", raw, cursor)
        offset = cursor + 4
        if length != len(raw) - offset:
            raise ValueError("Incorrect Pixlr composite size")
    if offset < cursor or len(raw) - offset != 4 * width * height or mode != 0:
        d.limited = True
        return
    from PIL import Image
    image = Image.frombytes("RGBA", (width, height), raw[offset:], "raw", "ARGB")
    scaled_preview(d, image)


def scaled_preview(d, image):
    image.thumbnail((1440, 1440))
    target = io.BytesIO()
    image.convert("RGBA").save(target, format="PNG")
    d.preview(0, target.getvalue())


def picture(d, data):
    if data.startswith((b"II*\0", b"MM\0*")):
        from PIL import Image
        with Image.open(io.BytesIO(data), formats=["TIFF"]) as image:
            if image.width * image.height > 32 << 20:
                raise ValueError("Oversized Quick Look image")
            scaled_preview(d, image)
    else:
        d.preview(0, data)


def member(d, z, name):
    # Some classic PXM writers leave the central CRC at zero but do supply
    # a checksum in the matching local header. Keep zipfile's verification.
    entry = z.getinfo(name)
    if entry.file_size > 16 << 20 or entry.compress_size > 32 << 20:
        raise ValueError("Oversized Pixelmator entry")
    if entry.CRC == 0 and entry.compress_type == zipfile.ZIP_STORED and not entry.flag_bits & 8:
        z.fp.seek(entry.header_offset)
        header = z.fp.read(30)
        if header[:4] == b"PK\x03\x04":
            entry.CRC, = struct.unpack_from("<I", header, 14)
    return d.entry(z, name)


def pro_dimensions(db):
    size = db.execute("SELECT value FROM document_info WHERE key='size' LIMIT 1").fetchone()
    dimensions = ""
    if size and isinstance(size[0], bytes) and len(size[0]) >= 28 and size[0].startswith(b"4-tPzSDB"):
        width, height = struct.unpack_from("<QQ", size[0], 12)
        dimensions = f"{width} × {height} px · "
    return dimensions


def pro_layers(d, db):
    dimensions = pro_dimensions(db)
    attributes = {}
    for layer, key, value in db.execute(
            "SELECT layer_id, key, value FROM layer_info "
            "WHERE key IN ('name','flags','opacity') AND length(value)<=4096 LIMIT 24576"):
        if isinstance(value, bytes) and len(value) >= 14:
            attributes.setdefault(layer, {})[key] = value
    for layer, kind, parent, position in db.execute(
            "SELECT id, type, substr(parent_identifier,1,128), index_at_parent "
            "FROM document_layers ORDER BY index_at_parent LIMIT 8193"):
        attrs = attributes.get(layer, {})
        name = attrs.get("name", b"")
        label = ""
        if name.startswith(b"4-tPnrtS") and len(name) >= 16:
            length, = struct.unpack_from("<I", name, 12)
            label = name[16:16+length].decode("utf-8", "replace").strip("\0")
        description = {1: "Bitmap", 2: "Text", 3: "Vector", 4: "Group"}.get(kind, "Layer")
        flags = attrs.get("flags", b"")
        if len(flags) >= 13 and flags.startswith(b"4-tP46IU") and not flags[12] & 1:
            description += " · hidden"
        opacity = attrs.get("opacity", b"")
        detail = f"Layer {layer} · position {position}\nParent: {parent or 'Canvas'}"
        if opacity.startswith(b"4-tPcpOL"):
            detail += f"\nOpacity {int.from_bytes(opacity[12:14], 'little')}%"
        d.row(label or f"Layer {layer}", description, detail, 0)
    return dimensions


def classic_layers(d, db):
    size = db.execute("SELECT value FROM document_info WHERE name='PTImageIOFormatDocumentSizeInfoKey' AND length(value)<=128 LIMIT 1").fetchone()
    dimensions = ""
    if size and isinstance(size[0], str):
        parts = size[0].strip("{}").split(",")
        if len(parts) == 2:
            dimensions = f"{parts[0].strip()} × {parts[1].strip()} px · "
    attributes = {}
    for layer, key, value in db.execute(
            "SELECT layer_uuid, name, value FROM layer_info "
            "WHERE typeof(value)='text' AND length(value)<=4096 AND length(layer_uuid)<=256 "
            "AND name IN ('PTImageIOFormatLayerNameInfoKey','PTImageIOFormatLayerOriginInfoKey',"
            "'PTImageIOFormatLayerSizeInfoKey') LIMIT 24576"):
        field = key.removeprefix("PTImageIOFormatLayer").removesuffix("InfoKey")
        attributes.setdefault(layer, {})[field] = value
    for layer, kind, parent, position in db.execute(
            "SELECT substr(layer_uuid,1,256), substr(type,1,256), substr(parent_uuid,1,256), index_at_parent "
            "FROM document_layer ORDER BY index_at_parent LIMIT 8193"):
        attrs = attributes.get(layer, {})
        description = str(kind).removeprefix("com.pixelmatorteam.pixelmator.layer.")
        detail = f"Position {position} · parent {parent or 'Canvas'}"
        for field in ("Origin", "Size"):
            if field in attrs:
                detail += f"\n{field}: {attrs[field]}"
        d.row(attrs.get("Name") or layer, description, detail, 0)
    return dimensions


def pixelmator(d, f):
    with zipfile.ZipFile(f) as z:
        if len(z.infolist()) > 65536:
            raise ValueError("Too many Pixelmator entries")
        names = set(z.namelist())
        pro = "metadata.info" in names
        key = "metadata.info" if pro else "document/info"
        if key not in names or len(names) != len(z.infolist()):
            raise ValueError("Missing or ambiguous Pixelmator metadata")
        data = member(d, z, key)
        if not data.startswith(b"SQLite format 3\0"):
            raise ValueError("Unknown Pixelmator database")
        db = sqlite3.connect(":memory:")
        db.deserialize(data)
        db.execute("PRAGMA trusted_schema=OFF")
        db.execute("PRAGMA query_only=ON")
        db.setlimit(sqlite3.SQLITE_LIMIT_LENGTH, 16 << 20)
        d.title = "Pixelmator Pro" if pro else "Pixelmator Classic"
        d.row("Canvas", d.title, "Layer records from " + key, 0)
        dimensions = pro_layers(d, db) if pro else classic_layers(d, db)
        count = len(d.rows) - 1
        d.limited |= count > 8192
        d.summary = f"{dimensions}{count} layer{'s' if count != 1 else ''}"
        for picture_name in ("Preview.tiff", "Thumbnail.webp", "Thumbnail.tiff", "Thumbnail.png", "Icon.webp", "Icon.tiff"):
            path = "QuickLook/" + picture_name
            if path not in names:
                continue
            try:
                picture(d, member(d, z, path))
            except (OSError, ValueError, zipfile.BadZipFile, ImportError):
                d.limited = True
                continue
            if d.images:
                d.row("Saved preview", picture_name, path, 0)
                break


def design():
    d = Drawing()
    d.page("Canvas")
    ext = sys.argv[1]
    with open("/input", "rb") as f:
        prefix = f.read(8)
        f.seek(0)
        if ext in ("afdesign", "afphoto", "afpub"):
            affinity(d, f, ext)
        elif prefix.startswith((b"PK\x03\x04", b"PXMDMETA")):
            pixelmator(d, f)
        elif ext == "pxd" and prefix.startswith(b"\x78"):
            pixlr(d, f)
        else:
            raise ValueError("Unrecognized image document")
    d.emit()


try:
    design()
except Exception as error:
    sys.exit(f"Cannot inspect design: {str(error)[:450]}")
