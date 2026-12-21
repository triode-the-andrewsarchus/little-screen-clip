#!/usr/bin/env python3
"""Pack bounded, survey-based sky overlays for the Solar System viewer."""

import argparse
import csv
import io
import json
import math
import struct
from pathlib import Path
from urllib.parse import urlencode
from urllib.request import Request

import numpy as np
from PIL import Image
from prepare_solar_catalogs import atomic_write, compress_bytes, fetch, source
from scipy.ndimage import gaussian_filter, median_filter
from scipy.spatial import cKDTree

VIZ = "https://vizier.cfa.harvard.edu/viz-bin/asu-tsv"
HIPS = "https://alasky.cds.unistra.fr/hips-image-services/hips2fits"
NAMES = {
    4289: "Omicron Velorum Cluster",
    4293: "Southern Pleiades",
    4423: "Pleiades|M45|Seven Sisters",
    4424: "Hyades",
    4430: "Coma Star Cluster",
    4441: "",
    4444: "",
    4450: "Owl Cluster",
    4460: "",
    4461: "Double Cluster · h Persei|Double Cluster",
    4462: "Double Cluster · Chi Persei|Double Cluster",
    4465: "M34",
    4500: "M38",
    4502: "M36",
    4505: "M37",
    4511: "M35",
    4527: "Rosette Cluster",
    4532: "Christmas Tree Cluster",
    4537: "M41",
    4585: "Southern Beehive",
    4590: "",
    4591: "M48",
    4598: "Beehive Cluster|Praesepe|M44",
    4606: "M67",
    4624: "Wishing Well Cluster",
    4641: "Jewel Box",
    4649: "Omega Centauri",
    4652: "M3",
    4673: "M5",
    4680: "",
    4686: "M4",
    4699: "Hercules Cluster|M13|Great Globular Cluster",
    4704: "Northern Jewel Box",
    4738: "",
    4743: "Butterfly Cluster|M6",
    4753: "Ptolemy Cluster|M7",
    4759: "Lagoon Cluster",
    4774: "Eagle Cluster|M16",
    4780: "",
    4787: "M22",
    4793: "Wild Duck Cluster|M11",
    4796: "M54",
    4812: "M55",
    4844: "M15",
    4848: "M30",
    4868: "M52",
    4870: "Caroline's Rose",
}


def table(path):
    with path.open() as data:
        rows = csv.DictReader(
            (s for s in data if s.strip() and not s.startswith("#")), delimiter="\t"
        )
        next(rows)
        next(rows)
        for row in rows:
            yield {k: v.strip() for k, v in row.items()}


def compress(path, data):
    packed = compress_bytes(data, 5)
    atomic_write(path, packed)
    return len(packed)


def bright_stars(root):
    # The normal catalog already draws HYG stars. Match directions at J2000.
    with (root.parent / "sky-v1" / "hygdata_v41.csv").open() as data:
        angles = np.array(
            [
                (float(r["rarad"]), float(r["decrad"]))
                for r in csv.DictReader(data)
                if r["hip"] or r["hr"] or float(r["mag"]) <= 6.5
            ]
        )
    ra, dec = angles.T
    return cKDTree(
        np.stack(
            [np.cos(ra) * np.cos(dec), np.sin(ra) * np.cos(dec), np.sin(dec)], axis=1
        )
    )


def pack_members(root, chosen, members):
    bright = bright_stars(root)
    points = bytearray()
    counts = dict.fromkeys(chosen, 0)
    seen = set()
    for star in members:
        i = int(star["ID"])
        sid = int(star["GaiaDR3"])
        if sid in seen or float(star["Prob"]) < 0.5:
            continue
        seen.add(sid)
        if float(star["Gmag"]) < 13:
            ra, dec = map(
                math.radians, [float(star["_RA.icrs"]), float(star["_DE.icrs"])]
            )
            if bright.query(
                [
                    math.cos(ra) * math.cos(dec),
                    math.sin(ra) * math.cos(dec),
                    math.sin(dec),
                ]
            )[0] < math.radians(3 / 3600):
                continue
        distance = float(chosen[i]["dist50"])
        # Retain nearby parallaxes within the cluster's extent. More distant
        # candidates share the inferred group distance.
        plx = float(star["Plx"] or 0)
        if (
            distance < 200
            and plx > 0
            and abs(1000 / plx - distance) < 4 * float(chosen[i]["r50pc"])
        ):
            distance = 1000 / plx
        color = (
            float(star["BPmag"]) - float(star["RPmag"])
            if star["BPmag"] and star["RPmag"]
            else math.nan
        )
        points.extend(
            struct.pack(
                "<Q5f",
                sid,
                float(star["_RA.icrs"]),
                float(star["_DE.icrs"]),
                distance,
                float(star["Gmag"]),
                color,
            )
        )
        counts[i] += 1
    return points, counts


