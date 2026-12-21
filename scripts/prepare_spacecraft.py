"""Pack NASA mission GLBs into textured triangle batches and sample JPL tracks."""

import csv
import datetime as dt
import hashlib
import io
import json
import math
import struct
from urllib.parse import urlencode

import numpy as np
import trimesh
from PIL import Image

from prepare_solar_catalogs import HORIZONS, atomic_write, compress_bytes, fetch, source

RECORD = (
    "https://science.nasa.gov/wp-content/uploads/2024/03/voyager-gold-record-front.jpg"
)
MODELS = {
    "voyager": (
        "https://assets.science.nasa.gov/content/dam/science/psd/solar/2023/09/v/Voyager.glb",
        "5338241f2e89e9cfe3ebb82f519b4cad64c97e66883cccba6fdda98667aec731",
    ),
    "hubble": (
        "https://assets.science.nasa.gov/content/dam/science/psd/solar/2023/09/h/Hubble.glb",
        "e6a40640d6846e8f5d9438821ebe2d7de730c8dadba1cc9dfdbcc148ff1052cd",
    ),
    "webb": (
        "https://raw.githubusercontent.com/nasa/NASA-3D-Resources/11ebb4ee043715aefbba6aeec8a61746fad67fa7/3D%20Models/James%20Webb%20Space%20Telescope%20%28B%29/James%20Webb%20Space%20Telescope%20%28B%29.glb",
        "4958e61e5a564f2efcc32cd516b9d36ea0b9bc644f64dbcfe182ce8a422ae526",
    ),
    "roman": (
        "https://raw.githubusercontent.com/nasa/NASA-3D-Resources/11ebb4ee043715aefbba6aeec8a61746fad67fa7/3D%20Models/Nancy%20Grace%20Roman%20Space%20Telescope%20%28B%29/Nancy%20Grace%20Roman%20Space%20Telescope%20%28B%29.glb",
        "23b01c53522452bf67608f908240c2e2f909700d2998c04153d025a275e28b71",
    ),
    "parker": (
        "https://raw.githubusercontent.com/nasa/NASA-3D-Resources/11ebb4ee043715aefbba6aeec8a61746fad67fa7/3D%20Models/Parker%20Solar%20Probe/Parker%20Solar%20Probe.glb",
        "4d26e84efd29a78c5d07e474f6272bb111668b58da5a7555e305a65c72ddb1c5",
    ),
    "horizons": (
        "https://assets.science.nasa.gov/content/dam/science/psd/solar/2023/09/n/New_Horizons.glb",
        "cf152d8cea17c4a83711041cb0d29ca1d980bfafa084ada2656569ea92cdd73f",
    ),
    "eagle": (
        "https://raw.githubusercontent.com/nasa/NASA-3D-Resources/11ebb4ee043715aefbba6aeec8a61746fad67fa7/3D%20Models/Apollo%20Lunar%20Module/Apollo%20Lunar%20Module.glb",
        "379101dfcee399267addf771709107c35e826b0b9e5233272f123e4c8a585c4e",
    ),
    "pioneer": (
        "https://raw.githubusercontent.com/nasa/NASA-3D-Resources/11ebb4ee043715aefbba6aeec8a61746fad67fa7/3D%20Models/Pioneer%2010/Pioneer%2010.glb",
        "81443a7fa01cca0dda878cd27692b3307f9c332c4eb8e55a844499d7b350573c",
    ),
}

# The deep-space trajectories use heliocentric ecliptic AU.
TRACKS = [
    (-31, "1977-09-06", "2040-01-01", "15 d"),
    (-32, "1977-08-21", "2040-01-01", "15 d"),
    (-23, "1972-03-04", "2040-01-01", "15 d"),
    (-24, "1973-04-07", "2040-01-01", "15 d"),
    (-98, "2006-01-20", "2040-01-01", "5 d"),
    (-96, "2018-08-13", "2032-12-31", "12 h"),
    (-170, "2021-12-26", "2031-12-01", "1 d"),
    (-211, "2026-09-01", "2028-12-01", "1 d"),
]


