#!/usr/bin/env python3
"""Refresh offline Solar System assets under an explicitly selected geography assets_dir."""

import argparse
import collections
import csv
import datetime as dt
import gzip
import hashlib
import heapq
import io
import itertools
import json
import math
import os
import random
import re
import shutil
import struct
import subprocess
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

SUBDIR = "solar-catalogs-v1"
MPC = "https://minorplanetcenter.net/iau/MPCORB/MPCORB.DAT.gz"
SBDB = "https://ssd-api.jpl.nasa.gov/sbdb_query.api"
HORIZONS = "https://ssd.jpl.nasa.gov/api/horizons.api"
CFEPS = (
    "https://raw.githubusercontent.com/OSSOS/SurveySimulator/"
    "df7940282acd86f7dc7ced38561ff109e699bd26/data/Models/L7model-3.0-9.0"
)
ROSETTA = (
    "https://pds-smallbodies.astro.umd.edu/holdings/ro-c-multi-5-67p-shape-v2.0/"
    "data/triplate/spc_esa/mtp019/cshp_dv_130_01_lores_obj.obj"
)
ARROKOTH = (
    "https://pds-smallbodies.astro.umd.edu/holdings/pds4-nh_derived-v3.0/"
    "arrokoth_shapemodel_porter2024/arrokoth_porter_2024_v01.obj"
)
CERES = (
    "https://naif.jpl.nasa.gov/pub/naif/DAWN/kernels/dsk/dawn_ceres_grv_icq0128_v2.bds"
)
FLYBYS = (
    ("halley-1986", "DES=1P;CAP < 2446469.9;", "1985-11-01", "1986-05-01", "6 h"),
    ("hale-bopp-1997", "DES=C/1995 O1;", "1997-01-01", "1997-07-01", "6 h"),
    ("neowise-2020", "DES=C/2020 F3;", "2020-06-01", "2020-09-01", "6 h"),
    ("rosetta-67p", "DES=67P;CAP < 2457350;", "2014-07-01", "2016-10-01", "12 h"),
)
MAJOR = {
    1,
    2,
    3,
    4,
    7,
    8,
    10,
    15,
    16,
    24,
    29,
    31,
    52,
    65,
    87,
    88,
    90,
    107,
    253,
    433,
    511,
    588,
    624,
    617,
    659,
    911,
    1143,
    1172,
    1437,
    1867,
    21900,
}
FIELDS = (
    "designation",
    "name",
    "population",
    "source",
    "diameter_km",
    "absolute_magnitude",
    "q",
    "e",
    "inclination",
    "node",
    "apsis",
    "perihelion_jd",
    "resonance",
    "m1",
    "k1",
)


def fetch(url, limit):
    """Fetch one bounded response, retrying transient service failures serially."""
    for attempt in range(3):
        try:
            with urllib.request.urlopen(url, timeout=160) as response:
                data = response.read(limit + 1)
            if len(data) > limit:
                raise ValueError(f"Response exceeds {limit} bytes: {url}")
            return data
        except (urllib.error.URLError, TimeoutError) as error:
            if attempt == 2 or (
                isinstance(error, urllib.error.HTTPError)
                and error.code not in {429, 500, 502, 503, 504}
            ):
                raise
            time.sleep(2**attempt)


def compress_bytes(data, level):
    if os.sys.version_info >= (3, 14):
        from compression import zstd

        return zstd.compress(data, level=level)
    if shutil.which("zstd"):
        return subprocess.run(
            ["zstd", "-q", f"-{level}", "-c"],
            input=data,
            stdout=subprocess.PIPE,
            check=True,
        ).stdout
    import zstandard

    return zstandard.ZstdCompressor(level=level).compress(data)


def atomic_write(path, data):
    fd, temporary = tempfile.mkstemp(prefix=f".{path.name}.", dir=path.parent)
    try:
        with os.fdopen(fd, "wb") as stream:
            stream.write(data)
        os.replace(temporary, path)
    finally:
        if os.path.exists(temporary):
            os.unlink(temporary)


