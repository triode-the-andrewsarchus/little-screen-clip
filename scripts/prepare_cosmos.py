#!/usr/bin/env python3
"""Build the nearby-star, Local Group and interstellar dust packs."""

import argparse
import csv
import io
import json
import math
import struct
import time
from pathlib import Path
from urllib.parse import urlencode
from urllib.request import Request, urlopen

import numpy as np
from prepare_deep_sky import VIZ, bright_stars, compress, table
from prepare_solar_catalogs import HORIZONS, atomic_write, fetch, source

DUST = "https://zenodo.org/records/10658339/files/mean_and_std_healpix.fits"


def fits_range(start, size):
    end = start + size - 1
    req = Request(DUST, headers={"Range": f"bytes={start}-{end}"})
    for attempt in range(5):
        try:
            with urlopen(req, timeout=160) as response:
                if not response.headers.get("Content-Range", "").startswith(
                    f"bytes {start}-{end}/"
                ):
                    raise ValueError("Invalid Edenhofer FITS range")
                data = response.read(size + 1)
                if len(data) == size:
                    return data
                raise OSError("Incomplete dust response")
        except OSError:
            if attempt == 4:
                raise
            time.sleep(3 * (attempt + 1))


def dust(root, progress=None):
    from astropy import units
    from astropy_healpix import HEALPix
    from scipy.ndimage import gaussian_filter

    # Fixed v1.0 FITS layout. Only load the mean shells and radial bin centers.
    hdr = fits_range(2880, 2880)
    if b"786432" not in hdr or b"'MEAN" not in hdr or b"'NEST" not in hdr:
        raise ValueError("Unexpected dust map layout")
    radii = np.frombuffer(fits_range(3246405120, 516 * 4), ">f4")
    if not (68 < radii[0] < 70 and 1240 < radii[-1] < 1260):
        raise ValueError(f"Unexpected radial centers {radii[0]} {radii[-1]}")
    # A Galactic Cartesian volume. The solar cavity inside the first shell
    # has no radial data. Leave it transparent rather than inventing detail.
    n = 256
    axis = ((np.arange(n, dtype=np.float32) + 0.5) / n - 0.5) * 2500
    z, y, x = axis[:, None, None], axis[None, :, None], axis[None, None, :]
    r = np.sqrt(x * x + y * y + z * z)
    indices = np.searchsorted(radii, r).astype(np.int16)
    cube = np.zeros_like(r)
    hp = HEALPix(nside=256, order="nested")
    previous = None
    for lo in range(0, len(radii), 24):
        hi = min(lo + 24, len(radii))
        chunk = fits_range(5760 + lo * 786432 * 4, (hi - lo) * 786432 * 4)
        shells = np.frombuffer(chunk, ">f4").reshape(-1, 786432).astype(np.float32)
        if previous is not None:
            shells = np.vstack((previous, shells))
        previous = shells[-1].copy()
        pos = np.nonzero((indices >= max(1, lo)) & (indices < hi))
        d = r[pos]
        j = indices[pos]
        if d.size:
            px = hp.lonlat_to_healpix(
                np.arctan2(axis[pos[1]], axis[pos[2]]) * units.rad,
                np.arcsin(axis[pos[0]] / d) * units.rad,
            )
            t = (d - radii[j - 1]) / (radii[j] - radii[j - 1])
            k = j - max(0, lo - 1)
            cube[pos] = shells[k - 1, px] * (1 - t) + shells[k, px] * t
        print("Dust shells", hi, flush=True)
        if progress:
            progress(hi / len(radii))
    cube = gaussian_filter(cube, 0.52)
    print("Dust distribution", np.percentile(cube, [50, 80, 90, 95, 99, 99.9, 100]))
    if not np.isfinite(cube).all() or cube.max() <= 0:
        raise ValueError("Invalid dust map")
    packed = (np.clip(np.log1p(2500 * cube) / 3, 0, 1) * 255).astype(np.uint8)
    print("Dust bytes", compress(root / "dust.zst", packed.tobytes()))


