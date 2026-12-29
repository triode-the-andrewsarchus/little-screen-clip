"""Read package metadata and bytes on stdout. The host prepends libarchive.py,
applications.py, windows.py and disk.py.
No executable is invoked from the package and no archive path is written.
"""

import email.parser
import os
import struct
import subprocess


class Inventory:
    def __init__(self, ext):
        self.ext = ext
        self.fields = []
        self.ranges = []
        self.files = {}
        self.remaining = 1 << 20
        self.limited = False
        self.icon = b""
        self.icon_rank = 0
        self.attempts = 0
        self.desktop = False

    def field(self, key, value):
        if not value:
            return
        if len(self.fields) >= 384 or len(value) > 2048:
            self.limited = True
        if len(self.fields) < 384:
            self.fields.append((key[:64], value[:2048]))

    def region(self, label, offset, length, value=None):
        index = len(self.fields)
        self.field(label, value or f"{length} bytes at {offset}")
        if len(self.fields) > index and length > 0:
            self.ranges.append((offset, offset + length, index, label))

    def add(self, path, kind, size):
        parts = [s for s in path.split("/") if s and s != "."]
        if not parts:
            return
        if (
            ".." in parts
            or len(parts) > 32
            or len(path.encode()) > 512
            or not path.isprintable()
            or not 0 <= size <= 1 << 46
        ):
            self.limited = True
            return
        name = "/".join(parts)
        if name in self.files:
            return
        if self.remaining < 0 or len(self.files) > 10000:
            self.limited = True
            return
        if kind == "Directory":
            size = 0
        self.files[name] = [kind, size]
        self.remaining -= len(name.encode())
        self.folders(parts, size)
        return name

    def folders(self, parts, size):
        for i in range(1, len(parts)):
            parent = "/".join(parts[:i])
            if parent not in self.files:
                self.files[parent] = ["Directory", 0]
                self.remaining -= len(parent.encode())
            if self.files[parent][0] == "Directory":
                self.files[parent][1] += size

    def inspect(self, path, kind, size, payload):
        name = self.add(path, kind, size)
        if self.ext == "cab" or not name or kind != "File" or not 0 < size <= 2 << 20:
            return
        if self.ext.startswith("pkg.") and name in (".PKGINFO", ".BUILDINFO", ".INSTALL"):
            arch_fields(self, name, payload())
        elif name.endswith(".desktop") and not self.desktop:
            self.desktop = True
            desktop(self, payload())
        else:
            rank = icon_rank(name)
            if rank > self.icon_rank and self.attempts < 8:
                self.attempts += 1
                raw = payload()
                if raw.startswith(b"\x89PNG\r\n\x1a\n"):
                    self.icon, self.icon_rank = raw, rank

    def emit(self):
        files = [(k, *v) for k, v in sorted(self.files.items())]
        package = dict(fields=self.fields, files=files, limited=self.limited, ranges=self.ranges)
        data = json.dumps(package, ensure_ascii=False).encode()
        if len(data) + len(self.icon) >= (5 << 20):
            self.icon = b""
        out.write(data + b"\n" + self.icon)


def icon_rank(name):
    if name == ".DirIcon":
        return 4
    if not name.lower().endswith(".png"):
        return 0
    if "/" not in name or "/pixmaps/" in name:
        return 3
    if "/icons/" in name and "/apps/" in name:
        return 2 if "/256x256/" in name or "/128x128/" in name else 1
    return 0


def desktop(inv, data):
    active = False
    for line in data.decode(errors="replace").splitlines():
        if line.startswith("["):
            active = line.strip() == "[Desktop Entry]"
        key, _, value = line.partition("=")
        if active and key in ("Name", "Comment", "Categories", "Icon", "X-AppImage-Version"):
            if key == "Name" and inv.ext != "appimage":
                key = "Application"
            inv.field(key, value)


