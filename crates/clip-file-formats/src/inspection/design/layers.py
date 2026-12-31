# Full viewer only. SQLite and keyed archives stay inside the existing sandbox.
# Project only typed geometry, local IDs and display values. Never unarchive objects.
FULL_LAYERS = sys.argv[1:] == ["layers"]
CONTAINER = "versionSpecifiContainer"


def pro_geometry(db, attributes):
    remaining = 6 << 20
    for key, layer, value in db.execute(
            "SELECT key,layer_id,value FROM layer_info WHERE key IN "
            "('position','size','scale','angle','backingScale','styles-data','shape-shapeData','text-stringData') "
            "AND typeof(value)='blob' AND length(value)<=1048576 LIMIT 32768"):
        remaining -= len(value)
        if remaining < 0:
            break
        attributes.setdefault(layer, {})[key] = value


def point(attrs, key, default=None):
    data = attrs.get(key, b"")
    if len(data) == 28 and data[:8] in (b"4-tPtPTP", b"4-tPzSTP"):
        x, y = struct.unpack_from(">dd", data, 12)
        if abs(x) <= 1e7 and abs(y) <= 1e7:
            return x, y
    return default


def shape_paths(data):
    paths = []
    for wrapper in json.loads(data)[CONTAINER]["pathCodableWrappers"]:
        for path in wrapper[CONTAINER]["shapePathUnkeyedContainer"]:
            item = path[CONTAINER]
            if item.get("isVisible", 1):
                bezier = item["backingStorage"][CONTAINER]["bezierPath"]
                paths.append(bezier[CONTAINER]["dataFromCGPath"])
    return paths[:64]


def rgba(channels):
    if len(channels) == 2:
        gray, alpha = channels
        return [gray, gray, gray, alpha]
    r, g, b, a = channels
    return [float(v) for v in (r, g, b, a)]


def shape_fill(data):
    for _, style in json.loads(data)[1]["f"]:
        if not style.get("V", 1) or not style.get("E", 1):
            continue
        fill = dict(color=rgba(style["c"][1]["c"]))
        if style.get("fT") == 1:
            fill.update(start=style["gSP"], end=style["gEP"],
                        stops=[(rgba(c), t) for _, (c, t) in style["g"][1]["s"][:16]])
        return fill


def plain_text(data):
    import plistlib
    encoded = json.loads(data)[CONTAINER]["stringNSCodingData"]
    archive = plistlib.loads(base64.b64decode(encoded, validate=True), fmt=plistlib.FMT_BINARY)
    objects = archive["$objects"]
    root = objects[archive["$top"]["root"].data]
    text = objects[root["NSString"].data]
    if isinstance(text, dict):
        text = text["NS.string"]
    if isinstance(text, str):
        return text[:4096]


def pro_entry(identifier, parent, kind, attrs):
    flags = attrs.get("flags", b"")
    bits = flags[12] if flags.startswith(b"4-tP46IU") and len(flags) > 12 else 1
    opacity = attrs.get("opacity", b"")
    alpha = int.from_bytes(opacity[12:14], "little") if opacity.startswith(b"4-tPcpOL") else 100
    entry = dict(id=str(identifier), parent=parent, group=kind == 4, visible=bool(bits & 1),
                 opacity=min(100, alpha), center=point(attrs, "position"), size=point(attrs, "size"),
                 scale=point(attrs, "scale", [1, 1]))
    try:
        if kind == 3:
            entry.update(paths=shape_paths(attrs["shape-shapeData"]), fill=shape_fill(attrs["styles-data"]))
        elif kind == 2:
            entry["text"] = plain_text(attrs["text-stringData"])
        backing = attrs.get("backingScale", b"")
        if backing.startswith(b"4-tPlFTP") and len(backing) == 20:
            entry["backing"], = struct.unpack_from(">d", backing, 12)
        angle = attrs.get("angle", b"")
        if angle.startswith(b"4-tPlFTP") and len(angle) == 20:
            entry["angle"], = struct.unpack_from(">d", angle, 12)
        # Reject non-finite numeric values instead of poisoning the entire packet.
        json.dumps(entry, allow_nan=False)
    except (KeyError, ValueError, TypeError, IndexError, AttributeError, OverflowError, RecursionError):
        return dict(id=str(identifier), parent=parent, visible=bool(bits & 1))
    return entry


def classic_pair(value):
    try:
        x, y = value.strip("{}").split(",")
        if abs(float(x)) <= 1e7 and abs(float(y)) <= 1e7:
            return float(x), float(y)
    except (ValueError, AttributeError):
        pass


def classic_entry(layer, parent, kind, attrs):
    opacity = attrs.get("Opacity", 100)
    return dict(id=str(layer), parent=parent, group=kind == "group", mask=kind == "mask.bitmap",
                bitmap=kind in ("bitmap", "mask.bitmap"), origin=classic_pair(attrs.get("Origin")),
                visible=attrs.get("IsVisible", 1) not in (0, "0"),
                opacity=max(0, min(100, opacity)) if isinstance(opacity, (int, float)) else 100)


def layer_order(d):
    # Indices are local to the parent. Keep a group and its children together
    # even if the SQL rows were interleaved, and tolerate cycles and orphans.
    children = {}
    for i, entry in enumerate(d.layers):
        children.setdefault(entry["parent"], []).append(i)
    order = []
    seen = set()
    stack = list(reversed(range(len(d.layers)))) + children.get(None, [])[::-1]
    while stack:
        i = stack.pop()
        if i in seen:
            continue
        order.append(i)
        seen.add(i)
        stack.extend(reversed(children.pop(d.layers[i]["id"], [])))
    d.layers = [d.layers[i] for i in order]
    d.rows = [d.rows[i] for i in order]


def write_layers(d, z):
    if d.layers:
        layer_order(d)
    # The compressed bitmap records follow the manifest. Rust validates and
    # decodes them identically for archives and directory-backed packages.
    payload = bytearray()
    budget = min(12 << 20, (22 << 20) - sum(map(len, d.images.values())))
    for entry in d.layers:
        if not entry.get("bitmap") or not budget:
            continue
        key = "layers/" + entry["id"] + ".data"
        if key not in z.NameToInfo or z.getinfo(key).file_size > min(budget, d.remaining):
            continue
        try:
            blob = member(d, z, key)
        except (OSError, ValueError, zipfile.BadZipFile, NotImplementedError):
            continue
        entry["length"] = len(blob)
        payload.extend(blob)
        budget -= len(blob)
    header = dict(size=d.size, entries=d.layers)
    sys.stdout.buffer.write(json.dumps(header, allow_nan=False, separators=(",", ":")).encode() + b"\n")
    sys.stdout.buffer.write(payload)