def source(root, name, url, limit):
    path = root / name
    if not path.exists():
        atomic_write(path, fetch(url, limit))
    return path


def write_catalog(root, file, rows):
    with tempfile.TemporaryFile(mode="w+", encoding="utf-8", newline="") as buffer:
        writer = csv.writer(buffer)
        writer.writerow(FIELDS)
        writer.writerows((*row, *([None] * (len(FIELDS) - len(row)))) for row in rows)
        buffer.seek(0)
        atomic_write(root / file, buffer.read().encode())


def sbdb(fields, **params):
    request = urllib.parse.urlencode({**params, "fields": fields, "full-prec": "true"})
    reply = json.loads(fetch(f"{SBDB}?{request}", 45_000_000))
    if reply.get("fields") != fields.split(","):
        raise ValueError(reply.get("message", "Unexpected JPL SBDB result"))
    return reply["data"]


def packed_epoch(epoch):
    base36 = lambda digit: int(digit, 36)
    stamp = dt.datetime(
        base36(epoch[0]) * 100 + int(epoch[1:3]),
        base36(epoch[3]),
        base36(epoch[4]),
        tzinfo=dt.UTC,
    )
    return 2440587.5 + stamp.timestamp() / 86400.0


def perihelion(epoch, a, anomaly):
    anomaly = (anomaly + 180) % 360 - 180
    return epoch - anomaly / 360.0 * math.tau * math.sqrt(a**3 / 0.00029591220828412)


def parse_mpc(line):
    match = re.match(r"\((\d+)\)\s*(.*)", line[166:194].strip())
    if not match or not line[105:106].isdigit() or int(line[105]) > 2:
        return None
    if int(line[123:126]) < 4:
        return None
    designation, name = match.groups()
    a, e, inclination = map(float, (line[92:103], line[70:79], line[59:68]))
    q, apo = a * (1 - e), a * (1 + e)
    # MPC orbit type 8 (Jupiter Trojan) is encoded in the low six flag bits.
    flags = int(line[161:165], 16)
    if flags & 63 == 8:
        population = "JupiterTrojan"
    elif 2.06 <= a <= 3.35 and q > 1.67 and apo < 4.6:
        population = "MainBelt"
    else:
        return None
    epoch = packed_epoch(line[20:25])
    row = (
        designation,
        name or designation,
        population,
        "Minor Planet Center MPCORB",
        None,
        line[8:13].strip(),
        q,
        e,
        inclination,
        float(line[48:57]),
        float(line[37:46]),
        perihelion(epoch, a, float(line[26:35])),
        None,
    )
    return row, a


def read_mpc_rows(archive):
    with gzip.open(archive, "rt", encoding="latin1") as stream:
        for line in stream:
            if len(line) >= 194 and line[92:103].strip():
                try:
                    parsed = parse_mpc(line)
                except (ValueError, IndexError):
                    continue
                if parsed is not None:
                    yield parsed


def mpc_rows(root, diameters):
    archive = source(root, "MPCORB.DAT.gz", MPC, 180_000_000)
    global_sample = []
    strata = collections.defaultdict(list)
    essential = {}
    for row, a in read_mpc_rows(archive):
        identifier = int(row[0])
        if identifier in MAJOR or row[2] == "JupiterTrojan":
            essential[identifier] = row
            continue
        score = -int.from_bytes(
            hashlib.blake2b(row[0].encode(), digest_size=8).digest(), "big"
        )
        entry = (score, identifier, row)
        cell = (int(a / 0.025), int(row[8] / 4))
        for heap, cap in ((strata[cell], 12), (global_sample, 32_000)):
            if len(heap) < cap:
                heapq.heappush(heap, entry)
            elif entry > heap[0]:
                heapq.heapreplace(heap, entry)
    for _, identifier, row in global_sample:
        essential[identifier] = row
    for heap in strata.values():
        for _, identifier, row in heap:
            essential[identifier] = row
    main_count = sum(row[2] == "MainBelt" for row in essential.values())
    if main_count < 20_000:
        raise ValueError(f"MPC archive yielded only {main_count} main-belt objects")
    for identifier, row in sorted(essential.items()):
        yield (*row[:4], diameters.get(row[0]), *row[5:])


