"""Pack nearby cloud cutouts and the Local Bubble into a single R8 texture."""

import json
import math
import urllib.request

import numpy as np
from prepare_deep_sky import compress
from prepare_galactic import GAL
from prepare_solar_catalogs import atomic_write, source
from scipy.ndimage import gaussian_filter, map_coordinates
from scipy.spatial import cKDTree

# Zucker et al. (2021), Harvard Dataverse 10.7910/DVN/IADP7W.
# Original WCS orientation, one parsec per voxel. XYZ offsets are in texels.
CLOUDS = [
    (4327236, "Cepheus molecular clouds|Cepheus Flare", (0, 176, 0)),
    (4327245, "Lupus molecular clouds|Lupus cloud complex", (144, 0, 0)),
    (4327237, "Perseus molecular cloud|Perseus cloud", (0, 176, 173)),
    (4327238, "Ophiuchus and Pipe clouds|Pipe Nebula|Rho Ophiuchi", (129, 176, 173)),
    (4327241, "Taurus molecular cloud|Taurus cloud", (176, 0, 107)),
    (4327243, "Orion A|Orion molecular cloud|Orion 3D", (176, 0, 190)),
    (4327244, "Lambda Orionis cloud|Lambda Orionis", (214, 104, 0)),
    (4327239, "Chamaeleon and Musca|Chamaeleon cloud|Musca cloud", (176, 96, 107)),
    (4327240, "Corona Australis cloud|CrA cloud", (214, 168, 99)),
    (4327246, "Orion B|Orion molecular cloud B", (144, 104, 0)),
]


def download(root, key, limit):
    return source(
        root,
        f"{key}.fits",
        urllib.request.Request(
            f"https://dataverse.harvard.edu/api/access/datafile/{key}",
            headers={"User-Agent": "LittleMap/1.0 (astronomy data downloader)"},
        ),
        limit,
    )


def cutout(root, key):
    path = download(root, key, 16_000_000)
    with path.open("rb") as file:
        header = file.read(2880).decode("ascii")
        fields = {
            header[j : j + 8].strip(): header[j + 10 : j + 30].strip()
            for j in range(0, 2880, 80)
        }
        dims = [int(fields[f"NAXIS{i}"]) for i in (3, 2, 1)]
        center = (
            np.array([float(fields[f"CRVAL{i}"]) for i in (1, 2, 3)])
            + (np.array(dims[::-1]) + 1) / 2
        )
        if (
            fields.get("BITPIX") != "-32"
            or "END" not in fields
            or max(dims) > 220
            or min(dims) < 40
        ):
            raise ValueError("Unexpected cloud FITS layout")
        raw = np.fromfile(file, ">f4", count=math.prod(dims)).reshape(dims)
        if not np.isfinite(raw).all() or raw.max() < 50:
            raise ValueError("Invalid hydrogen density")
    return center, raw


