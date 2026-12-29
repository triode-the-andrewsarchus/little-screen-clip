"""Data-only package metadata. Run inside the existing isolated inventory worker."""
import struct
import zipfile
import xml.etree.ElementTree as ET


def xml_nodes(data):
    if data.lstrip().startswith(b"<"):
        for node in ET.fromstring(data).iter():
            yield node.tag, {k.split("}")[-1]: v for k, v in node.items()}
        return
    yield from binary_xml(data)


def android_strings(chunk, header):
    count, _, flags, start = struct.unpack_from("<4I", chunk, 8)
    if count > 65536 or header + 4 * count > start:
        raise ValueError("Invalid Android string index")

    def at(index):
        if index == 0xffffffff:
            return ""
        if index >= count:
            raise ValueError("Bad Android string index")
        pos = start + struct.unpack_from("<I", chunk, header + 4 * index)[0]
        if flags & 256:
            pos += 2 if chunk[pos] & 128 else 1  # skip UTF-16 length
            n = chunk[pos]
            pos += 1
            if n & 128:
                n = (n & 127) << 8 | chunk[pos]
                pos += 1
            return chunk[pos:pos + min(n, 4096)].decode(errors="replace")
        n = struct.unpack_from("<H", chunk, pos)[0]
        pos += 2
        if n & 32768:
            n = (n & 32767) << 16 | struct.unpack_from("<H", chunk, pos)[0]
            pos += 2
        return chunk[pos:pos + min(2 * n, 8192)].decode("utf-16-le", errors="replace")
    return at


def android_tag(chunk, offset, string):
    _, name, start, stride, count = struct.unpack_from("<IIHHH", chunk, offset)
    if count > 256 or stride < 20 or offset + start + count * stride > len(chunk):
        raise ValueError("Invalid Android attributes")
    attrs = {}
    for i in range(count):
        key, raw, kind, value = struct.unpack_from("<II3xBI", chunk, offset + start + stride * i + 4)
        if raw != 0xffffffff or kind == 3:
            text = string(value if raw == 0xffffffff else raw)
        elif kind == 1:
            text = f"@0x{value:08x}"
        elif kind == 18:
            text = str(bool(value))
        else:
            text = str(value)
        attrs[string(key)] = text
    return string(name), attrs


def binary_xml(data):
    kind, pos, end = struct.unpack_from("<HHI", data)
    if kind != 3 or end > len(data) or pos < 8:
        raise ValueError("Invalid Android binary XML")
    seen = 0
    string = None
    while pos < end:
        kind, header, size = struct.unpack_from("<HHI", data, pos)
        if not 8 <= header <= size <= end - pos or seen >= 65536:
            raise ValueError("Invalid Android XML block")
        chunk = data[pos:pos + size]
        if kind == 1:
            string = android_strings(chunk, header)
        elif kind == 0x102 and string:
            yield android_tag(chunk, header, string)
        pos += size
        seen += 1


def apk(inv, read, names):
    nodes = xml_nodes(read("AndroidManifest.xml"))
    root, fields = next(nodes, (None, {}))
    if root != "manifest":
        raise ValueError("Missing Android manifest")
    inv.field("Name", fields.get("package"))
    for key in ("versionCode", "versionName", "compileSdkVersion"):
        inv.field(key, fields.get(key))
    for tag, fields in nodes:
        if tag in ("uses-sdk", "application"):
            for key, value in fields.items():
                inv.field(key, value)
        elif tag.startswith("uses-") or tag in ("permission", "service", "activity", "receiver", "provider"):
            inv.field(tag, fields.get("name"))
    # Resource IDs can refer to adaptive XML icons. Only show a candidate,
    # never claim an unrelated bundled picture is the launcher.
    candidates = [key for key in names if key.startswith(("res/mipmap", "res/drawable"))
                  and key.rsplit("/", 1)[-1].split(".")[0] in ("ic_launcher", "icon", "app_icon", "ic_launcher_round")]
    return sorted(candidates, key=lambda s: ("round" in s, -s.count("x"), s))