def nearby(root):
    url = (
        VIZ
        + "?"
        + urlencode(
            {
                "-source": "J/A+A/649/A6/table1c",
                "-out": "GaiaEDR3,RA_ICRS,DE_ICRS,Dist50,Gmag,BPmag,RPmag,Plx,pmRA,pmDE",
                "-out.max": "unlimited",
            }
        )
    )
    data = source(root, "nearby.tsv", url, 45_000_000)
    bright = bright_stars(root)
    buf = bytearray()
    for row in table(data):
        if not row["Gmag"] or not row["Dist50"]:
            continue
        ra, dec, dist, g, plx, pmra, pmdec = (
            float(row[k])
            for k in ("RA_ICRS", "DE_ICRS", "Dist50", "Gmag", "Plx", "pmRA", "pmDE")
        )
        if g < 14:
            # Match to the existing J2000 bright catalog at its epoch.
            a = math.radians(
                ra - 16 * pmra / 3600000 / max(0.00001, math.cos(math.radians(dec)))
            )
            d = math.radians(dec - 16 * pmdec / 3600000)
            if bright.query(
                [math.cos(a) * math.cos(d), math.sin(a) * math.cos(d), math.sin(d)]
            )[0] < math.radians(3 / 3600):
                continue
        color = (
            float(row["BPmag"]) - float(row["RPmag"])
            if row["BPmag"] and row["RPmag"]
            else math.nan
        )
        buf.extend(
            struct.pack(
                "<Q8f",
                int(row["GaiaEDR3"]),
                ra,
                dec,
                1000 * dist,
                g,
                color,
                plx,
                pmra,
                pmdec,
            )
        )
    if len(buf) < 290000 * 40:
        raise ValueError("Incomplete GCNS")
    print("Nearby stars", len(buf) // 40, compress(root / "nearby.zst", buf))


def angle(text):
    d, m, s = map(float, text.split())
    return math.copysign(abs(d) + m / 60 + s / 3600, d)


def group(root):
    url = (
        VIZ
        + "?"
        + urlencode({"-source": "J/AJ/144/4/catalog", "-out.max": "unlimited"})
        + "&-out.all"
    )
    data = source(root, "group-catalog.tsv", url, 400000)
    # Display radii in pc, orientation in degrees. Use representative sizes for
    # the large galaxies lacking half-light radii in the dwarf compilation.
    major = {
        "The Galaxy": ("Milky Way", 16800, 0, 0),
        "Andromeda": ("Andromeda Galaxy", 23500, 38, 77),
        "Triangulum": ("Triangulum Galaxy", 9300, 23, 54),
        "LMC": ("Large Magellanic Cloud", 5200, 125, 33),
        "SMC": ("Small Magellanic Cloud", 3100, 48, 40),
    }
    objects = []
    for r in table(data):
        if "D" not in r or not r.get("Name"):
            break
        name = r["Name"]
        if name == "Canis Major" or not (r["D"] or name == "The Galaxy"):
            continue
        objects.append(galaxy_entry(r, major))
    if len(objects) < 75:
        raise ValueError("Incomplete Local Group")
    atomic_write(root / "galaxies.json", json.dumps(objects).encode())
    print(len(objects), "galaxies")


def galaxy_entry(r, major):
    def measurement(key, factor=1.0):
        return float(r[key]) * factor if r[key] else None

    name = r["Name"]
    pc = 1000 * float(r["D"] or 8.15)
    inc = math.degrees(math.acos(1 - float(r["Ell"] or 0)))
    title, scale, pa, inc = major.get(
        name, (name, 4 * float(r["R2"] or 350), float(r["PA"] or 0), inc)
    )
    aliases = [title, name, *r["OName"].split(",")]
    if name == "The Galaxy":
        aliases.extend(["Milky Way Galaxy", "Milky Way", "Galactic Center"])
    names = list(dict.fromkeys(a.strip() for a in aliases if a.strip()))
    galaxy = {
        "radius": scale,
        "pa": pa,
        "inclination": inc,
        "morph": r["MType"],
        "half_light": measurement("R2"),
        "velocity": measurement("HRV"),
        "primary": name == "The Galaxy",
        # Preserve nulls. A missing gas measurement is not a non-detection.
        "central_v": measurement("muV"),
        "mean_v": measurement("muEff"),
        "axis_ratio": 1 - float(r["Ell"]) if r["Ell"] else None,
        "stellar_mass": measurement("Mass", 1e6),
        "hi_mass": measurement("M.HI", 1e6),
        "metallicity": measurement("[Fe/H]"),
        "stream": r["S"] == "h",
    }
    return {
        "names": names,
        "kind": "Galaxy",
        "ra": angle(r["RAJ2000"]) * 15,
        "dec": angle(r["DEJ2000"]),
        "pc": pc,
        "span": 2 * math.degrees(math.atan(scale / pc)),
        "galaxy": galaxy,
        "mag": measurement("VMag"),
    }



def cosmic_web(root):
    """ICRS comoving Mpc and a survey-specific weight. Keep modeled continuations in a separate file."""
    def sample(name, catalog, fields, limit):
        query = urlencode({"-source": catalog, "-out": fields, "-out.max": "unlimited"})
        path = source(root, name + ".tsv", VIZ + "?" + query, limit)
        keys = fields.split(",")
        return np.array([[float(row[key] or "nan") for key in keys]
                         for row in table(path) if row.get(keys[0])]).T

    def directions(ra, dec):
        ra, dec = np.radians(ra), np.radians(dec)
        return np.column_stack([np.cos(ra)*np.cos(dec), np.sin(ra)*np.cos(dec), np.sin(dec)])

    # Convert luminosity distances to approximate comoving distances.
    ra, dec, dist, n, velocity = sample("flows", "J/ApJ/944/94/groups",
        "RAJ2000,DEJ2000,Dist,Ngal,Vcmb", 3_000_000)
    radius = dist / (1.0 + velocity / 299792.458)
    groups = np.column_stack([directions(ra, dec)*radius[:, None], 1 + np.log1p(n)])
    groups = groups[(radius > 3.2) & np.isfinite(groups).all(axis=1)]

    # Independent 2MRS brightness tracers. The linear Hubble approximation
    # is only used at low redshift. Nearby peculiar motions distort depth.
    ra, dec, cz, mag = sample("2mrs", "J/ApJS/199/26/table3",
        "RAJ2000,DEJ2000,cz,Kcmag", 4_000_000)
    radius = cz / 70.0
    galaxies = np.column_stack([directions(ra, dec)*radius[:, None],
                                np.clip(0.3 + (11.75-mag)*0.17, 0.15, 0.99)])
    galaxies = galaxies[(radius > 5.) & (radius < 275.) & np.isfinite(galaxies).all(axis=1)]

    # Tempel et al. 2014 eq. 1: rotate the SDSS survey basis back to ICRS.
    # Each point is a sample of a fitted spine, not an individual galaxy.
    ids, points, x, y, z, distance, confidence = sample("web", "J/MNRAS/438/3465/table2",
        "ID,IDpt,x,y,z,D,vmap", 24_000_000)
    node, tilt = np.radians([95., 32.5])
    c, s, a, b = np.cos(node), np.sin(node), np.cos(tilt), np.sin(tilt)
    axes = np.array([[c,s,0],[-s*a,c*a,b],[s*b,-c*b,a]])
    xyz = np.column_stack([x,y,z]) @ axes
    if (len(np.unique(ids)) != 15421 or len(np.unique(points)) != 275599
            or not np.allclose(np.linalg.norm(xyz,axis=1),distance,atol=.002)
            or not np.all((confidence > 0) & (confidence <= 1))
            or len(groups)<37_000 or len(galaxies)<40_000):
        raise ValueError("Incomplete cosmic survey or inconsistent coordinate system")
    web = np.column_stack([xyz / .70, -confidence])
    from prepare_galactic import modeled_web
    data = np.vstack([groups,galaxies,web]).astype("<f4")
    # Catalog point IDs preserve order along each fitted spine.
    order = np.lexsort((points, ids))
    modeled_web(root, groups[:, :3], web[order, :3], ids[order])
    print("Cosmicflows groups, 2MRS galaxies, SDSS samples, packed bytes",
          len(groups), len(galaxies), len(web), compress(root / "cosmic-web.zst", data.tobytes()))


def probes(root):
    tracks = []
    for number in [1, 2]:
        params = {
            "format": "json",
            "COMMAND": f"'{-30 - number}'",
            "CENTER": "'500@10'",
            "MAKE_EPHEM": "YES",
            "EPHEM_TYPE": "VECTORS",
            "VEC_TABLE": "1",
            "CSV_FORMAT": "YES",
            "REF_PLANE": "ECLIPTIC",
            "OUT_UNITS": "AU-D",
            "START_TIME": "1977-09-06",
            "STOP_TIME": "2040-01-01",
            "STEP_SIZE": "'30 d'",
        }
        data = json.loads(fetch(HORIZONS + "?" + urlencode(params), 1000000))
        report = data.get("result", "")
        if "$$SOE" not in report:
            raise ValueError(report[-470:])
        rows = csv.reader(
            io.StringIO(report.split("$$SOE")[1].split("$$EOE")[0].strip())
        )
        tracks.append([[float(r[i]) for i in (0, 2, 3, 4)] for r in rows])
        print("Voyager", number, tracks[-1][-1])
    atomic_write(root / "voyager.json", json.dumps(tracks).encode())


# Reid et al. (2019), Table 2. Kink azimuth and radius, two pitches,
# measured azimuth interval and arm width. Beyond the fits softly extrapolate.
ARMS = [
    (18, 4.46, -1, 19.5, 5, 54, 0.14),
    (23, 4.91, 14.1, 12.1, 0, 104, 0.23),
    (24, 6.04, 17.1, 1, 2, 97, 0.27),
    (9, 8.26, 11.4, 11.4, -8, 34, 0.31),
    (40, 8.87, 10.3, 8.7, -23, 115, 0.35),
    (18, 12.24, 3, 9.4, -16, 71, 0.65),
]


def spiral(r, theta):
    total = np.zeros_like(r)
    for kink, r0, left, right, start, end, width in ARMS:
        beta = (theta - kink + 180) % 360 - 180
        measured = np.clip(beta, start - kink, end - kink)
        pitch = np.where(beta < 0, left, right)
        center = r0 * np.exp(
            -np.deg2rad(
                measured * np.tan(np.deg2rad(pitch)) + (beta - measured) * 0.225
            )
        )
        weight = np.exp(-(((beta - measured) / (18 if r0 == 8.26 else 130)) ** 2))
        total += weight * np.exp(-0.5 * ((r - center) / (width + 0.09)) ** 2)
    return total


def density(root):
    from scipy.ndimage import gaussian_filter, zoom

    rng = np.random.default_rng(8551)
    axis = (np.arange(1024) + 0.5) / 512 - 1
    y, x = np.meshgrid(axis, axis, indexing="ij")
    r = np.hypot(x, y)
    theta = np.arctan2(y, -x)
    noise = sum(
        zoom(rng.standard_normal((n, n)), 1024 // n, order=1) * w
        for n, w in [
            (16, 0.4),
            (32, 0.5),
            (64, 0.6),
            (128, 0.5),
            (256, 0.45),
            (512, 0.32),
            (1024, 0.28),
        ]
    )
    arms = spiral(r * 16.8 + 0.13 * noise, np.degrees(theta))
    # Taper the less constrained far side into a second arm pattern. This
    # approximate two-fold symmetry is a rendering prior, not a measurement.
    far = np.clip((x + 0.12) * 3, 0, 1)
    arms += far * 0.57 * spiral(r * 16.8 + 0.17 * noise, np.degrees(theta) + 171)
    # Independent Gaia DR3 young-cluster tracers, in the Galactic plane.
    path = source(
        root.parent / "deep-sky-v1",
        "clusters.tsv",
        VIZ
        + "?"
        + urlencode({"-source": "J/A+A/686/A42/clusters"})
        + "&-out.all&-out.max=unlimited",
        16000000,
    )
    knots = np.zeros_like(r)
    for row in table(path):
        if row["logAge50"] and float(row["logAge50"]) < 8 and row["Type"] == "o":
            lon = math.radians(float(row["GLON"]))
            d = float(row["dist50"]) * math.cos(math.radians(float(row["GLAT"])))
            i, j = (
                round(512 + d * math.sin(lon) / 32.8125),
                round(512 + (d * math.cos(lon) - 8150) / 32.8125),
            )
            if 0 <= i < 1024 and 0 <= j < 1024:
                knots[i, j] += 1
    print("Young cluster tracers", knots.sum())
    knots = np.minimum(gaussian_filter(knots, 3) * 32, 1)
    fall = np.clip((1 - r) * 5, 0, 1)
    disk = np.exp(-2.25 * r)
    floc = np.exp(noise * 0.65)
    bar = np.exp(
        -(((0.89 * x - 0.45 * y) / 0.23) ** 2) - ((0.45 * x + 0.89 * y) / 0.064) ** 2
    )
    old = (disk * (0.78 + 0.18 * arms + 0.05 * noise) + 0.5 * bar) * fall
    young = (arms * 0.67 + 0.045) * floc * fall * np.clip(
        r * 6 - 0.45, 0, 1
    ) + knots * 0.42
    lanes = np.roll(arms, 4, axis=1)
    dust = (lanes * 0.54 + 0.12) * floc * fall * np.clip(r * 8 - 0.35, 0, 1)
    image = np.stack([old, young, dust], axis=-1)
    print(
        "Galactic density bytes",
        compress(
            root / "disk.zst", (np.clip(image, 0, 1) * 255).astype("u1").tobytes()
        ),
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--assets-dir", required=True, type=Path)
    tasks = [nearby, group, probes, density, dust, cosmic_web]
    parser.add_argument("--only", choices=[f.__name__ for f in tasks])
    args = parser.parse_args()
    root = args.assets_dir / "cosmos-v1"
    root.mkdir(parents=True, exist_ok=True)
    (root.parent / "deep-sky-v1").mkdir(exist_ok=True)
    for task in tasks:
        if args.only in (None, task.__name__):
            task(root)
