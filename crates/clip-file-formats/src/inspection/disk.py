"""Windows Installer databases and disk images in the isolated inventory worker."""
import codecs
from itertools import groupby


def installer_strings(pool, data):
    # The high bit of the code page selects 24-bit references. Empty slots
    # retain an ID, while long strings use two pool records for one ID.
    header, = struct.unpack_from("<I", pool)
    codepage = header & 0x7fffffff
    encoding = f"cp{codepage or 1252}"
    try:
        codecs.lookup(encoding)
    except LookupError:
        encoding = "cp1252"
    values = [""]
    offset = 0
    records = struct.iter_unpack("<HH", pool[4:])
    for length, refs in records:
        if not length and refs:
            lo, hi = next(records, (0, 0))
            length = (hi << 16) | lo
            if length < 65536:
                raise ValueError("Invalid extended MSI string")
        if offset + length > len(data):
            raise ValueError("Truncated MSI string data")
        raw = data[offset:offset + min(length, 4096)]
        values.append(raw.decode(encoding, errors="replace"))
        offset += length
    if offset != len(data):
        raise ValueError("Inconsistent MSI string pool")
    return values, 3 if header >> 31 else 2


def installer_rows(inv, strings, width, table, layout):
    # MSI streams are column-major. S is a string ID, I a biased LONG,
    # and '-' an unused two-byte column. Only fixed, known tables are read.
    data = archive_member("Compound", "!" + table)
    sizes = [{"S": width, "I": 4, "-": 2}[ch] for ch in layout]
    count, extra = divmod(len(data), sum(sizes))
    if extra or not count:
        inv.limited = True
        return
    if count > 16000:
        inv.limited = True
    for index in range(min(count, 16000)):
        row = []
        start = 0
        for kind, size in zip(layout, sizes):
            pos = start + index * size
            value = int.from_bytes(data[pos:pos + size], "little")
            start += count * size
            if kind == "S":
                row.append(strings[value])
            elif kind == "I":
                row.append(value - 0x80000000)
        yield row


def installer_path(dirs, key):
    path = []
    visited = set()
    while key and key != "TARGETDIR":
        if key in visited or len(visited) == 30:
            raise ValueError("Cyclic or deep MSI directory tree")
        visited.add(key)
        parent, name = dirs.get(key, ("", key))
        name = name.partition(":")[0].rpartition("|")[2]
        if name and name != ".":
            path.append(name)
        key = parent
    return "/".join(reversed(path))


def installer(inv, f):
    if f.read(8) != bytes.fromhex("d0cf11e0a1b11ae1"):
        raise ValueError("Expected an MSI compound document")
    _, streams = list_filesystem(inv, "Compound")
    names = {s.get("Path") for s in streams}
    if not {"!_Tables", "!Property", "!_StringPool", "!_StringData"} <= names:
        raise ValueError("Missing Windows Installer tables")
    strings, width = installer_strings(
        archive_member("Compound", "!_StringPool"),
        archive_member("Compound", "!_StringData", 8 << 20),
    )

    def rows(table, layout):
        return installer_rows(inv, strings, width, table, layout)

    properties = dict(rows("Property", "SS"))
    labels = {
        "ProductName": "Name", "ProductVersion": "Version",
        "Manufacturer": "Manufacturer", "ProductLanguage": "Language ID",
        "ProductCode": "Product code", "UpgradeCode": "Upgrade code",
        "ARPCOMMENTS": "Description", "ARPURLINFOABOUT": "Homepage",
    }
    for key, label in labels.items():
        inv.field(label, properties.get(key))
    inv.field("Table streams", str(sum(1 for n in names if n and n.startswith("!"))))
    if "!File" not in names:
        return
    dirs = {key: (parent, name) for key, parent, name in rows("Directory", "SSS")}
    components = {row[0]: row[2] for row in rows("Component", "SSS-SS")}
    for _, component, name, size, _, _ in rows("File", "SSSISS--"):
        folder = installer_path(dirs, components.get(component, component))
        if not inv.add(f"{folder}/{name.rpartition('|')[2]}", "File", size):
            inv.limited = True


def volume_fields(inv, header):
    inv.field("Filesystem", header.get("File System") or header.get("Type"))
    inv.field("Name", header.get("Label"))
    for key in ("ID", "Method", "Physical Size", "Free Space", "Sector Size",
                "Cluster Size", "Created", "Modified"):
        inv.field(key, header.get(key))


