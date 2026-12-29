"""Data-only inspection of AppX/MSIX manifests and Cabinet folder metadata."""
import re


def windows_metadata(archive, names):
    # The manifest may follow thousands of assets or use different casing.
    manifest = None
    for info in archive.infolist():
        path = info.orig_filename.lower()
        if path == "appxmanifest.xml":
            if manifest is not None:
                raise ValueError("Duplicate or ambiguous AppxManifest.xml")
            manifest = info
        elif path == "appxsignature.p7x":
            names["AppxSignature.p7x"] = info
    if manifest is None:
        raise ValueError("Missing AppxManifest.xml")
    names["AppxManifest.xml"] = manifest


def windows_identity(inv, package):
    namespace = package.tag.removesuffix("Package")
    identities = package.findall(namespace + "Identity")
    if len(identities) != 1 or not all(identities[0].get(key) for key in ("Name", "Version", "Publisher")):
        raise ValueError("Missing Windows package identity")
    identity = identities[0]
    properties = package.find(namespace + "Properties")
    display = properties.findtext("{*}DisplayName", "").strip() if properties is not None else ""
    if not display or display.lower().startswith("ms-resource:"):
        inv.field("Name", identity.get("Name"))
        inv.field("Display resource", display)
    else:
        inv.field("Name", display)
        inv.field("Identity", identity.get("Name"))
    inv.field("Version", identity.get("Version"))
    inv.field("Architecture", identity.get("ProcessorArchitecture", "neutral"))
    inv.field("Publisher", identity.get("Publisher"))
    inv.field("Resource ID", identity.get("ResourceId"))
    if properties is not None:
        for key, label in (("PublisherDisplayName", "Publisher label"), ("Description", "Description"),
                           ("Framework", "Framework"), ("ResourcePackage", "Resource package")):
            inv.field(label, properties.findtext("{*}" + key))


def windows_requirements(inv, package):
    labels = {"PackageDependency": "Depends", "TargetDeviceFamily": "Device family",
              "DeviceCapability": "Device capability", "CustomCapability": "Custom capability"}
    for child in package.findall("{*}Dependencies/*"):
        tag = child.tag.rsplit("}", 1)[-1]
        fields = [child.get("Name", "")]
        for key, title in (("MinVersion", "minimum"), ("MaxVersionTested", "tested through"),
                           ("ProcessorArchitecture", "architecture"), ("Publisher", "publisher")):
            if child.get(key):
                fields.append(f"{title} {child.get(key)}")
        inv.field(labels.get(tag, tag), " · ".join(fields))
    for child in package.findall("{*}Capabilities/*"):
        namespace, _, kind = child.tag.rpartition("}")
        if "restrictedcapabilities" in namespace.split("/"):
            kind = "Restricted capability"
        inv.field(labels.get(kind, kind), child.get("Name"))
    for child in package.findall("{*}Resources/{*}Resource"):
        inv.field("Language", child.get("Language"))


def windows_logos(names, logos):
    # The base logo may only exist as a scale- or target-size-qualified asset.
    # Match the complete package path so another application's icon never wins.
    assets = {}
    for name in names:
        path = name.lower()
        if path.endswith(".png"):
            base = re.sub(r"\.(?:scale|targetsize)-[0-9]+(?:_[^/]*)?\.png$", ".png", path)
            assets.setdefault(base, []).append((base != path, name))
    result = []
    for logo in logos[:24]:
        key = logo.replace("\\", "/").lower().lstrip("/")
        result.extend(name for _, name in sorted(assets.get(key, ()))[:12])
    return result


def windows_app(inv, read, names):
    data = read("AppxManifest.xml")
    if b"<!DOCTYPE" in data.replace(b"\0", b""):
        raise ValueError("Windows manifest document types are unsupported")
    package = ET.fromstring(data)
    if package.tag not in (
        "{http://schemas.microsoft.com/appx/2010/manifest}Package",
        "{http://schemas.microsoft.com/appx/manifest/foundation/windows10}Package",
    ):
        raise ValueError("Unrecognized Windows package manifest")
    windows_identity(inv, package)
    signature = "AppxSignature.p7x" in names
    inv.field("Signature file", "Present · unverified" if signature else "Not listed")
    logos = []
    for app in package.findall("{*}Applications/{*}Application"):
        inv.field("Application", app.get("Id"))
        inv.field("Executable", app.get("Executable"))
        inv.field("Entry point", app.get("EntryPoint") or app.get("StartPage"))
        for visual in app.findall("{*}VisualElements"):
            for attr in ("Square150x150Logo", "Logo", "Square44x44Logo", "SmallLogo"):
                if visual.get(attr):
                    logos.append(visual.get(attr))
    windows_requirements(inv, package)
    logos.append(package.findtext("{*}Properties/{*}Logo", ""))
    return windows_logos(names, logos)


def cabinet_folders(inv, f, count, extra, files_offset, length):
    methods = ("Stored", "MSZIP", "Quantum", "LZX")
    used = {}
    if f.tell() + count * (8 + extra) > files_offset:
        raise ValueError("Cabinet folder table overlaps file records")
    for _ in range(count):
        start, blocks, compression = struct.unpack("<IHH", f.read(8))
        f.seek(extra, 1)
        if not files_offset < start <= length or start + blocks * 8 > length:
            raise ValueError("Bad cabinet data block offset")
        method = compression & 15
        if method >= len(methods):
            raise ValueError("Unknown cabinet compression")
        used[methods[method]] = used.get(methods[method], 0) + blocks
    for method, blocks in used.items():
        inv.field("Compression", f"{method} · {blocks} data block{'s' if blocks != 1 else ''}")


def cabinet(inv, f):
    # CFHEADER, optional reserve fields, then CFFOLDER. Let libarchive read
    # CFFILE and CFDATA, just as for member previews in the archive browser.
    header = struct.unpack("<4s4xI4xI4xBBHHHHH", f.read(36))
    magic, length, table, minor, major, folders, files, flags, group, index = header
    if magic != b"MSCF" or not folders or not files or flags & ~7:
        raise ValueError("Invalid Cabinet header")
    if not 36 <= table < length <= os.fstat(f.fileno()).st_size:
        raise ValueError("Truncated Cabinet tables")
    inv.field("Version", f"{major}.{minor}")
    inv.field("Cabinet set", f"{group} · part {index + 1}")
    inv.field("Folders", str(folders))
    inv.field("Declared files", str(files))
    if flags & 3:
        # Never follow names of other parts from an untrusted header.
        inv.field("Split cabinet", "Other volumes required · header only")
        inv.limited = True
        return
    extra = 0
    if flags & 4:
        reserved, extra, _ = struct.unpack("<HBB", f.read(4))
        f.seek(reserved, 1)
    cabinet_folders(inv, f, folders, extra, table, length)
    f.seek(0)
    unpack(inv, f, "cab", size=length)