def jpl_rows(data, population):
    for (
        designation,
        name,
        q,
        e,
        inc,
        node,
        apsis,
        tp,
        diameter,
        magnitude,
        *activity,
    ) in data:
        if None in (q, e, inc, node, apsis, tp):
            continue
        yield (
            designation,
            name.strip(),
            population(designation),
            "JPL Small-Body Database",
            diameter,
            magnitude,
            q,
            e,
            inc,
            node,
            apsis,
            tp,
            None,
            *activity,
        )


def model_rows(root):
    path = source(root, "L7model-3.0-9.0", CFEPS, 10_000_000)
    with path.open() as stream:
        for line_no, line in enumerate(stream):
            if line.startswith("#"):
                continue
            a, e, inc, node, apsis, anomaly, h, _, component, *ratio = line.split()
            if (
                float(h) > 8.5
                or hashlib.blake2b(str(line_no).encode(), digest_size=1).digest()[0]
                > 198
            ):
                continue
            a, e = float(a), float(e)
            resonant = component == "resonant"
            factor = float(ratio[1]) / float(ratio[0]) if resonant else None
            yield (
                f"CFEPS-{line_no}",
                "CFEPS synthetic object",
                "Resonant" if resonant else "Classical",
                "CFEPS L7 Survey Simulator, H_g ≤ 8.5",
                None,
                h,
                a * (1 - e),
                e,
                inc,
                node,
                apsis,
                perihelion(2453157.5, a, float(anomaly)),
                factor,
            )


def distant_model_rows():
    # Detached: OSSOS XXIX, Beaudoin et al. (2023), nominal model in
    # Sections II and IV, 48–250 AU and q break at 40.5 AU.
    # Scattering: illustrative parametric steady-state sample with the
    # a^-1.5 slope discussed in OSSOS XXIX, Section V. Its perihelion
    # band and inclination width represent Neptune-crossing geometry.
    rng = random.Random(20240619)

    def power(minimum, maximum, exponent):
        integral = 1 + exponent
        return rng.uniform(minimum**integral, maximum**integral) ** (1 / integral)

    def inclination(sigma):
        # Rayleigh proposal supplies the i factor in sin(i) times a Gaussian.
        while True:
            angle = math.radians(sigma * math.sqrt(-2.0 * math.log1p(-rng.random())))
            if 0.0 < angle < math.pi and rng.random() < math.sin(angle) / angle:
                return math.degrees(angle)

    for population, count in [("Detached", 8000), ("Scattering", 10000)]:
        for index in range(count):
            if population == "Detached":
                a = power(48, 250, -2.5)
                q = (
                    rng.uniform(34, 40.5)
                    if rng.random() < 0.79
                    else rng.uniform(40.5, 49)
                )
                while q >= a:
                    q = rng.uniform(40.5, 49)
                inc = inclination(20)
                source_name = "OSSOS XXIX nominal detached model, H_r < 8.66"
            else:
                a = power(35, 250, -1.5)
                q = rng.uniform(28, 35)
                inc = inclination(15)
                source_name = "Illustrative steady-state scattering model, H_r < 8.66"
            magnitude = (
                math.log10(rng.uniform(10 ** (0.6 * 3.0), 10 ** (0.6 * 8.66))) / 0.6
            )
            yield (
                f"{population}-{index}",
                f"Synthetic {population.lower()} object",
                population,
                source_name,
                None,
                magnitude,
                q,
                1.0 - q / a,
                inc,
                rng.uniform(0, 360),
                rng.uniform(0, 360),
                perihelion(2453157.5, a, rng.uniform(0, 360)),
                None,
            )


JPL_FIELDS = "pdes,full_name,q,e,i,om,w,tp,diameter,H"


def comet_catalog(root):
    comets = sbdb(f"{JPL_FIELDS},M1,K1", **{"sb-kind": "c", "sb-xfrag": "1"})
    write_catalog(root, "comets.csv", jpl_rows(comets, lambda _: "Comet"))