def arch_fields(inv, name, data):
    if name == ".INSTALL":
        inv.field("Install script", data.decode(errors="replace"))
        return

    labels = {
        "pkgname": "Name",
        "pkgver": "Version",
        "pkgdesc": "Description",
        "arch": "Architecture",
        "license": "License",
        "url": "Homepage",
        "depend": "Depends",
        "optdepend": "Optional",
        "provides": "Provides",
        "conflict": "Conflicts",
        "packager": "Packager",
    }
    if name == ".BUILDINFO":
        labels = {
            "buildtool": "Build tool",
            "buildtoolver": "Tool version",
            "pkgbuild_sha256sum": "PKGBUILD digest",
            "builddir": "Build directory",
        }
    for line in data.decode(errors="replace").splitlines():
        key, _, value = line.partition(" = ")
        if key in labels:
            inv.field(labels[key], value)


def control(inv, data):
    fields = email.parser.Parser().parsestr(data.decode(errors="replace"), headersonly=True)
    for key in (
        "Package",
        "Version",
        "Architecture",
        "Description",
        "Maintainer",
        "Section",
        "Homepage",
        "Pre-Depends",
        "Depends",
        "Recommends",
        "Suggests",
        "Conflicts",
        "Provides",
    ):
        inv.field("Name" if key == "Package" else key, fields.get(key))


def read_member(reader, size):
    if not 0 <= size <= 2 << 20:
        raise ValueError("Package member exceeds metadata limit")
    buf = c.create_string_buffer(size)
    if check(reader, read_data(reader, buf, size)) != size:
        raise ValueError("Short package member")
    return buf.raw


def inventory(inv, reader, metadata):
    entry = ptr()
    modes = {stat.S_IFREG: "File", stat.S_IFDIR: "Directory", stat.S_IFLNK: "Symbolic link"}
    for _ in range(16000):
        if check(reader, next_header(reader, c.byref(entry))) == 1:
            return
        name = (pathname(entry) or b"").decode(errors="replace")
        size = file_size(entry)
        mode = "Hard link" if hard_link(entry) else modes.get(file_type(entry), "Special")
        if metadata:
            if mode == "File" and name in ("./control", "control"):
                control(inv, read_member(reader, size))
                return
        else:
            inv.inspect(name, mode, size, lambda: read_member(reader, size))
            if len(inv.files) > 10000 or inv.remaining < 0:
                break
    inv.limited = True


# Limit libarchive to the current ar member. In particular an XZ decoder will
# otherwise read the next ar header as if it were a concatenated XZ stream.
def unpack(inv, f, fmt="tar", metadata=False, size=None):
    reader = create()
    if not reader:
        raise ValueError("No archive reader")
    try:
        bind("read_support_format_" + fmt, c.c_int, ptr)(reader)
        for compression in ("gzip", "bzip2", "lzma", "xz", "zstd"):
            bind("read_support_filter_" + compression, c.c_int, ptr)(reader)
        if size is None:
            size = os.fstat(f.fileno()).st_size - f.tell()
        block = c.create_string_buffer(65536)
        callback = c.CFUNCTYPE(c.c_ssize_t, ptr, ptr, c.POINTER(ptr))

        @callback
        def pull(_, unused, dest):
            nonlocal size
            dest[0] = c.addressof(block)
            try:
                n = f.readinto(memoryview(block)[: min(size, len(block))])
            except OSError:
                return -1
            size -= n
            return n

        start = bind("read_open", c.c_int, ptr, ptr, ptr, callback, ptr)
        check(reader, start(reader, None, None, pull, None))
        inventory(inv, reader, metadata)
    finally:
        release(reader)


def debian(inv, f):
    if f.read(8) != b"!<arch>\n":
        raise ValueError("Missing ar header")
    for index in range(32):
        header = f.read(60)
        if header[58:] != b"\x60\n":
            raise ValueError("Invalid Debian member header")
        name = header[:16].rstrip(b"/ ")
        size = int(header[48:58])
        end = f.tell() + size
        if size < 0 or end > os.fstat(f.fileno()).st_size:
            raise ValueError("Truncated Debian member")
        if index == 0 and (name != b"debian-binary" or f.read(4) != b"2.0\n"):
            raise ValueError("Missing Debian version")
        if name.startswith(b"control.tar"):
            unpack(inv, f, metadata=True, size=size)
        elif name.startswith(b"data.tar"):
            unpack(inv, f, size=size)
            return
        f.seek(end + size % 2)
    raise ValueError("Missing Debian data archive")