def java(inv, read, names):
    if "META-INF/MANIFEST.MF" in names:
        text = read("META-INF/MANIFEST.MF").decode(errors="replace").replace("\r\n", "\n")
        for line in text.replace("\n ", "").split("\n\n", 1)[0].splitlines():
            key, _, value = line.partition(": ")
            inv.field("Name" if key == "Implementation-Title" else key, value)
    if not inv.fields:
        inv.field("Container", inv.ext.upper())
    for name in names:
        if name.lower().endswith((".jar", ".war", ".rar")):
            inv.field("Bundled dependency", name)
    return [s for s in names if s.lower().rsplit("/", 1)[-1] in ("icon.png", "logo.png")]


def extension(inv, read, names):
    manifest = json.loads(read("manifest.json"))
    if not isinstance(manifest, dict) or not manifest.get("manifest_version"):
        raise ValueError("Missing extension manifest")
    locale = f"_locales/{manifest.get('default_locale', 'en')}/messages.json"
    messages = json.loads(read(locale)) if locale in names else {}
    for label in ("name", "version", "description", "manifest_version", "author", "homepage_url"):
        value = str(manifest.get(label, ""))
        if value.startswith("__MSG_") and value.endswith("__"):
            value = messages.get(value[6:-2], {}).get("message", value)
        inv.field(label.capitalize(), value)
    for key in ("permissions", "optional_permissions", "host_permissions", "optional_host_permissions"):
        for item in manifest.get(key, []):
            inv.field(key, str(item))
    for script in manifest.get("content_scripts", []):
        for pattern in script.get("matches", []):
            inv.field("Injects into", str(pattern))
    icons = manifest.get("icons", {})
    if isinstance(icons, str):
        return [icons]
    return [icons[key] for key in sorted(icons, key=lambda s: int(s) if s.isdigit() else 0, reverse=True)]


def check_crx(f):
    magic, version, length = struct.unpack("<4sII", f.read(12))
    if magic != b"Cr24" or version not in (2, 3):
        raise ValueError("Unrecognized CRX header")
    if version == 2:
        length += struct.unpack("<I", f.read(4))[0]
    f.seek(length, 1)
    if f.read(4) != b"PK\x03\x04":
        raise ValueError("Missing CRX payload")


def application_icon(inv, read, names, candidates):
    # Optional artwork can be damaged independently of the package manifest.
    for candidate in candidates[:12]:
        path = candidate.lstrip("/")
        if path not in names or not path.lower().endswith((".png", ".webp")):
            continue
        try:
            data = read(path)
        except (ValueError, RuntimeError, OSError, zipfile.BadZipFile):
            inv.limited = True
            continue
        if data.startswith((b"\x89PNG\r\n\x1a\n", b"RIFF")):
            inv.icon = data
            inv.field("Icon candidate", path)
            return


def application(inv, f):
    if inv.ext == "crx":
        check_crx(f)
    windows = inv.ext in ("appx", "msix")
    with zipfile.ZipFile(f) as archive:
        names = {}
        for info in archive.infolist():
            if inv.remaining < 0 or len(inv.files) > 10000:
                inv.limited = True
                break
            path = info.filename.replace("\\", "/") if windows else info.filename
            key = inv.add(path, "Directory" if info.is_dir() else "File", info.file_size)
            if key:
                names[key] = info

        # Required metadata may be after the truncated display inventory.
        # Resolve exact paths through ZipFile’s existing directory index.
        for path in ("META-INF/MANIFEST.MF", "AndroidManifest.xml", "manifest.json"):
            if path in archive.NameToInfo:
                names[path] = archive.getinfo(path)
        if windows:
            windows_metadata(archive, names)

        def read(name):
            info = names.get(name)
            if info is None or info.file_size > 2 << 20 or info.compress_size > 4 << 20:
                raise ValueError("Missing or oversized package metadata")
            with archive.open(info) as stream:
                return stream.read((2 << 20) + 1)

        parser = {"apk": apk, "xpi": extension, "crx": extension,
                  "appx": windows_app, "msix": windows_app}.get(inv.ext, java)
        application_icon(inv, read, names, parser(inv, read, names))
