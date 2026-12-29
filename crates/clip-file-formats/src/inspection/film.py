"""SMPTE ST 268 header and a display copy of the first DPX image element."""
import subprocess

DESCRIPTORS = {1:"Red", 2:"Green", 3:"Blue", 4:"Alpha", 6:"Luma", 7:"Chroma",
               8:"Depth", 50:"RGB", 51:"RGBA", 52:"ABGR", 100:"CbYCrY",
               101:"CbYACrYA", 102:"CbYCr", 103:"CbYCrA"}
TRANSFER = {0:"User defined", 1:"Printing density", 2:"Linear", 3:"Logarithmic",
            4:"Unspecified video", 5:"SMPTE 274M", 6:"ITU-R BT.709", 7:"ITU-R BT.601 (625)",
            8:"ITU-R BT.601 (525)", 9:"NTSC", 10:"PAL", 11:"Z linear", 12:"Z homogeneous"}
COLOR = {0:"User defined", 1:"Printing density", 4:"Unspecified video", 5:"SMPTE 274M",
         6:"ITU-R BT.709", 7:"ITU-R BT.601 (625)", 8:"ITU-R BT.601 (525)", 9:"NTSC", 10:"PAL"}


def timecode(value):
    parts = []
    for shift, mask in [(24, 63), (16, 127), (8, 127), (0, 63)]:
        byte = (value >> shift) & mask
        if (byte & 15) > 9 or (byte >> 4) > 9:
            return None
        parts.append((byte >> 4)*10 + (byte & 15))
    h, m, s, f = parts
    if h < 24 and m < 60 and s < 60:
        sep = ';' if value & 64 else ':'
        return f"{h:02}:{m:02}:{s:02}{sep}{f:02}"


def image_elements(d, header, number, text, count, width, height):
    for i in range(count):
        at = 780 + 72*i
        desc, transfer, color, bits = header[at+20:at+24]
        encoding = number(at+26, "H")
        model = DESCRIPTORS.get(desc, f"Descriptor {desc}")
        d.row(f"Element {i+1}", f"{model} · {bits} bit",
              f"Transfer · {TRANSFER.get(transfer, transfer)}\nColorimetry · {COLOR.get(color, color)}"
              f"\nPacking · {number(at+24, 'H')}\nEncoding · {encoding}\n{text(at+40,32)}")
        if i == 0:
            d.summary = f"{width} × {height} · {model} · {bits} bit"


def industry_records(d, number, text, offset):
    # Industry sections are optional. Never interpret pixel or user bytes as film metadata.
    industry = number(28)
    if number(24) == 1664 and 256 <= industry <= offset-1664:
        key = [text(p, n) for p,n in [(1664,2),(1666,2),(1668,2),(1670,6),(1676,4)]]
        if any(key):
            d.row("Film edge code", " · ".join(v or "—" for v in key),
                  "Manufacturer · film type · perforation offset · prefix · count")
        for field, at in [("Frame position",1712),("Sequence length",1716),("Held count",1720)]:
            value = number(at)
            if value != 0xffffffff:
                d.row(field, value)
        for field, start, length in [('Film format',1680,32),('Frame ID',1732,32),('Slate',1764,100)]:
            if value := text(start,length):
                d.row(field,value)
        fps = number(1724,'f')
        if 0 < fps < 100000:
            d.row("Film rate", f"{fps:.6g} fps")
        if industry >= 384:
            if stamp := timecode(number(1920)):
                d.row("Timecode", stamp)
                d.summary += f" · {stamp}"
            video = number(1940, 'f')
            if 0 < video < 100000:
                d.row("TV rate", f"{video:.6g} fps")


def film(header, size):
    order = {b"SDPX":">", b"XPDS":"<"}.get(header[:4])
    if not order or len(header) < 1664:
        raise ValueError("Missing DPX file header")

    def number(at, kind='I'):
        return struct.unpack_from(order+kind, header, at)[0]

    def text(at, length):
        return header[at:at+length].split(b'\0')[0].strip(b' \xff').decode('ascii', 'replace')

    offset = number(4)
    count = number(770, "H")
    width, height = number(772), number(776)
    if not (1 <= count <= 8 and 1664 <= offset < size and width and height):
        raise ValueError("Invalid DPX image layout")
    d = Drawing()
    d.title = "Digital Picture Exchange"
    d.page("Film frame")
    d.row("Frame", f"{width} × {height}", f"{text(8,8)} · {'big' if order == '>' else 'little'} endian")
    image_elements(d, header, number, text, count, width, height)
    for field, start, length in [('Creator',160,100), ('Project',260,200), ('Copyright',460,200),
                                 ('Created',136,24), ('Source',1432,100), ('Device',1556,32)]:
        value = text(start,length)
        if value:
            d.row(field,value)

    industry_records(d, number, text, offset)
    return d, width*height


def preview():
    # No image sequence expansion, sidecar reads, network protocols or audio.
    args = ["/usr/bin/ffmpeg", "-nostdin", "-v", "error", "-protocol_whitelist", "file",
            "-max_pixels", "67108864", "-threads", "1", "-f", "dpx_pipe", "-i", "/input",
            "-frames:v", "1", "-an", "-vf",
            "scale=w='min(1440,iw)':h='min(1440,ih)':force_original_aspect_ratio=decrease",
            "-threads", "1", "-f", "image2pipe", "-vcodec", "png", "-pix_fmt", "rgba", "pipe:1"]
    try:
        return subprocess.check_output(args, stderr=subprocess.DEVNULL, timeout=6)
    except (OSError, subprocess.SubprocessError):
        return None


with open('/input','rb') as src:
    doc, pixels = film(src.read(2048), os.fstat(src.fileno()).st_size)
if pixels <= 67108864 and os.stat('/input').st_size <= 512 << 20:
    doc.preview(0, preview())
if not doc.images:
    doc.limited = True
    doc.row("Image unavailable", "Header only", "Unsupported encoding or frame exceeds preview limits.")
else:
    doc.row("Display", "8-bit preview", "Frame values are not graded or transformed using a film LUT.")
doc.emit()