def rpm_header(f):
    magic, count, size = struct.unpack(">4s4xII", f.read(16))
    if magic != b"\x8e\xad\xe8\x01" or count > 4096 or size > 16 << 20:
        raise ValueError("Invalid RPM header")
    entries = f.read(count * 16)
    data = f.read(size)
    if len(data) != size or len(entries) != count * 16:
        raise ValueError("Truncated RPM header")
    return struct.iter_unpack(">IIII", entries), data


def rpm(inv, f):
    if f.read(4) != b"\xed\xab\xee\xdb":
        raise ValueError("Missing RPM lead")
    f.seek(96)
    rpm_header(f)  # signature area, not a trust check
    f.seek((f.tell() + 7) & ~7)
    entries, store = rpm_header(f)
    labels = {
        1000: "Name",
        1001: "Version",
        1002: "Release",
        1004: "Summary",
        1005: "Description",
        1011: "Vendor",
        1014: "License",
        1015: "Packager",
        1020: "Homepage",
        1022: "Architecture",
        1049: "Requires",
    }
    for tag, kind, offset, count in entries:
        if tag not in labels or kind not in (6, 8, 9):
            continue
        for _ in range(min(count, 384) if tag == 1049 else 1):
            end = store.index(b"\x00", offset)
            inv.field(labels[tag], store[offset:end].decode(errors="replace"))
            offset = end + 1
    unpack(inv, f, "cpio")


# Prefer the binary to the distro shell wrapper. /bin/sh is outside the sandbox.
SEVEN = next(
    (
        path
        for path in ("/usr/lib/7zip/7z", "/usr/lib/p7zip/7z", "/usr/bin/7zz")
        if os.path.exists(path)
    ),
    "/usr/bin/7z",
)


def archive_member(fmt, name, limit=2 << 20):
    # Use exact literal matching. Stop parsing switches and @list files.
    cmd = [SEVEN, "x", "-so", "-t" + fmt, "-spd", "--", "/input", name]
    with subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL) as proc:
        data = proc.stdout.read(limit + 1)
        if len(data) > limit:
            proc.kill()
            return b""
        return data if not proc.wait() else b""


def appimage(inv, f):
    header = f.read(20)
    if header[:4] != b"\x7fELF" or header[8:11] != b"AI\x02":
        raise ValueError("Expected a type 2 AppImage")
    arch = int.from_bytes(header[18:20], "little" if header[5] == 1 else "big")
    names = {3: "x86", 62: "x86-64", 40: "ARM", 183: "AArch64", 243: "RISC-V"}
    inv.field("Architecture", names.get(arch, str(arch)))
    filesystem(inv,"SquashFS")


def iso(inv, f):
    f.seek(16 * 2048)
    for _ in range(64):
        b = f.read(2048)
        if len(b) != 2048 or b[1:6] != b"CD001" or b[0] == 255:
            break
        if b[0] == 1:
            for key, start, end in (("Name",40,72),("System",8,40),("Publisher",318,446),
                                    ("Preparer",446,574),("Application",574,702),("Created",813,829),
                                    ("Modified",830,846)):
                value = b[start:end].decode("ascii", errors="replace").strip(" \0")
                inv.field(key, value)
            inv.field("Logical blocks", str(int.from_bytes(b[80:84],"little")))
            inv.field("Block bytes", str(int.from_bytes(b[128:130],"little")))
            size = os.fstat(f.fileno()).st_size
            inv.region("System area", 0, 32768)
            inv.region("Primary descriptor", f.tell() - 2048, 2048)
            inv.region("Volume remainder", f.tell(), size - f.tell())
            filesystem(inv, "Iso")
            return
    raise ValueError("No ISO 9660 primary volume")