def clusters(root):
    url = (
        VIZ
        + "?"
        + urlencode({"-source": "J/A+A/686/A42/clusters"})
        + "&-out.all&-out.max=unlimited"
    )
    rows = table(source(root, "clusters.tsv", url, 16_000_000))
    chosen = {int(r["ID"]): r for r in rows if int(r["ID"]) in NAMES}
    if chosen.keys() != NAMES.keys():
        raise ValueError("Incomplete cluster catalog")
    params = {
        "-source": "J/A+A/686/A42/members",
        "ID": ",".join(map(str, chosen)),
        "Prob": ">=0.5",
        "Gmag": "<=19",
        "-out": "ID,GaiaDR3,Prob,_RA.icrs,_DE.icrs,Plx,Gmag,BPmag,RPmag",
        "-out.max": "unlimited",
    }
    url = VIZ + "?" + urlencode(params)
    members = table(source(root, "members.tsv", url, 36_000_000))
    points, counts = pack_members(root, chosen, members)
    objects = []
    for i, r in chosen.items():
        if not counts[i]:
            raise ValueError(f"No members in {r['Name']}")
        designation = r["Name"].replace("_", " ")
        names = NAMES[i].split("|") if NAMES[i] else []
        names.append(designation)
        names.extend(s.replace("_", " ") for s in r["AllNames"].split(",") if s)
        age = 10 ** (float(r["logAge50"]) - 6) if r["logAge50"] else None
        objects.append(
            {
                "names": list(dict.fromkeys(names)),
                "kind": "Open cluster" if r["Type"] == "o" else "Globular cluster",
                "ra": float(r["_RA.icrs"]),
                "dec": float(r["_DE.icrs"]),
                "pc": float(r["dist50"]),
                "span": 4 * float(r["r50"]),
                "members": int(r["N"]),
                "sample": counts[i],
                "age": age,
                "mass": float(r["MassTot"]) if r["MassTot"] else None,
                "radius": float(r["r50pc"]),
            }
        )
    size = compress(root / "members-v1.zst", points)
    atomic_write(root / "clusters-v1.json", json.dumps(objects).encode())
    print(
        len(objects),
        "clusters,",
        len(points) // 28,
        "members,",
        size,
        "compressed bytes",
    )


# NGC, common name, alias, kind, approximate distance in light years, survey
# field width in degrees. Distances from NASA Hubble Messier/Caldwell and APOD.
NEBULAE = [
    (1976, "Orion Nebula", "M42", "Star-forming region", 1500, 2.2),
    (6523, "Lagoon Nebula", "M8", "Star-forming region", 5200, 1.9),
    (6611, "Eagle Nebula", "M16", "Star-forming region", 7000, 1.7),
    (6618, "Omega Nebula", "M17", "Star-forming region", 5500, 1.15),
    (6514, "Trifid Nebula", "M20", "Star-forming region", 5000, 0.91),
    (1952, "Crab Nebula", "M1", "Supernova remnant", 6500, 0.235),
    (2068, "Messier 78", "M78", "Reflection nebula", 1600, 0.65),
    (6853, "Dumbbell Nebula", "M27", "Planetary nebula", 1200, 0.32),
    (6720, "Ring Nebula", "M57", "Planetary nebula", 2000, 0.068),
    (650, "Little Dumbbell Nebula", "M76", "Planetary nebula", 3400, 0.125),
    (3587, "Owl Nebula", "M97", "Planetary nebula", 2600, 0.16),
    (7293, "Helix Nebula", "C63", "Planetary nebula", 650, 0.73),
    (3372, "Carina Nebula", "C92", "Star-forming region", 7500, 3.0),
    (2237, "Rosette Nebula", "C49", "Emission nebula", 5200, 2.5),
    (7000, "North America Nebula", "C20", "Emission nebula", 2600, 3.7),
    (1499, "California Nebula", "Sh2-220", "Emission nebula", 1000, 4.0),
    (281, "Pacman Nebula", "IC 11", "Emission nebula", 9500, 1.0),
    (2024, "Flame Nebula", "Sh2-277", "Star-forming region", 1400, .8),
    (6888, "Crescent Nebula", "C27", "Wind-blown shell", 5000, .62),
    (7023, "Iris Nebula", "C4", "Reflection nebula", 1300, .62),
    (2359, "Thor’s Helmet", "Thor's Helmet", "Wind-blown shell", 12000, .55),
    (6334, "Cat’s Paw Nebula", "Cat's Paw Nebula", "Star-forming region", 5500, 1.4),
    (6992, "Eastern Veil Nebula", "C33", "Supernova remnant", 2400, 2.1),
    (7380, "Wizard Nebula", "Sh2-142", "Emission nebula", 7200, 1.0),
]
SIZE = 1024
GRID = 6