def unpack_designation(packed):
    if re.fullmatch(r"[IJKL]\d{2}[A-Z][0-9A-Za-z]\d[A-Z]", packed):
        century = int(packed[0], 36)
        sequence = (
            "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz".index(
                packed[4]
            )
            * 10
            + int(packed[5])
        )
        return f"{century}{packed[1:3]} {packed[3]}{packed[6]}{sequence or ''}"
    return packed.lstrip("0")


def known_tnos(root):
    archive = source(
        root,
        "OSSOS_B.CDS",
        "https://raw.githubusercontent.com/OSSOS/ossos.github.io/85760961004aaca274d64b4231222c8331b04904/OSSOS_B.CDS",
        2_000_000,
    )
    mapping = {
        "cla": "Classical",
        "res": "Resonant",
        "det": "Detached",
        "sca": "Scattering",
    }
    measured = {}
    with archive.open() as stream:
        for line in stream:
            population = mapping.get(line[:3])
            designation = line[260:267].strip()
            if population and designation and line[14:16].strip() == "S":
                measured[unpack_designation(designation)] = population
    named = {
        "134340": "Resonant",
        "90482": "Resonant",
        "28978": "Resonant",
        "136108": "Resonant",
        "136472": "Classical",
        "50000": "Classical",
        "486958": "Classical",
        "90377": "Detached",
        "541132": "Detached",
    }

    def classified(data):
        for row in jpl_rows(data, lambda des: named.get(des, "OtherTno")):
            designation, name = row[:2]
            alternate = re.search(r"\((\d{4} [A-Z]{2}\d*)\)", name)
            classification = measured.get(designation) or (
                measured.get(alternate[1]) if alternate else None
            )
            if classification:
                yield (
                    *row[:2],
                    classification,
                    "JPL Small-Body Database · OSSOS classification",
                    *row[4:],
                )
            else:
                yield row

    write_catalog(
        root, "known-tnos.csv", classified(sbdb(JPL_FIELDS, **{"sb-class": "TNO"}))
    )


def orbit_catalogs(root):
    comet_catalog(root)
    known_tnos(root)
    diameters = sbdb(
        "pdes,diameter",
        **{"sb-class": "MBA", "sb-ns": "n", "sb-cdata": '{"AND":["diameter|GT|0"]}'},
    )
    write_catalog(root, "main-belt.csv", mpc_rows(root, dict(diameters)))
    write_catalog(
        root,
        "modeled-tnos.csv",
        itertools.chain(model_rows(root), distant_model_rows()),
    )


def flyby_assets(root):
    for name, target, start, stop, step in FLYBYS:
        params = {
            "format": "json",
            "COMMAND": f"'{target}'",
            "CENTER": "'500@10'",
            "MAKE_EPHEM": "YES",
            "EPHEM_TYPE": "VECTORS",
            "VEC_TABLE": "2",
            "CSV_FORMAT": "YES",
            "REF_PLANE": "ECLIPTIC",
            "OUT_UNITS": "AU-D",
            "START_TIME": f"'{start}'",
            "STOP_TIME": f"'{stop}'",
            "STEP_SIZE": f"'{step}'",
        }
        data = fetch(f"{HORIZONS}?{urllib.parse.urlencode(params)}", 1_000_000)
        report = json.loads(data).get("result", "")
        if "$$SOE" not in report or "$$EOE" not in report:
            raise ValueError(f"Horizons report {name} has no vectors: {report[:400]}")
        print(
            name,
            next(line for line in report.splitlines() if "Target body name:" in line),
        )
        atomic_write(root / f"{name}.json", data)
    source(root, "67p-mtp019.obj", ROSETTA, 6_000_000)


