"""Build the offline workbench character atlas from local Noto fonts and Python UCD."""
from pathlib import Path
import struct
import subprocess
import unicodedata as ucd

from fontTools import unicodedata as metadata
from fontTools.pens.basePen import BasePen
from fontTools.ttLib import TTFont
from PIL import Image, ImageFont

OUTPUT = Path(__file__).resolve().parents[1] / "crates/clip-workbench/assets/glyphs"
NOTO = Path("/usr/share/fonts/noto")
SIDE = 32


def sources():
    yield NOTO / "NotoSans-Regular.ttf"
    yield from sorted(NOTO.glob("NotoSans*-Regular.ttf"))
    yield from sorted(NOTO.glob("Noto*-Regular.ttf"))
    # Monochrome contours preserve face details without color-strike shading.
    yield OUTPUT.parents[2] / "little-clip-render/assets/fonts/NotoEmoji-Regular.ttf"
    yield NOTO / "NotoColorEmoji.ttf"
    yield NOTO.parent / "noto-cjk/NotoSansCJK-Regular.ttc"


def specimen(font, char):
    mask = font.getmask(char, mode="L")
    bounds = mask.getbbox()
    if not bounds:
        return None
    image = Image.frombytes("L", mask.size, bytes(mask)).crop(bounds)
    scale = SIDE / max(image.size)
    size = tuple(max(1, round(n * scale)) for n in image.size)
    tile = Image.new("L", (SIDE, SIDE))
    tile.paste(image.resize(size, Image.Resampling.LANCZOS), tuple((SIDE-n)//2 for n in size))
    # Four samples per byte, most significant first.
    pixels = tile.tobytes().translate(bytes(i >> 6 for i in range(256)))
    return bytes(a << 6 | b << 4 | c << 2 | d for a, b, c, d in zip(*[iter(pixels)] * 4))


class PreviewPen(BasePen):
    """Store the source curves in font units, independent of display scale."""

    def __init__(self, glyphs):
        super().__init__(glyphs)
        self.path = bytearray()

    def command(self, opcode, *points):
        self.path.append(opcode)
        for x, y in points:
            self.path.extend(struct.pack("<hh", round(x), round(y)))

    def _moveTo(self, p):
        self.command(1, p)

    def _lineTo(self, p):
        self.command(2, p)

    def _qCurveToOne(self, control, end):
        self.command(3, control, end)

    def _curveToOne(self, first, second, end):
        self.command(4, first, second, end)

    def _closePath(self):
        self.command(5)


def detail(glyphs, name, font, char):
    if glyphs is None:  # Noto Color Emoji has bitmap strikes only.
        mask = font.getmask(char, mode="L")
        image = Image.frombytes("L", mask.size, bytes(mask)).crop(mask.getbbox())
        return struct.pack("<BHH", 0, *image.size) + image.tobytes()
    pen = PreviewPen(glyphs)
    glyphs[name].draw(pen)
    return pen.path


def write_previews(tiles):
    # Independent frames let the inspector decompress just one page per selection.
    pages = []
    payload = bytearray()
    for i, code in enumerate(sorted(tiles)):
        record = tiles[code][1]
        payload.extend(struct.pack("<I", len(record)))
        payload.extend(record)
        if i % 256 == 255 or i + 1 == len(tiles):
            pages.append(subprocess.check_output(["zstd", "-q", "-9", "-c"], input=payload))
            payload.clear()
    with (OUTPUT / "previews.bin").open("wb") as out:
        offset = (len(pages) + 1) * 4
        for page in pages:
            out.write(struct.pack("<I", offset))
            offset += len(page)
        out.write(struct.pack("<I", offset))
        out.writelines(pages)


def collect():
    tiles = {}
    for path in dict.fromkeys(sources()):
        with TTFont(path, fontNumber=0, lazy=True) as face:
            cmap = face.getBestCmap()
            codes = sorted(cmap.keys() - tiles.keys())
            if not codes:
                continue
            bitmap = path.name == "NotoColorEmoji.ttf"
            glyphs = None if bitmap else face.getGlyphSet()
            font = ImageFont.truetype(path, 109 if bitmap else 64,
                                      layout_engine=ImageFont.Layout.BASIC)
            for code in codes:
                char = chr(code)
                if ucd.category(char)[0] not in "LMNPS" or not ucd.name(char, ""):
                    continue
                tile = specimen(font, char)
                if tile:
                    tiles[code] = tile, detail(glyphs, cmap[code], font, char)
    return tiles


if __name__ == "__main__":
    tiles = collect()
    assert 0x18EE in tiles and len(tiles) > 50000
    write_previews(tiles)
    payload = bytearray()
    for code, (tile, _) in sorted(tiles.items()):
        char = chr(code)
        script = metadata.script_name(metadata.script(char))
        row = f"{char}\t{ucd.category(char)}\t{script}\t{metadata.block(char)}\t{ucd.name(char)}\n"
        payload.extend(row.encode())
        payload.extend(tile)
    subprocess.run(["zstd", "-12", "-q", "-f", "-o", OUTPUT / "atlas.zst"], input=payload, check=True)
    print(f"Unicode {ucd.unidata_version}, {len(tiles)} glyphs")
