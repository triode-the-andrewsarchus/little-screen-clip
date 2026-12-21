"""Convert a checked mission mosaic to the viewer's east-positive, 0° centered grid."""

from pathlib import Path

from PIL import Image, ImageChops, ImageEnhance, ImageFilter, ImageOps, ImageStat

# USGS Europa is 19631 x 9816. Only accept the dimensions in the bundled manifest.
Image.MAX_IMAGE_PIXELS = 200_000_000
# Presentation grades, not calibrated photometry. Preserve the much darker
# leading hemisphere on Iapetus. Reduce the exaggerated UV/IR chroma in the
# Schenk mosaics and raise the white point on the icy inner moons.
# Values are (contrast, midpoint, saturation).
COLOR = {
    501: (1.12, 161, 1.0), 503: (1.10, 147, .87),
    601: (.93, 182, .34), 602: (.87, 211, .36), 603: (.93, 194, .29),
    604: (.95, 185, .34), 605: (1., 176, .34), 608: (1., 124, .61),
    801: (.92, 151, .57),
}
# Gentle display tints for monochrome bases. The near-IR Titan map is the
# surface underneath the separate atmospheric scattering model.
MONO = {
    401: ("#211918", "#ccb4a1"), 402: ("#261e1a", "#d1bca9"),
    502: ("#6e4931", "#fffff6"), 504: ("#211c1a", "#e0d5c4"),
    505: ("#371b13", "#bc7352"), 606: ("#492b15", "#eac07a"),
    607: ("#33271f", "#cfb8a1"), 609: ("#201d1c", "#a49d96"),
    611: ("#3b3835", "#eee6da"), 701: ("#262529", "#edebee"),
    702: ("#1a1818", "#b7b0aa"), 703: ("#292424", "#e5d8cf"),
    704: ("#241d1d", "#dac7bc"), 705: ("#272832", "#f2f3f6"),
    808: ("#191818", "#918d8a"), 901: ("#251f20", "#eae4df"),
}
PARTIAL = {401, 502, 503, 504, 609, 701, 702, 703, 704, 705, 801, 901}


def feather_gaps(image, floor):
    """Use only neighboring tones in data gaps. Do not copy geological features."""
    mask = image.convert("L").point(lambda x: max(0, min(255, (x - floor) * 23)))
    small = (384, 192)
    strength = mask.resize(small, Image.Resampling.BOX)
    # Feather the observed edge. Deep in unobserved regions converge on
    # the measured mean. Tile the low-pass filter across the date line.
    def smooth(channel, radius):
        strip = Image.new("L", (3 * small[0], small[1]))
        for i in range(3):
            strip.paste(channel, (i * small[0], 0))
        return strip.filter(ImageFilter.GaussianBlur(radius)).crop((small[0], 0, 2*small[0], small[1]))

    weights = smooth(strength, 10).tobytes()

    def background(band):
        mean = ImageStat.Stat(band, mask).mean[0]
        low = ImageChops.multiply(band, mask).resize(small, Image.Resampling.BOX)
        values = smooth(low, 10).tobytes()
        # Reduce the influence of quantization where coverage is very low.
        tones = (mean + (v * 255 - mean * w) * min(1, w / 100) / (w + 96)
                 for v, w in zip(values, weights))
        return Image.frombytes("L", small, bytes(max(0, min(255, round(v))) for v in tones))

    fill = Image.merge(image.mode, [background(b) for b in image.split()])
    edge = smooth(strength, 3).point(lambda v: max(0, min(255, (v - 120) * 2.1)))
    mask = ImageChops.multiply(mask, edge.resize(image.size, Image.Resampling.BILINEAR))
    return Image.composite(image, fill.resize(image.size, Image.Resampling.BILINEAR), mask)


def grade(image, body):
    if body in PARTIAL:
        # The nominally black edge of the Triton JPEG has colored noise.
        image = feather_gaps(image, 26 if body == 801 else 5)
    if body in MONO:
        mono = image.convert("L")
        # Use a gentle percentile stretch where the published grayscale is dark.
        if body in {502, 504, 609, 701, 702, 703, 704, 705}:
            stretched = ImageOps.autocontrast(mono, cutoff=(1, .25))
            mono = Image.blend(mono, stretched, .48)
        return ImageOps.colorize(mono, *MONO[body])
    rgb = image.convert("RGB")
    if body not in COLOR:
        return rgb
    contrast, middle, saturation = COLOR[body]
    rgb = ImageEnhance.Color(rgb).enhance(saturation)
    # A shoulder keeps impact rims and ice highlights from clipping to white.
    def curve(x):
        y = middle + contrast * (x - 128)
        if y > 224:
            y = 224 + 31 * (y - 224) / (31 + y - 224)
        return round(max(0, y))
    return rgb.point(curve)


def prepare(spec, source=Path("source"), dest=Path(".")):
    body = spec["id"]
    with Image.open(source, formats=["JPEG", "TIFF", "GIF"]) as raw:
        if raw.size != tuple(spec["input_size"]):
            raise ValueError("Unexpected source dimensions")
        if body == 609:
            # PIA07775 has an annotated frame around its 8 px/degree raster.
            raw = raw.crop((189, 182, 3069, 1622))
        elif body == 808:
            # Stooke's 600 x 300 relief drawing is surrounded by a caption.
            raw = raw.crop((5, 24, 605, 324)).convert("L")
        # Omit thin black print borders at the poles of the color sheets.
        box = (0, 2, raw.width, raw.height - 2) if body in {501, 601, 602, 603, 604, 605, 608} else None
        image = raw.resize(tuple(spec["size"]), Image.Resampling.LANCZOS, box=box)
    # The USGS Galilean grids below and the Cassini maps put 180° in
    # the center. West-positive labels decrease from left to right.
    if body in {502, 503, 504, 601, 602, 603, 604, 605, 606, 608, 609}:
        image = ImageChops.offset(image, image.width // 2, 0)
    image = grade(image, body)
    image.save(dest / "surface-v2.jpg", quality=95, subsampling=0)
    image = image.resize((640, 320), Image.Resampling.LANCZOS, reducing_gap=2.)
    image.save(dest / "preview-v2.jpg", quality=91)
