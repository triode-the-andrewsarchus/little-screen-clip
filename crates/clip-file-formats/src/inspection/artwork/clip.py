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


def layers(d, db):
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
    layers(d, db)
    d.summary += f" · {len(d.rows)-1} layer records"


try:
    drawing = Drawing()
    clip(drawing)
    drawing.emit()
except (ValueError, sqlite3.Error, struct.error) as exc:
    sys.exit(str(exc))
