#!/usr/bin/env python3
"""Build the optional Galactic-plane texture from NASA SVS Deep Star Maps 2020."""

import argparse
from pathlib import Path

import numpy as np
import OpenImageIO as oiio
from prepare_solar_catalogs import atomic_write, compress_bytes, source
from scipy.ndimage import gaussian_filter, map_coordinates

URL = "https://assets.science.nasa.gov/content/dam/science/cds/svs/a000000/a004800/a004851/milkyway_2020_16k_gal.exr"
# ICRS to Galactic, also used by world.frag.
ROTATION = np.array(
    [
        [-0.05487556, -0.87343709, -0.48383502],
        [0.49410943, -0.44482963, 0.74698224],
        [-0.86766615, -0.19807637, 0.45598378],
    ]
)
WIDTH, HEIGHT = 8192, 1536


def scanlines(path, width, rows):
    image = oiio.ImageInput.open(str(path))
    if not image:
        raise ValueError(f"Could not open {path}")
    try:
        if (image.spec().width, image.spec().height) != (width, width // 2):
            raise ValueError(f"Wrong map dimensions for {path}")
        start = width // 4 - rows // 2
        rgb = image.read_scanlines(start, start + rows, 0, 0, 3, oiio.FLOAT)
        if rgb is None or not np.isfinite(rgb).all():
            raise ValueError(f"Invalid pixels in {path}")
        return np.maximum(rgb, 0, out=rgb)
    finally:
        image.close()


def reference(path):
    # Mirror clip_geography::sky::diffuse_background in display space.
    rgb = scanlines(path, 4096, 2048)
    rgb = np.rint(np.minimum(rgb * 1.4, 1) ** (1 / 2.2) * 255).astype(np.uint8)
    blocks = (
        rgb.reshape(512, 4, 1024, 4, 3)
        .transpose(0, 2, 1, 3, 4)
        .reshape(512, 1024, 16, 3)
    )
    rank = np.argsort(
        blocks @ np.array([2, 5, 1], dtype=np.uint16), axis=2, kind="stable"
    )
    return (
        np.take_along_axis(blocks, rank[:, :, 3:8, None], 2).mean(2).astype(np.float32)
    )


def sample_reference(base):
    # Work in strips so reprojection needs no full-resolution coordinate grid.
    result = np.empty((HEIGHT, WIDTH, 3), dtype=np.float32)
    step = 2 * np.pi / WIDTH
    lon = (WIDTH / 2 - np.arange(WIDTH) - 0.5) * step
    for row in range(0, HEIGHT, 64):
        lat = (HEIGHT / 2 - np.arange(row, row + 64)[:, None] - 0.5) * step
        v = np.stack(
            np.broadcast_arrays(
                np.cos(lat) * np.cos(lon), np.cos(lat) * np.sin(lon), np.sin(lat)
            ),
            axis=-1,
        )
        x, y, z = np.moveaxis(v @ ROTATION, -1, 0)
        uv = [
            (0.5 - np.arcsin(z) / np.pi) * 512 - 0.5,
            (0.5 - np.arctan2(y, x) / (2 * np.pi)) * 1024 - 0.5,
        ]
        for c in range(3):
            result[row : row + 64, :, c] = map_coordinates(
                base[:, :, c], uv, order=1, mode="grid-wrap"
            )
    return result


def blur(rgb, sigma):
    return gaussian_filter(rgb, (sigma, sigma, 0), mode=("nearest", "wrap", "nearest"))


def prepare(root):
    root.mkdir(parents=True, exist_ok=True)
    base = reference(root / "starmap_2020_4k.exr")
    path = source(root, URL.split("/")[-1], URL, 400_000_000)
    # Bin in linear light. Limit isolated bright Gaia sources before smoothing
    # so the point pass remains responsible for individually visible stars.
    raw = scanlines(path, WIDTH * 2, HEIGHT * 2)
    rgb = raw.reshape(HEIGHT, 2, WIDTH, 2, 3).mean((1, 3))
    del raw
    clipped = np.minimum(rgb, 2.2 * blur(rgb, 2))
    band = 255 * np.minimum(blur(clipped, 0.8) * 1.4, 1) ** (1 / 2.2)
    anchor = sample_reference(base)
    # Compare broad dust lanes before matching. A flipped longitude or a
    # coordinate-frame mix-up would otherwise ghost the Galactic center.
    low = blur(band, 10)
    correlation = np.corrcoef(low[::8, ::8, 1].ravel(), anchor[::8, ::8, 1].ravel())[
        0, 1
    ]
    if not correlation > 0.75:
        raise ValueError(f"Galactic alignment check failed ({correlation:.3f})")
    band *= np.clip((blur(anchor, 10) + 1) / (low + 1), 0.5, 4)
    pixels = np.clip(np.rint(band), 0, 255).astype(np.uint8)
    packed = compress_bytes(pixels.tobytes(), 6)
    atomic_write(root / "milkyway-8192x1536.rgb.zst", packed)
    print(f"Galactic band aligned (r={correlation:.3f}), {len(packed):,} bytes")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--assets-dir", required=True, type=Path)
    prepare(parser.parse_args().assets_dir / "sky-v1")