def hubble_orbit():
    # Interpolate orbital phase, not a chord through Earth between daily positions.
    # Horizons -48 is periodically extended with new tracking data.
    stop = dt.datetime.now(dt.timezone.utc).date()
    params = dict(
        format="json",
        COMMAND="'-48'",
        CENTER="'500@399'",
        MAKE_EPHEM="YES",
        EPHEM_TYPE="ELEMENTS",
        CSV_FORMAT="YES",
        REF_PLANE="FRAME",
        OUT_UNITS="KM-S",
        START_TIME="1990-04-26",
        STOP_TIME=stop.isoformat(),
        STEP_SIZE="'1 d'",
    )
    report = json.loads(fetch(HORIZONS + "?" + urlencode(params), 7200000)).get(
        "result", ""
    )
    if "$$SOE" not in report:
        raise ValueError(f"Missing Hubble orbit data: {report[-240:]}")
    rows = csv.reader(io.StringIO(report.split("$$SOE")[1].split("$$EOE")[0].strip()))
    # Epoch, semimajor axis (km), ascending node and argument of latitude (degrees).
    # Discard spurious low axes during shuttle servicing (see Horizons -48).
    return [
        [
            float(r[0]) - 2451545,
            round(float(r[11]), 3),
            round(float(r[5]), 5),
            round((float(r[6]) + float(r[10])) % 360, 5),
        ]
        for r in rows
        if 6700 < float(r[11]) < 7100
    ]


def trajectory(code, start, stop, step):
    params = dict(
        format="json",
        COMMAND=f"'{code}'",
        CENTER="'500@10'",
        MAKE_EPHEM="YES",
        EPHEM_TYPE="VECTORS",
        VEC_TABLE="1",
        CSV_FORMAT="YES",
        REF_PLANE="ECLIPTIC",
        OUT_UNITS="AU-D",
        START_TIME=start,
        STOP_TIME=stop,
        STEP_SIZE=f"'{step}'",
    )
    report = json.loads(fetch(HORIZONS + "?" + urlencode(params), 4500000)).get(
        "result", ""
    )
    if "$$SOE" not in report:
        raise ValueError(f"Missing JPL data for {code}: {report[-240:]}")
    rows = csv.reader(io.StringIO(report.split("$$SOE")[1].split("$$EOE")[0].strip()))
    return [
        [float(r[0]) - 2451545, *[round(float(x), 9) for x in r[2:5]]] for r in rows
    ]


def vertices(mesh, tiles):
    # The source GLBs use base color factors or textured materials.
    # Keep unwrapped UVs for materials that repeat across a seam.
    mat = getattr(mesh.visual, "material", None)
    tile = -1
    uv = np.zeros((len(mesh.vertices), 2))
    color = getattr(mat, "baseColorFactor", None)
    rgb = np.ones(3) if color is None else (color[:3] / 255.0) ** (1 / 2.2)
    image = getattr(mat, "baseColorTexture", None)
    if image is not None and mesh.visual.uv is not None:
        key = hashlib.sha256(image.tobytes()).digest()
        if key not in tiles:
            tiles[key] = (len(tiles), image.convert("RGB"))
        tile = tiles[key][0]
        uv[:] = mesh.visual.uv
        uv[:, 1] = 1 - uv[:, 1]
    values = np.column_stack(
        [mesh.vertices, mesh.vertex_normals, uv, np.tile([*rgb, tile], (len(uv), 1))]
    )
    return values[mesh.faces.reshape(-1)]


def pack_glb(data):
    scene = trimesh.load_scene(io.BytesIO(data), file_type="glb", process=False)
    tiles = {}
    batch = np.concatenate([vertices(mesh, tiles) for mesh in scene.dump()]).astype(
        "<f4"
    )
    xyz = batch[:, :3]
    xyz -= (xyz.max(axis=0) + xyz.min(axis=0)) * 0.5
    xyz /= np.linalg.norm(xyz, axis=1).max()
    if not np.isfinite(batch).all() or len(batch) > 450000:
        raise ValueError("Unexpected spacecraft geometry")
    cols = math.ceil(math.sqrt(len(tiles)))
    stream = io.BytesIO()
    if cols:
        atlas = Image.new("RGB", (cols * 768, cols * 768))
        for i, tile in tiles.values():
            atlas.paste(
                tile.resize((768, 768), Image.Resampling.LANCZOS),
                (768 * (i % cols), 768 * (i // cols)),
            )
        atlas.save(stream, format="JPEG", quality=94, subsampling=0)
    header = struct.pack("<8sII", b"LCcraft1", len(batch), cols)
    return compress_bytes(header + batch.tobytes() + stream.getvalue(), 8)


def prepare(root):
    for name, (url, checksum) in MODELS.items():
        data = source(root, name + ".glb", url, 15000000).read_bytes()
        if hashlib.sha256(data).hexdigest() != checksum:
            raise ValueError(f"NASA has changed the {name} model")
        packed = pack_glb(data)
        print(name, len(packed), flush=True)
        atomic_write(root / (name + ".craft"), packed)
    atomic_write(root / "golden-record.jpg", fetch(RECORD, 2000000))
    paths = {str(code): trajectory(code, *args) for code, *args in TRACKS}
    paths["-48"] = hubble_orbit()
    atomic_write(
        root / "missions.json", json.dumps(paths, separators=(",", ":")).encode()
    )