def rosetta_spacecraft(root):
    params = {
        "format": "json",
        "COMMAND": "'-226'",
        "CENTER": "'500@1000012'",
        "MAKE_EPHEM": "YES",
        "EPHEM_TYPE": "VECTORS",
        "VEC_TABLE": "2",
        "CSV_FORMAT": "YES",
        "REF_PLANE": "ECLIPTIC",
        "OUT_UNITS": "KM-D",
        "TIME_TYPE": "UT",
        "START_TIME": "2015-07-01",
        "STOP_TIME": "2015-10-01",
        "STEP_SIZE": "2 h",
    }
    data = fetch(f"{HORIZONS}?{urllib.parse.urlencode(params)}", 2_000_000)
    report = json.loads(data).get("result", "")
    before, marker, after = report.partition("$$SOE")
    if not marker or " (1000012)" not in before or "JDUT" not in before:
        raise ValueError(
            "Expected Rosetta spacecraft vectors in the comet-centered frame and UT"
        )
    rows, marker, _ = after.partition("$$EOE")
    if not marker:
        raise ValueError("Incomplete Rosetta spacecraft vectors")
    output = io.StringIO()
    writer = csv.writer(output)
    writer.writerow(
        ("unix_seconds", "x_km", "y_km", "z_km", "vx_km_day", "vy_km_day", "vz_km_day")
    )
    for row in csv.reader(rows.strip().splitlines()):
        jd, _, *state = row
        writer.writerow(
            [
                round((float(jd) - 2440587.5) * 86400.0),
                *(value.strip() for value in state[:6]),
            ]
        )
    atomic_write(root / "rosetta-relative.csv", output.getvalue().encode())
    atomic_write(root / "rosetta-relative-source.json", data)


def shape_assets(root):
    source(root, "67p-mtp019.obj", ROSETTA, 6_000_000)
    source(root, "arrokoth-porter-2024.obj", ARROKOTH, 5_000_000)
    # SPICE gives kilometer positions and one-based triangle indices. Optional
    # conversion keeps the desktop mesh loader independent of CSPICE.
    destination = root / "ceres-dawn.obj"
    if destination.exists():
        return
    try:
        import spiceypy as spice
    except ImportError:
        print("Install spiceypy and run --only shapes to convert the Dawn Ceres mesh.")
        return
    path = source(root, "dawn_ceres_grv_icq0128_v2.bds", CERES, 11_000_000)
    handle = spice.dasopr(str(path))
    try:
        segment = spice.dlabfs(handle)
        vertices, plates = spice.dskz02(handle, segment)
        if not (0 < vertices <= 150_000 and 0 < plates <= 300_000):
            raise ValueError("Dawn shape exceeds the mesh conversion budget")
        xyz = spice.dskv02(handle, segment, 1, vertices)
        triangles = spice.dskp02(handle, segment, 1, plates)
        output = io.StringIO()
        output.writelines(f"v {x:.6f} {y:.6f} {z:.6f}\n" for x, y, z in xyz)
        output.writelines(f"f {a} {b} {c}\n" for a, b, c in triangles)
        atomic_write(destination, output.getvalue().encode())
    finally:
        spice.dascls(handle)


GAIA_TAP = "https://gea.esac.esa.int/tap-server/tap/sync"
GAIA_COLUMNS = (
    "source_id",
    "ra",
    "dec",
    "phot_g_mean_mag",
    "bp_rp",
    "parallax",
    "parallax_error",
    "pmra",
    "pmdec",
    "has_xp_sampled",
)


def gaia_response(first, last, depth, limit):
    shift = 59 - 2 * depth
    band = (
        "g.phot_g_mean_mag <= 15"
        if depth == 5
        else "g.phot_g_mean_mag > 15 AND g.phot_g_mean_mag <= 19"
    )
    sql = (
        f"SELECT TOP {limit + 1} {','.join(GAIA_COLUMNS)} FROM gaiadr3.gaia_source AS g "
        f"WHERE g.source_id >= {first << shift} AND g.source_id < {last << shift} AND {band} "
        "AND NOT EXISTS (SELECT 1 FROM gaiadr3.hipparcos2_best_neighbour AS h "
        "WHERE h.source_id=g.source_id)"
    )
    request = urllib.parse.urlencode(
        {"REQUEST": "doQuery", "LANG": "ADQL", "FORMAT": "csv", "QUERY": sql}
    )
    table = csv.DictReader(
        io.StringIO(fetch(f"{GAIA_TAP}?{request}", limit * 225).decode("utf-8"))
    )
    if tuple(table.fieldnames or ()) != GAIA_COLUMNS:
        raise ValueError("Unexpected ESA Gaia TAP response")
    return list(table)