def dmg_trailer(inv, f):
    size = f.seek(0, os.SEEK_END)
    if size < 512:
        raise ValueError("Missing UDIF trailer")
    f.seek(size - 512)
    trailer = f.read(512)
    magic, version, length = struct.unpack_from(">4sII", trailer)
    if magic != b"koly" or length != 512:
        raise ValueError("Invalid UDIF trailer")
    inv.field("Format", f"UDIF v{version}")
    for label, pos in (("Data fork", 24), ("Resource fork", 40), ("Property list", 216)):
        start, length = struct.unpack_from(">QQ", trailer, pos)
        if length:
            if start + length > size - 512:
                raise ValueError("UDIF section outside image")
            inv.region(label, start, length)
    inv.region("UDIF trailer", size - 512, 512)
    sectors, = struct.unpack_from(">Q", trailer, 492)
    inv.field("Virtual size", f"{sectors * 512} bytes")


def volume_format(header):
    for offset, tag, fmt in (
        (32769, b"CD001", "Iso"), (0, b"hsqs", "SquashFS"), (0, b"XFSB", "XFS"),
        (32, b"NXSB", "APFS"), (3, b"NTFS    ", "NTFS"), (3, b"EXFAT   ", "exFAT"),
        (1080, b"\x53\xef", "Ext"), (1024, b"H+", "HFS"), (1024, b"HX", "HFS"),
        (1024, b"BD", "HFS"), (54, b"FAT", "FAT"), (82, b"FAT", "FAT"),
    ):
        if header.startswith(tag, offset):
            return fmt


def partition_info(f, fmt, item):
    name = item["Path"]
    size = int(item.get("Size") or 0)
    if fmt == "Dmg":
        suffix = name.rpartition(".")[2].lower()
        kind = {"hfs": "HFS", "apfs": "APFS", "dos_fat_12": "FAT",
                "dos_fat_16": "FAT", "dos_fat_32": "FAT", "fat": "FAT"}.get(suffix)
        location = f"{item.get('Packed Size', '?')} stored"
    else:
        start = int(item.get("Offset") or -1)
        if start < 0 or size < 0 or start + size > os.fstat(f.fileno()).st_size:
            raise ValueError("Partition outside image")
        f.seek(start)
        kind = volume_format(f.read(min(size, 32774)))
        location = f"offset {start}"
    label = item.get("Comment") or item.get("File System") or ""
    return kind, f"{name} · {label} · {size} bytes · {location}"


def disk_partitions(inv, f, fmt):
    header, entries = list_filesystem(inv, fmt)
    inv.field("Layout", fmt)
    for key in ("ID", "Sector Size", "Method", "Blocks"):
        inv.field(key, header.get(key))
    volumes = []
    for item in entries:
        if not item.get("Path"):
            continue
        kind, value = partition_info(f, fmt, item)
        if fmt == "Dmg":
            inv.field("Section", value)
        else:
            inv.region("Partition", int(item["Offset"]), int(item.get("Size") or 0), value)
        if kind:
            volumes.append(kind)
        if len(inv.fields) == 384:
            inv.limited = True
            return
    # 7-Zip can follow one main filesystem, but does not select between
    # multiple volumes. Keep their partition map instead of guessing.
    if len(volumes) == 1:
        try:
            filesystem(inv, volumes[0] + "." + fmt)
        except ValueError:
            inv.limited = True
    elif len(volumes) > 1:
        inv.field("Contents", "Multiple volumes · partition map only")
        inv.limited = True


def disk_image(inv, f):
    if inv.ext == "dmg":
        dmg_trailer(inv, f)
        disk_partitions(inv, f, "Dmg")
        return
    header = f.read(32774)
    fmt = volume_format(header)
    if fmt and fmt not in ("Iso", "SquashFS"):
        length = os.fstat(f.fileno()).st_size
        if fmt != "FAT" or not fat_layout(inv, f, header, length):
            inv.region(fmt + " volume", 0, length)
    if fmt == "Iso":
        iso(inv, f)
    elif fmt == "SquashFS":
        f.seek(0)
        squash(inv, f)
    elif fmt in ("XFS", "exFAT"):
        volume_geometry(inv, header, fmt, os.fstat(f.fileno()).st_size)
    elif fmt:
        filesystem(inv, fmt)
    elif any(header.startswith(b"EFI PART", pos) for pos in (512, 4096)):
        disk_partitions(inv, f, "GPT")
    elif header[510:512] == b"\x55\xaa":
        disk_partitions(inv, f, "MBR")
    else:
        raise ValueError("Unrecognized disk image")


