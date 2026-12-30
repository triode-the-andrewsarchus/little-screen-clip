"""Called only inside inspection::sandbox. /input is a read-only retained handle."""
import re
import subprocess
from pathlib import Path

EDGE = int(sys.argv[2])
SOURCE = Path("/input")
OUTPUT = Path("/tmp/drawing.png")


def run(*args, capture=None):
    # Direct argv, no shell or user-supplied paths. Do not let renderer output
    # contaminate the packet. Output files inherit the sandbox's 32 MiB limit.
    with open(capture or os.devnull, "wb") as stream:
        subprocess.run(args, check=True, timeout=5, stdin=subprocess.DEVNULL,
                       stdout=stream, stderr=subprocess.DEVNULL)


def pdf(d, raw):
    if not re.match(rb"%PDF-[12]\.\d\b", raw) or not re.search(
            rb"startxref\s+\d+\s+%%EOF", raw[-4096:]):
        raise ValueError("Incomplete Illustrator PDF stream")
    d.row("PDF compatibility", raw[:8].decode("ascii"), "Preview uses the first PDF page")
    try:
        run("pdfinfo", SOURCE, capture="info")
        with open("info", "rb") as f:
            for line in f.read(32768).decode("utf-8", "replace").splitlines():
                key, _, value = line.partition(":")
                if key in ("Title", "Creator", "Author", "Producer", "Page size", "Pages",
                           "CreationDate", "ModDate", "Encrypted", "PDF version"):
                    d.row(key, value.strip())
    except (OSError, subprocess.SubprocessError):
        pass
    run("pdftocairo", "-png", "-singlefile", "-f", "1", "-l", "1", "-scale-to",
        str(EDGE), SOURCE, OUTPUT.with_suffix(""))


def postscript_source(raw, ext):
    if raw.startswith(b"\xc5\xd0\xd3\xc6"):
        offset, size = struct.unpack_from("<II", raw, 4)
        if offset < 30 or offset + size > len(raw):
            raise ValueError("Invalid binary EPS offset")
        raw = raw[offset:offset+size]
    if not raw.startswith(b"%!PS-Adobe-") or (ext == "eps" and b"EPSF-" not in raw[:80]):
        raise ValueError("Expected an encapsulated PostScript document")
    return raw


def document_comments(raw):
    # A DSC property may point to its value in the document trailer.
    comments = raw[:131072] + b"\n" + (raw[-8192:] if len(raw) > 131072 else b"")
    fields = {}
    for key, value in re.findall(rb"(?:^|[\r\n])%%(\w+):[ \t]*([^\r\n]{1,1024})", comments):
        if value.strip() != b"(atend)":
            fields[key] = value.decode("latin-1").strip()
    return fields


def eps(d, raw, ext):
    raw = postscript_source(raw, ext)
    d.row("PostScript", re.split(rb"[\r\n]", raw[:128])[0].decode("ascii", "replace"))
    fields = document_comments(raw)
    if ext == "ai" and b"EPSF-" not in raw[:80] and "Illustrator" not in fields.get(b"Creator", ""):
        raise ValueError("Unrecognized legacy Illustrator file")
    for key in ("Title", "Creator", "CreationDate", "LanguageLevel", "DocumentFonts", "Pages"):
        if key.encode() in fields:
            d.row(key, fields[key.encode()])
    bounds = fields.get(b"HiResBoundingBox") or fields.get(b"BoundingBox")
    if not bounds:
        raise ValueError("Missing EPS bounding box")
    x, y, x1, y1 = map(float, bounds.split())
    width, height = x1 - x, y1 - y
    if not (0 < width <= 1e6 and 0 < height <= 1e6):
        raise ValueError("Invalid EPS bounding box")
    d.row("Bounding box", f"{width:g} × {height:g} pt", bounds)
    scale = EDGE / max(width, height)
    pixels = [max(1, round(side * scale)) for side in (width, height)]
    # Never run a PostScript interpreter on the host. Ghostscript's file
    # policy is additional to the worker's isolated filesystem and network.
    run("gs", "-q", "-dSAFER", "-dBATCH", "-dNOPAUSE", "-dLastPage=1", "-dEPSCrop",
        "-dEPSFitPage", "-dFIXEDMEDIA", "-dGraphicsAlphaBits=4", "-dTextAlphaBits=4",
        f"-g{pixels[0]}x{pixels[1]}", "-sDEVICE=png16m", f"-sOutputFile={OUTPUT}", "-f", SOURCE)