def squash(inv,f):
    magic, inodes, timestamp, block, fragments, codec, _, _, _, major, minor, _, size = struct.unpack("<4s4I6HQQ", f.read(48))
    if magic != b"hsqs" or major != 4 or size > os.fstat(f.fileno()).st_size:
        raise ValueError("Invalid SquashFS 4 superblock")
    compressors = {1:"gzip",2:"lzma",3:"lzo",4:"xz",5:"lz4",6:"zstd"}
    for key, value in (("Version",f"{major}.{minor}"), ("Compression",compressors.get(codec,codec)),
                       ("Block bytes",block),("Inodes",inodes),("Fragments",fragments),
                       ("Filesystem bytes",size),("Created (Unix)",timestamp)):
        inv.field(key,str(value))
    tables = struct.unpack("<6Q", f.read(48))
    sections = sorted((pos, key) for pos, key in zip(tables, (
        "ID table", "Extended attributes", "Inodes", "Directories", "Fragments", "Export table"
    )) if 96 <= pos < size)
    start = 96
    inv.region("Superblock", 0, start)
    label = "Data blocks"
    for end, next_label in sections + [(size, "")]:
        if end > start:
            inv.region(label, start, end - start)
        start, label = end, next_label
    filesystem(inv, "SquashFS")


def list_filesystem(inv, fmt):
    cmd = [SEVEN, "l", "-t" + fmt, "-slt", "/input"]
    with subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL) as proc:
        listing = proc.stdout.read((8 << 20) + 1)
        if len(listing) > 8 << 20:
            proc.kill()
            inv.limited = True
        elif proc.wait() != 0:
            raise ValueError("Could not list filesystem")
    def fields(entry):
        return dict(s.split(" = ", 1) for s in entry.splitlines() if " = " in s)

    header, sep, body = listing.decode(errors="replace").partition("\n----------\n")
    if not sep:
        raise ValueError("Missing filesystem inventory")
    if len(listing) > 8 << 20:
        body = body.rpartition("\n\n")[0]
    # Nested images have a separate header for the inner filesystem.
    return fields(header.rpartition("\n--\n")[2]), map(fields, body.split("\n\n"))


def volume_entry_type(fields):
    # Windows volumes may expose only 7-Zip's Folder flag. A POSIX mode
    # takes precedence so a device or pipe is never presented as a file.
    mode = fields.get("Mode", "")[:1]
    if mode:
        return {"-": "File", "d": "Directory", "l": "Symbolic link"}.get(mode, "Special")
    return {"+": "Directory", "-": "File"}.get(fields.get("Folder"), "Special")


def filesystem(inv, fmt):
    header, entries = list_filesystem(inv, fmt)
    if inv.ext in ("img", "dmg"):
        volume_fields(inv, header)
    for fields in entries:
        name = fields.get("Path", "")
        if not name or name.startswith(("-", "@", "/")):
            continue
        mode = volume_entry_type(fields)
        size = int(fields.get("Size") or 0)
        if inv.ext == "appimage":
            inv.inspect(name, mode, size, lambda: archive_member("SquashFS", name))
        else:
            inv.add(name, mode, size)


def main(ext):
    inv = Inventory(ext)
    with open("/input", "rb", buffering=0) as f:
        if ext in ("jar", "war", "ear", "crx", "xpi", "apk", "appx", "msix"):
            application(inv, f)
        elif ext == "cab":
            cabinet(inv, f)
        elif ext == "msi":
            installer(inv, f)
        elif ext in ("dmg", "img"):
            disk_image(inv, f)
        elif ext in ("squashfs","sqfs"):
            squash(inv, f)
        elif ext == "iso":
            iso(inv, f)
        elif ext == "deb":
            debian(inv, f)
        elif ext == "rpm":
            rpm(inv, f)
        elif ext == "appimage":
            appimage(inv, f)
        else:
            unpack(inv, f)
    if not inv.fields:
        raise ValueError("Missing package metadata")
    inv.emit()


try:
    main(sys.argv[1])
except (ValueError, IndexError, struct.error, zipfile.BadZipFile, OSError, ET.ParseError) as exc:
    sys.exit(str(exc))