def gaia_tiles(root, first, last, depth):
    # Requests cover at most sixteen bright tiles to keep query size and time
    # bounded. Already completed tiles are reused after interruption.
    if all((root / f"{depth}-{pixel}.zst").exists() for pixel in range(first, last)):
        return
    limit = 100_000 if last - first == 1 else 300_000
    rows = gaia_response(first, last, depth, limit)
    if len(rows) > limit:
        midpoint = (first + last) // 2
        if midpoint == first:
            raise ValueError(f"Gaia tile {depth}:{first} exceeds {limit} sources")
        gaia_tiles(root, first, midpoint, depth)
        gaia_tiles(root, midpoint, last, depth)
        return
    files = collections.defaultdict(lambda: bytearray(b"LCGAIA01"))
    scales = (1000, 1000, 50, 100, 5, 5)
    record = struct.Struct("<Qff6hH")
    for row in rows:
        source = int(row["source_id"])
        tile = source >> (59 - 2 * depth)
        scaled = [
            max(-32767, min(32767, round(float(row[column]) * scale)))
            if row[column]
            else -32768
            for column, scale in zip(GAIA_COLUMNS[3:9], scales)
        ]
        files[tile].extend(
            record.pack(
                source,
                float(row["ra"]),
                float(row["dec"]),
                *scaled,
                int(row["has_xp_sampled"].lower() in {"true", "1"}),
            )
        )
    for tile in range(first, last):
        path = root / f"{depth}-{tile}.zst"
        if path.exists():
            continue
        if len(files[tile]) > 8 + 100_000 * record.size:
            raise ValueError(f"Gaia tile {depth}:{tile} exceeds its runtime limit")
        compressed = compress_bytes(files[tile], 3)
        atomic_write(path, compressed)
    print(
        f"Gaia DR3 level {depth} pixels {first}–{last - 1}: {len(rows):,} sources",
        flush=True,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--assets-dir", required=True, type=Path)
    parser.add_argument(
        "--only",
        choices=("orbits", "comets", "tnos", "flybys", "model", "shapes", "rosetta"),
    )
    gaia = parser.add_mutually_exclusive_group()
    gaia.add_argument(
        "--gaia-bright", action="store_true", help="Build all-sky G ≤ 15 tiles (large)"
    )
    gaia.add_argument(
        "--gaia-tile",
        action="append",
        metavar="DEPTH:PIXEL",
        help="Install a Gaia HEALPix tile (depth 5 for G ≤ 15 or 7 for 15 < G ≤ 19)",
    )
    args = parser.parse_args()
    if args.gaia_bright or args.gaia_tile:
        root = args.assets_dir / "gaia-dr3-v1"
        root.mkdir(parents=True, exist_ok=True)
        if args.gaia_bright:
            for pixel in range(0, 12 * 4**5, 16):
                gaia_tiles(root, pixel, pixel + 16, 5)
        else:
            for value in args.gaia_tile:
                depth, pixel = map(int, value.split(":"))
                if depth not in (5, 7) or not (0 <= pixel < 12 * 4**depth):
                    parser.error(f"Invalid Gaia tile: {value}")
                gaia_tiles(root, pixel, pixel + 1, depth)
        return
    root = args.assets_dir / SUBDIR
    root.mkdir(parents=True, exist_ok=True)
    if args.only == "tnos":
        known_tnos(root)
        return
    if args.only == "comets":
        comet_catalog(root)
        return
    if args.only == "rosetta":
        rosetta_spacecraft(root)
        return
    if args.only == "shapes":
        shape_assets(root)
        return
    if args.only == "model":
        write_catalog(
            root,
            "modeled-tnos.csv",
            itertools.chain(model_rows(root), distant_model_rows()),
        )
        return
    if args.only != "flybys":
        orbit_catalogs(root)
    if args.only != "orbits":
        flyby_assets(root)
        rosetta_spacecraft(root)
        shape_assets(root)


if __name__ == "__main__":
    main()
