"""WordPerfect and packaged iWork documents. Run after artwork_packet.py."""

import io
import plistlib
import re
import subprocess
from xml.parsers.expat import ExpatError

TITLES = {"wpd": "WordPerfect", "pages": "Apple Pages", "key": "Apple Keynote"}
STYLES = {"openSpan": "Character style", "openParagraph": "Paragraph style",
          "openPageSpan": "Page layout", "startSlide": "Slide layout"}
BREAKS = {"insertSpace": " ", "insertTab": "\t", "insertLineBreak": "\n",
          "closeParagraph": "\n", "closeListElement": "\n"}


def document_events(doc, kind):
    # The format-specific libwpd/libetonyek importer also validates the type.
    # An IWA index by itself is common to Pages, Numbers and Keynote.
    reader = f"/usr/bin/{kind}2raw"
    if not os.path.isfile(reader):
        raise ValueError(f"Install {reader} to read {doc.title} documents")
    with subprocess.Popen([reader, "/input"], stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE, stderr=subprocess.DEVNULL) as process:
        raw = process.stdout.read((12 << 20) + 1)
        if len(raw) > 12 << 20:
            process.kill()
            doc.limited = True
            raw = raw.rpartition(b"\n")[0]
        elif process.wait() != 0 or not raw.rstrip().endswith(b"endDocument()"):
            raise ValueError(f"Unsupported or damaged {doc.title} document")
    if not raw.startswith(b"startDocument("):
        raise ValueError(f"Missing {doc.title} document")
    for line in raw.decode("utf-8", errors="replace").split("\n"):
        name, _, args = line.lstrip().partition("(")
        if args.endswith(")"):
            yield name, args[:-1]


def properties(args):
    # Keep commas in values such as the keyword list.
    for field in re.split(r", (?=[\w-]+:[\w-]+: )", args):
        key, _, value = field.partition(": ")
        if value:
            yield key.split(":")[-1].replace("-", " ").capitalize(), value


def style_rows(doc, styles):
    for (event, args), count in styles.items():
        attributes = dict(properties(args))
        label = " · ".join(attributes[k] for k in (
            "Font name", "Font size", "Font weight", "Font style", "Text align",
            "Master page name", "Print orientation") if k in attributes)
        detail = "\n".join(f"{k}  {v}" for k, v in attributes.items())
        doc.row(STYLES[event], f"{label}  ×{count}" if label else f"×{count}", detail)


def text_records(events, slides):
    # Ignore master slide boilerplate and join spans within a paragraph.
    # Empty Keynote slides retain their slot in the presentation.
    active = not slides
    ends = {"endSlide"} if slides else {"closeParagraph", "closeListElement"}
    parts = []
    for event, args in events:
        if event == "startSlide":
            active = True
        elif active and event == "insertText":
            parts.append(args if slides else args.removeprefix("text: "))
        elif active and event in BREAKS:
            parts.append(BREAKS[event])
        if event in ends:
            text = "".join(parts).strip()
            if text or slides:
                yield text
            parts.clear()
            active = not slides


def collect_metadata(doc, events, styles):
    for event, args in events:
        if event == "setDocumentMetaData":
            for key, value in properties(args):
                doc.row(key, value, value)
        elif event in STYLES and args:
            key = event, args
            if key in styles or len(styles) < 256:
                styles[key] = styles.get(key, 0) + 1
            else:
                doc.limited = True
        yield event, args


def read_body(doc, kind):
    slides = kind == "key"
    label = "Slide" if slides else "Paragraph"
    styles = {}
    events = collect_metadata(doc, document_events(doc, kind), styles)
    count = 0
    for count, text in enumerate(text_records(events, slides), 1):
        sheet = count - 1 if slides and count <= len(doc.sheets) else None
        title = text.partition("\n")[0][:240] or "No text"
        index = len(doc.rows)
        doc.row(f"{label} {count}", title, text, sheet)
        if index < len(doc.rows):
            doc.reading_order.append(index)
    style_rows(doc, styles)
    return f"{count:,} {label.lower()}{'' if count == 1 else 's'}"


