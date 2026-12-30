# Appended to artwork_packet.py. The only input is a single pinned document.
import io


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
    with open("/input", "rb") as f:
        pixelmator(d, f)
    d.emit()


try:
    design()
except Exception as error:
    sys.exit(f"Cannot inspect design: {str(error)[:450]}")