# ESA/Hubble image pages https://esahubble.org/images/{release}/ give
# J2000 center, field width (arcmin), and north angle (+ right of vertical).
# The last column is the square field width in arcmin. Wide fields first,
# so a smaller image can replace its parent when the detail resolves.
HUBBLE = [
    ("heic0707a", "Carina core|Carina Mosaic", 7500, "10:44:28.80", "-59:35:47.49", 24.60, 50.3, 11.8),
    ("heic1206a", "Tarantula Nebula|30 Doradus|NGC 2070", 170000, "05:38:17.08", "-69:07:33.23", 13.41, -35., 10.7),
    ("heic2007a", "Cosmic Reef|NGC 2014|NGC 2020", 163000, "05:32:23.35", "-67:42:04.23", 11.37, -24., 7.8),
    ("heic1509a", "Gum 29|Westerlund 2|RCW 49", 20000, "10:24:06.50", "-57:45:48.42", 7.44, -8.8, 5.56),
    ("heic1307a", "Horsehead Nebula|Barnard 33|B33", 1300, "05:41:00.99", "-02:27:11.92", 5.78, -103., 5.77),
    ("heic1608a", "Bubble Nebula|NGC 7635|C11", 8000, "23:20:42.09", "+61:11:28.39", 5.19, -33.6, 4.92),
    ("heic1501a", "Pillars of Creation|M16 pillars", 7000, "18:18:52.72", "-13:50:21.97", 4.53, -35., 4.52),
    ("heic0715a", "NGC 3603|Gum 38b", 20000, "11:15:08.61", "-61:15:44.76", 3.24, -61.6, 3.22),
    ("heic0514a", "N90|NGC 602|N 90", 170000, "00:59:07.21", "-72:10:29.12", 2.69, 181.2, 2.68),
    ("opo0006a", "Keyhole Nebula|Carina Keyhole|NGC 3372 Keyhole|Keyhole", 7500, "10:44:43.22", "-59:38:56.60", 3.95, -182.5, 2.53),
    ("heic0305a", "Omega Nebula front|M17 ridge", 5500, "18:20:47.34", "-16:09:20.44", 1.79, -177.6, 1.45),
    ("opo0006a", "Finger of God|Defiant Finger|God's Birdie|Keyhole Finger", 7500, "10:44:43.22", "-59:38:56.60", 3.95, -182.5, 1.04),
]


def hubble_image(root, release):
    variant = "publicationjpg" if release in {
        "heic0707a", "heic1206a", "heic2007a", "heic1509a", "heic1608a", "heic1501a"
    } else "large"
    url = f"https://cdn.esahubble.org/archives/images/{variant}/{release}.jpg"
    request = Request(url, headers={"User-Agent": "LittleScreenClip/1.0 (offline astronomy atlas)"})
    path = source(root, release + ".jpg", request, 16_000_000)
    with Image.open(path) as image:
        if image.format != "JPEG" or max(image.size) > 4096:
            raise ValueError(f"Unexpected ESA/Hubble image for {release}")
        return image.convert("RGB")


def hubble_field(root, spec, index):
    release, names, ly, ra, dec, width, north, span = spec
    image = hubble_image(root, release)
    ra, dec = angle(ra) * 15, angle(dec)
    c, s = math.cos(math.radians(north)), math.sin(math.radians(north))
    # Center the isolated globule in the upper left of the WFPC2 mosaic.
    finger = names.startswith("Finger")
    x, y = (.122, .252) if finger else (.5, .5)
    dx, dy = x - .5, (y - .5) * image.height / image.width
    ra -= (c * dx + s * dy) * width / (60 * math.cos(math.radians(dec)))
    dec += (s * dx - c * dy) * width / 60
    # Inverse map the north-up, east-left sky tangent plane onto the source.
    scale = image.width * span / (SIZE * width)
    affine = (c*scale, -s*scale, x*image.width - (c-s)*scale*SIZE/2,
              s*scale, c*scale, y*image.height - (s+c)*scale*SIZE/2)
    field = image.transform((SIZE, SIZE), Image.Transform.AFFINE, affine, Image.Resampling.BICUBIC)
    obj = dict(names=names.split("|"), survey="NASA/ESA Hubble · " + release,
               ra=ra, dec=dec, pc=ly/3.26156, span=span/60, tile=index,
               kind="Dark nebula" if finger or release == "heic1307a" else "Nebula")
    return obj, field



def angle(s):
    d, m, sec = map(float, s.split(":"))
    return math.copysign(abs(d) + m / 60 + sec / 3600, d)