def wordperfect(doc, source, size):
    header = source.read(16)
    if not header.startswith(b"\xffWPC"):
        # Older streams have no WPC header. Require a successful libwpd import.
        doc.row("Format", "Legacy WordPerfect", "No WPC version header")
        return "Legacy"
    if len(header) != 16:
        raise ValueError("Short WordPerfect header")
    offset, product, kind, major, minor, encrypted = struct.unpack_from("<IBBBBH", header, 4)
    if encrypted or not 16 <= offset <= size:
        raise ValueError("Encrypted or invalid WordPerfect document")
    version = f"{major}.{minor}"
    doc.row("Format version", version, "WPC file format major and minor version")
    doc.row("Document start", f"Byte {offset:,}",
            f"Product 0x{product:02X} · File type 0x{kind:02X} · {size:,} bytes")
    return f"WPC {version}"


def package_members(archive):
    entries = archive.infolist()
    if len(entries) > 16000 or sum(i.file_size for i in entries) > 512 << 20:
        raise ValueError("iWork package exceeds expansion limits")
    paths = {i.filename for i in entries}
    if len(paths) != len(entries) or any(i.flag_bits & 1 for i in entries):
        raise ValueError("Ambiguous or encrypted iWork package")
    return paths


def index_version(doc, archive, root, paths, kind):
    legacy = "index.apxl" if kind == "key" else "index.xml"
    for index in (legacy, legacy + ".gz", "Index/Document.iwa", "Index.zip"):
        if root + index not in paths:
            continue
        if index == "Index.zip":
            with zipfile.ZipFile(io.BytesIO(doc.entry(archive, root + index))) as nested:
                if "Index/Document.iwa" not in package_members(nested):
                    raise ValueError("Missing iWork document index")
        fmt = "iWork XML" if index.startswith(legacy) else "iWork IWA"
        doc.row("Package", fmt, f"{index} · {len(paths):,} entries")
        return fmt
    raise ValueError(f"Missing {doc.title} package index")


def saved_properties(doc, archive, root, paths):
    for item in ("Metadata/Properties.plist", "Metadata/BuildVersionHistory.plist",
                 "buildVersionHistory.plist"):
        path = root + item
        if path not in paths:
            continue
        if archive.getinfo(path).file_size > 256 << 10:
            doc.limited = True
            continue
        try:
            props = plistlib.loads(doc.entry(archive, path))
        except (ExpatError, ValueError, plistlib.InvalidFileException, zipfile.BadZipFile):
            doc.limited = True
            continue
        if isinstance(props, dict):
            for key, label in (("fileFormatVersion", "Format version"),
                               ("locale", "Locale"), ("language", "Language")):
                if isinstance(props.get(key), str):
                    doc.row(label, props[key])
        if isinstance(props, list):
            for build in props[-12:]:
                if isinstance(build, str):
                    doc.row("Build history", build)


def saved_images(doc, archive, root, paths, slides):
    candidates = ["preview.jpg", "QuickLook/Thumbnail.jpg", "QuickLook/Thumbnail.png",
                  "preview-web.jpg", "preview-micro.jpg"]
    for i in range(12 if slides else 1):
        names = candidates if i == 0 else []
        if slides:
            names = names + [f"thumbs/st{i}.jpg", f"thumbs/st{i}.png"]
        path = next((root + n for n in names if root + n in paths), None)
        if not path:
            break
        if archive.getinfo(path).file_size > min(doc.remaining, 16 << 20):
            doc.limited = True
            break
        name = f"Slide {i+1}" if slides else "Saved preview"
        sheet = doc.page(name)
        doc.preview(sheet, doc.entry(archive, path))
        doc.row("Saved preview", name, path, sheet)


def iwork(doc, source, kind):
    # A .key may also be an unrelated private key. Never handle it as text.
    if source.read(4) != b"PK\x03\x04":
        raise ValueError(f"Expected a zipped {doc.title} document")
    with zipfile.ZipFile(source) as archive:
        paths = package_members(archive)
        roots = {path.partition("/")[0] for path in paths if "/" in path}
        if any("/" not in path or path.startswith("Index/") for path in paths):
            roots.clear()
        root = next(iter(roots)) + "/" if len(roots) == 1 else ""
        fmt = index_version(doc, archive, root, paths, kind)
        saved_properties(doc, archive, root, paths)
        saved_images(doc, archive, root, paths, kind == "key")
        return fmt


def office(kind):
    doc = Drawing()
    doc.title = TITLES[kind]
    with open("/input", "rb") as source:
        size = os.fstat(source.fileno()).st_size
        if not 0 < size <= 256 << 20:
            raise ValueError("Empty document or larger than 256 MiB")
        fmt = wordperfect(doc, source, size) if kind == "wpd" else iwork(doc, source, kind)
    doc.summary = f"{fmt} · {read_body(doc, kind)}"
    doc.emit()


office(sys.argv[1])