def bubble(root):
    # O'Neill et al. (2024) A0.5 table, Harvard Dataverse 10.7910/DVN/INB1RB.
    # Interpolate peak distance and asymmetric widths on a spherical grid.
    path = download(root, 8943783, 140_000_000)
    with path.open("rb") as file:
        header = file.read(8640)
    if (
        path.stat().st_size != 138421440
        or b"d_inner " not in header
        or b"npeak " not in header
    ):
        raise ValueError("Unexpected Local Bubble table")
    data = np.memmap(path, mode="r", dtype=">f8", offset=8640, shape=(786432, 22))
    # Forty sightlines have no fitted wall. Interpolate from adjacent
    # directions using the same nearest-angle lookup as the rest of the sky.
    valid = np.isfinite(data[:,5])
    if valid.sum() < 786000:
        raise ValueError("Incomplete Local Bubble table")
    data = data[valid][:,:16].astype("f")
    xyz = data[:, :3] / data[:, 5, None]
    if not np.allclose(np.linalg.norm(xyz, axis=1), 1.0, atol=0.001):
        raise ValueError("Invalid shell directions")
    b, l = np.mgrid[-np.pi / 2 : np.pi / 2 : 361j, -np.pi : np.pi : 721j]
    directions = np.stack(
        (np.cos(l) * np.cos(b), np.sin(l) * np.cos(b), np.sin(b)), axis=-1
    )
    indices = cKDTree(xyz).query(directions)[1]
    surface = data[indices][:, :, [5, 7, 14, 15]].astype("f")
    axis = (np.arange(176) - 87.5) * 7.25
    y, x = np.meshgrid(axis, axis, indexing="ij")
    lon = np.degrees(np.arctan2(y, x)) * 2 + 360
    result = []
    for z in axis:
        r = np.sqrt(x * x + y * y + z * z)
        lat = np.degrees(np.arcsin(z / r)) * 2 + 180
        d, n, inner, outer = [
            map_coordinates(a, [lat, lon], order=1) for a in np.moveaxis(surface, 2, 0)
        ]
        width = np.where(r < d, d - inner, outer - d)
        profile = np.exp(-1.7 * ((r - d) / np.maximum(6, width)) ** 2)
        result.append(profile * np.clip(np.log1p(6 * n) / 4.9, 0, 1))
    return gaussian_filter(np.array(result, dtype="f"), 0.48)


def record(names, center, dimensions, offset, scale):
    x, y, z = center @ GAL
    pc = np.linalg.norm(center)
    radius = float(max(dimensions) * scale / 2)
    shell = scale > 1
    return {
        "names": names.split("|"),
        "kind": "Local cavity" if shell else "Molecular cloud",
        "pc": float(pc),
        "ra": math.degrees(math.atan2(y, x)) % 360,
        "dec": math.degrees(math.asin(z / pc)) if pc else 0.0,
        "radius": radius,
        "span": 90 if shell else math.degrees(2 * math.atan(radius / pc)),
        "medium": {"size": dimensions, "offset": offset, "scale": scale},
    }


def prepare(root):
    atlas = np.zeros((320,) * 3, "u1")
    opacity = np.zeros((144,) * 3, "f")
    atlas[144:, :176, :176] = np.rint(bubble(root) * 255)
    objects = [
        record(
            "Local Bubble|Local Chimney|Solar cavity",
            np.zeros(3),
            [176] * 3,
            [0, 0, 144],
            7.25,
        )
    ]
    for key, names, offset in CLOUDS:
        center, raw = cutout(root, key)
        dims = raw.shape[::-1]
        dst = tuple(slice(o, o + n) for o, n in zip(offset[::-1], raw.shape))
        if atlas[dst].any():
            raise ValueError("Overlapping cloud cutouts")
        # Taper the edges of the published rectangular fields.
        for i, n in enumerate(raw.shape):
            x = np.arange(n)
            raw *= np.clip(np.minimum(x, n - 1 - x) / 6, 0, 1).reshape(
                tuple(-1 if j == i else 1 for j in range(3))
            )
        atlas[dst] = np.rint(255 * np.clip(np.log1p(raw / 4.0) / 5, 0, 1))
        # A lower resolution extinction grid for the star vertex shader.
        z, y, x = np.nonzero(raw > 2.0)
        cells = [
            np.floor((a - (n - 1) / 2 + c) / 6 + 72).astype(int)
            for a, n, c in zip([z, y, x], raw.shape, center[::-1])
        ]
        accum = np.bincount(
            np.ravel_multi_index(cells, opacity.shape),
            weights=raw[z, y, x],
            minlength=opacity.size,
        )
        np.maximum(opacity, accum.reshape(opacity.shape) / 216.0, out=opacity)
        objects.append(record(names, center, dims, offset, 1))
    atlas[:144, :144, :144] = np.rint(255 * np.clip(np.log1p(opacity) / 4.8, 0, 1))
    atomic_write(root / "medium.json", json.dumps(objects, ensure_ascii=False).encode())
    print(
        "Local Bubble and cloud bytes", compress(root / "medium.zst", atlas.tobytes())
    )