def survey(hips, ra, dec, span):
    url = (
        HIPS
        + "?"
        + urlencode(
            {
                "hips": "CDS/P/" + hips,
                "ra": ra,
                "dec": dec,
                "fov": span,
                "width": SIZE,
                "height": SIZE,
                "projection": "TAN",
                "coordsys": "icrs",
                "format": "jpg",
            }
        )
    )
    with Image.open(io.BytesIO(fetch(url, 4_000_000))) as image:
        if image.size != (SIZE, SIZE):
            raise ValueError("Unexpected HiPS field")
        rgb = np.asarray(image.convert("RGB"), np.float32)
    # Suppress compact point sources and remove local sky pedestal.
    floor = np.percentile(rgb, 15, axis=(0, 1))
    filtered = median_filter(rgb, size=(5, 5, 1))
    return np.maximum(0, np.minimum(rgb, filtered + 6) - floor)


def nebulae(root):
    path = source(
        root,
        "NGC.csv",
        "https://raw.githubusercontent.com/mattiaverga/OpenNGC/master/database_files/NGC.csv",
        8_000_000,
    )
    with path.open() as catalog:
        ngc = {r["Name"]: r for r in csv.DictReader(catalog, delimiter=";")}
    atlas = Image.new("RGB", (GRID * SIZE, GRID * SIZE))
    objects = []
    for i, (n, name, alias, kind, ly, span) in enumerate(NEBULAE):
        entry = ngc[f"NGC{n:04d}"]
        ra, dec = angle(entry["RA"]) * 15, angle(entry["Dec"])
        channel = {
            6853: "PanSTARRS/DR1/color-z-zg-g",
            6720: "PanSTARRS/DR1/color-z-zg-g",
            650: "SDSS9/color",
            3587: "SDSS9/color",
        }.get(n, "DSS2/color")
        label = channel.split("/")[0]
        rgb = survey(channel, ra, dec, span)
        if kind == "Star-forming region":
            # Near-IR structure in dust lanes and saturated optical cores.
            ir = survey("2MASS/color", ra, dec, span)
            rgb = rgb * 0.65 + np.sqrt(ir * 255) * 0.52
            # The Galactic bulge is already present in the all-sky layer.
            # Subtract the local field so the overlay adds only cloud structure.
            rgb = np.maximum(rgb - np.percentile(rgb, 55, axis=(0, 1)), 0)
            label += " + 2MASS"
        elif n in (6720, 1952):
            ir = survey("2MASS/color", ra, dec, span)
            rgb = rgb * 0.3 + ir * [1.2, 0.68, 0.54]
            label += " + 2MASS"
        gain = np.clip(202 / max(1, np.percentile(rgb, 99.85)), 0.65, 3.0)
        field = gaussian_filter(rgb * gain, (0.58, 0.58, 0))
        field = Image.fromarray(np.clip(field, 0, 255).astype(np.uint8))
        atlas.paste(field, (i % GRID * SIZE, i // GRID * SIZE))
        names = [name, alias, f"NGC {n}"]
        if alias.startswith("M"):
            names.append("Messier " + alias[1:])
        if alias == "M17":
            names.append("Swan Nebula")
        objects.append(
            {
                "names": names,
                "survey": label,
                "ra": ra,
                "dec": dec,
                "pc": ly / 3.26156,
                "kind": kind,
                "span": span,
                "major": float(entry["MajAx"]),
                "mag": float(entry["V-Mag"]) if entry["V-Mag"] else None,
                "tile": i,
            }
        )
        print(name, round(gain, 2))
    for i, spec in enumerate(HUBBLE, len(objects)):
        obj, field = hubble_field(root, spec, i)
        atlas.paste(field, (i % GRID * SIZE, i // GRID * SIZE))
        objects.append(obj)
    if len(objects) != GRID**2:
        raise ValueError("Incomplete nebula atlas")
    stream = io.BytesIO()
    atlas.save(stream, format="JPEG", quality=94, subsampling=0)
    if stream.tell() > 38_000_000:
        raise ValueError("Nebula atlas exceeds its storage budget")
    atomic_write(root / "nebulae-v2.jpg", stream.getvalue())
    atomic_write(root / "nebulae-v2.json", json.dumps(objects).encode())
    print("Nebula atlas", stream.tell(), "compressed bytes")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--assets-dir", required=True, type=Path)
    parser.add_argument("--only", choices=("clusters", "nebulae"))
    args = parser.parse_args()
    root = args.assets_dir / "deep-sky-v1"
    root.mkdir(parents=True, exist_ok=True)
    if args.only != "nebulae":
        clusters(root)
    if args.only != "clusters":
        nebulae(root)