def corel(d, raw):
    if raw.startswith(b"RIFF"):
        size, kind = struct.unpack_from("<I4s", raw, 4)
        if size <= 4 or size + 8 > len(raw) or not kind.startswith(b"CDR"):
            raise ValueError("Invalid CorelDRAW RIFF header")
        d.row("RIFF drawing", kind.decode("ascii", "replace"), f"{size+8} bytes")
        return
    if not raw.startswith(b"PK\x03\x04"):
        raise ValueError("Expected a CorelDRAW RIFF drawing or ZIP package")
    corel_package(d)


def corel_package(d):
    with zipfile.ZipFile(SOURCE) as z:
        if len(z.infolist()) > 20000:
            raise ValueError("CorelDRAW package has too many entries")
        keys = {name.lower(): name for name in z.namelist()}
        root = keys.get("content/root.dat") or keys.get("content/riffdata.cdr")
        if not root:
            raise ValueError("Missing CorelDRAW document stream")
        with z.open(root) as stream:
            header = stream.read(12)
        if header[:4] != b"RIFF" or header[8:11] != b"CDR":
            raise ValueError("Invalid CorelDRAW document stream")
        d.row("CorelDRAW package", f"{len(keys)} entries", root)
        d.row("Drawing stream", header[8:12].decode("ascii", "replace"),
              f"{z.getinfo(root).file_size} bytes")
        for name in ("previews/page1.png", "previews/thumbnail.png", "previews/preview.png"):
            if name in keys and z.getinfo(keys[name]).file_size <= 16 << 20:
                preview = d.entry(z, keys[name])
                if preview.startswith(b"\x89PNG\r\n\x1a\n"):
                    d.preview(0, preview)
                    d.row("Saved preview", keys[name])
                    return


def vector(d, raw, ext):
    if ext in ("emf", "wmf"):
        windows(d, raw, ext)
    elif ext == "cgm":
        cgm(d, raw)
    else:
        corel(d, raw)
        if d.images:
            return "Saved preview"
    # Give extension-based importers a name in the private tmpfs. A second
    # conversion caps both axes even for very narrow or panoramic drawings.
    named = Path("/tmp/input." + ext)
    named.symlink_to(SOURCE)
    run("inkscape", named, "--export-plain-svg", "--export-filename=/tmp/design.svg")
    run("rsvg-convert", "--keep-aspect-ratio", "-w", str(EDGE), "-h", str(EDGE),
        "-o", OUTPUT, "/tmp/design.svg")
    # Inspect the renderer's normalized representation, never resolve linked
    # resources. The bounded sample is not a count of native source layers.
    with open("/tmp/design.svg", "rb") as svg:
        sample = svg.read(1 << 20)
    for match in re.finditer(rb'(?:fill|stroke)[:=][ "]*#([a-fA-F0-9]{6})\b', sample):
        color = match[1].decode().upper()
        d.swatches["#" + color] = list(bytes.fromhex(color))
        if len(d.swatches) == 24:
            break
    return "Imported drawing"


def inspect_drawing(ext):
    titles = {"cdr": "CorelDRAW", "ai": "Adobe Illustrator", "eps": "Encapsulated PostScript",
              "emf": "Enhanced Metafile", "wmf": "Windows Metafile", "cgm": "Computer Graphics Metafile"}
    d = Drawing()
    d.title = titles[ext]
    d.page("Artwork")
    with SOURCE.open("rb") as f:
        raw = f.read((64 << 20) + 1)
    if len(raw) > 64 << 20:
        raise ValueError("Drawing exceeds 64 MiB")
    os.environ.update(PATH="/usr/bin", FONTCONFIG_FILE="/tmp/fonts.conf")
    Path("/tmp/fonts.conf").write_text(
        "<fontconfig><dir>/usr/share/fonts</dir><cachedir>/var/cache/fontconfig</cachedir>"
        "<cachedir>/tmp/cache</cachedir></fontconfig>")
    try:
        if ext == "ai" and raw.startswith(b"%PDF-"):
            pdf(d, raw)
            label = "PDF page 1"
        elif ext in ("ai", "eps"):
            eps(d, raw, ext)
            label = "PostScript drawing"
        else:
            label = vector(d, raw, ext)
        if not d.images:
            if not 0 < OUTPUT.stat().st_size <= 16 << 20:
                raise ValueError("Invalid drawing preview size")
            d.preview(0, OUTPUT.read_bytes())
        d.summary = f"{d.title} · {label}"
    except (OSError, subprocess.SubprocessError) as error:
        if not d.rows:
            raise
        d.summary = f"{d.title} · Metadata only"
        d.row("Preview unavailable", "Import failed", str(error))
        d.limited = True
    d.emit()


try:
    inspect_drawing(sys.argv[1])
except struct.error:
    sys.exit("Truncated drawing header or record")
except (KeyError, ValueError, OSError, zipfile.BadZipFile) as exc:
    sys.exit(str(exc))
