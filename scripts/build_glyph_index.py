"""Build the offline workbench character atlas from local Noto fonts and Python UCD."""
from pathlib import Path
import subprocess
import unicodedata as ucd

from fontTools import unicodedata as metadata
from fontTools.ttLib import TTFont
from PIL import Image, ImageFont

OUTPUT = Path(__file__).resolve().parents[1] / "crates/clip-workbench/assets/glyphs"
NOTO = Path("/usr/share/fonts/noto")
SIDE = 32


def sources():
    yield NOTO / "NotoSans-Regular.ttf"
    yield from sorted(NOTO.glob("NotoSans*-Regular.ttf"))
    yield from sorted(NOTO.glob("Noto*-Regular.ttf"))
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


def collect():
    tiles = {}
    for path in dict.fromkeys(sources()):
        with TTFont(path, fontNumber=0, lazy=True) as face:
            codes = sorted(face.getBestCmap().keys() - tiles.keys())
        font = ImageFont.truetype(path, 109 if "Emoji" in path.name else 64,
                                  layout_engine=ImageFont.Layout.BASIC)
        for code in codes:
            char = chr(code)
            if ucd.category(char)[0] not in "LMNPS" or not ucd.name(char, ""):
                continue
            tile = specimen(font, char)
            if tile:
                tiles[code] = tile
    return tiles


if __name__ == "__main__":
    tiles = collect()
    assert 0x18EE in tiles and len(tiles) > 50000
    payload = bytearray()
    for code, tile in sorted(tiles.items()):
        char = chr(code)
        script = metadata.script_name(metadata.script(char))
        row = f"{char}\t{ucd.category(char)}\t{script}\t{metadata.block(char)}\t{ucd.name(char)}\n"
        payload.extend(row.encode())
        payload.extend(tile)
    subprocess.run(["zstd", "-12", "-q", "-f", "-o", OUTPUT / "atlas.zst"], input=payload, check=True)
    print(f"Unicode {ucd.unidata_version}, {len(tiles)} glyphs")
