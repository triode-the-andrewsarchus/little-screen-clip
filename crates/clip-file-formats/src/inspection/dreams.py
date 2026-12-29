"""Passive Procreate Dreams container inspection. Never interpret its edit history."""
import zlib

BLOCK = 65536
MAGIC = b'Valkyrie'
PNG = b'\x89PNG\r\n\x1a\n'


def png_end(data):
    # Validate every chunk, including the checksum across any rejoined blocks.
    if data[8:16] != b'\0\0\0\rIHDR':
        return 0
    pos = 8
    for _ in range(4096):
        if pos + 12 > len(data):
            break
        end = pos + 8 + int.from_bytes(data[pos:pos+4], 'big')
        if end+4 > len(data) or zlib.crc32(data[pos+4:end]) != int.from_bytes(data[end:end+4], 'big'):
            break
        if data[pos+4:pos+8] == b'IEND':
            return end+4
        pos = end + 4
    return 0


def recover(window, offset, budget):
    # Some saved images straddle equal-size records. Only accept a possible
    # header width if the complete PNG survives, including its IEND.
    view = memoryview(window)
    data = view[offset:offset+(4 << 20)]
    if end := png_end(data):
        return bytes(data[:end])
    boundary = (offset//BLOCK + 1)*BLOCK
    if window[boundary:boundary+8] != MAGIC:
        return None
    stop = boundary
    while stop < boundary + 16*BLOCK and window[stop:stop+8] == MAGIC:
        stop += BLOCK
    for skip in range(8, 257, 4):
        budget[0] -= stop-offset
        if budget[0] < 0:
            return None
        candidate = b''.join([view[offset:boundary]] +
            [view[p+skip:p+BLOCK] for p in range(boundary, stop, BLOCK)])
        if end := png_end(candidate):
            return candidate[:end]
    return None


def scan(doc, start, data, budget):
    offset = data.find(PNG)
    for _ in range(32):
        if offset < 0 or len(doc.images) >= 6:
            return
        picture = recover(data, offset, budget)
        if picture and picture not in doc.images.values():
            w,h = struct.unpack_from('>II', picture, 16)
            if 0 < w <= 8192 and 0 < h <= 8192 and w*h <= 16000000:
                page = doc.page(f"Image {len(doc.sheets)+1}")
                doc.row(doc.sheets[page], f"{w} × {h}", f"Embedded PNG at byte {start+offset:,}", page)
                doc.preview(page, picture)
        offset = data.find(PNG,offset+8)


def read_dreams(f):
    size = os.fstat(f.fileno()).st_size
    if f.read(8) != MAGIC or size < 32:
        raise ValueError("Expected a Procreate Dreams Valkyrie document")
    if size > BLOCK and os.pread(f.fileno(),8,BLOCK) != MAGIC:
        raise ValueError("Unrecognized Dreams block layout")
    doc = Drawing()
    doc.title = "Procreate Dreams"
    doc.limited = True
    doc.row("Document", "Valkyrie", f"{size:,} bytes · {(size+BLOCK-1)//BLOCK:,} blocks")
    doc.row("Coverage", "Embedded images only",
            "The movie timeline and layers are unavailable. Saved images may be earlier versions or source media.")
    budget = [96 << 20]
    span = 256*BLOCK
    starts = [0] if size <= span else [0, max(span, ((size-1)//BLOCK-255)*BLOCK)]
    for start in starts:
        data = os.pread(f.fileno(), span, start)
        scan(doc, start, data, budget)
    doc.summary = f"Valkyrie · {size:,} bytes · embedded images found {len(doc.images)}"
    if not doc.images:
        doc.row("Preview unavailable", "No verified PNG", "Checked up to 16 MiB at either end of the document.")
    return doc


with open('/input','rb') as src:
    read_dreams(src).emit()