def volume_geometry(inv, header, fmt, size):
    # 7-Zip cannot enumerate these filesystems. Keep the read-only geometry.
    inv.field("Filesystem", fmt)
    inv.limited = True
    if fmt == "XFS":
        block, blocks = struct.unpack_from(">IQ", header, 4)
        if block not in (512, 1024, 2048, 4096, 8192, 16384, 32768, 65536) or not blocks:
            raise ValueError("Invalid XFS geometry")
        if block * blocks > size:
            raise ValueError("Truncated XFS image")
        inv.field("Name", header[108:120].rstrip(b"\0").decode(errors="replace"))
        inv.field("Block bytes", str(block))
        inv.field("Blocks", str(blocks))
    else:
        sectors, = struct.unpack_from("<Q", header, 72)
        if not sectors or not 9 <= header[108] <= 12 or header[510:512] != b"\x55\xaa":
            raise ValueError("Invalid exFAT geometry")
        if sectors << header[108] > size:
            raise ValueError("Truncated exFAT image")
        inv.field("Volume sectors", str(sectors))
        inv.field("Sector Size", str(1 << header[108]))
        inv.field("Clusters", str(struct.unpack_from("<I", header, 92)[0]))


def fat_entry_kind(table, cluster, bits):
    pos = (cluster * bits) // 8
    if bits == 12:
        value = (int.from_bytes(table[pos:pos + 2], "little") >> (4 * (cluster % 2))) & 4095
    else:
        value = int.from_bytes(table[pos:pos + bits // 8], "little") & 0x0fffffff
    if value == 0:
        return "Free"
    if value == (1 << min(bits, 28)) - 9:
        return "Bad cluster"
    return "In use"


def fat_runs(inv, table, start, stride, bits, count):
    # Inspect an independent bounded prefix of a single FAT. A damaged chain
    # cannot make us follow a cluster outside the image or loop.
    kinds = (fat_entry_kind(table, i + 2, bits) for i in range(min(count, 262144)))
    first = 0
    for kind, run in groupby(kinds):
        if len(inv.fields) >= 320:
            break
        length = sum(1 for _ in run)
        inv.region(kind, start + first * stride, length * stride)
        first += length
    if first < count:
        inv.limited = True
        inv.region("Uninspected", start + first * stride, (count - first) * stride)


def fat_table(f, count, sector, reserved, copies, per_copy, flags):
    bits = (12 if count < 4085 else 16) if flags is None else 32
    active = flags & 15 if bits == 32 and flags & 128 else 0
    if active >= copies or (count + 2) * bits > per_copy * sector * 8:
        return None
    f.seek((reserved + active * per_copy) * sector)
    size = ((min(count, 262144) + 2) * bits + 7) // 8
    table = f.read(size)
    if len(table) != size:
        return None
    return bits, table


def fat_layout(inv, f, boot, length):
    if len(boot) < 512:
        return False
    sector, unit, reserved, copies, root, small, _, short = struct.unpack_from("<HBHBHHBH", boot, 11)
    if sector not in (512, 1024, 2048, 4096) or unit not in (1, 2, 4, 8, 16, 32, 64, 128):
        return False
    large, long_size, flags = struct.unpack_from("<IIH", boot, 32)
    sectors, per_copy = small or large, short or long_size
    root_size = (root * 32 + sector - 1) // sector
    data = reserved + per_copy * copies + root_size
    count = (sectors - data) // unit
    if not reserved or not copies or count <= 0 or sectors * sector > length:
        return False
    found = fat_table(f, count, sector, reserved, copies, per_copy, flags if not short else None)
    if not found:
        return False
    bits, table = found
    inv.region("Reserved", 0, reserved * sector)
    inv.region(f"FAT{bits} tables", reserved * sector, copies * per_copy * sector)
    if root_size:
        inv.region("Root directory", (data - root_size) * sector, root_size * sector)
    fat_runs(inv, table, data * sector, unit * sector, bits, count)
    return True
