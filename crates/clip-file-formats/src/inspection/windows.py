"""Data-only inspection of Cabinet folder metadata."""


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
