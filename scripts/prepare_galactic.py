"""Compact tracer populations for the galactic-scale renderer, in kpc."""

import csv
import math
from urllib.parse import urlencode

import numpy as np
from prepare_deep_sky import VIZ, compress, table
from prepare_solar_catalogs import source

# ICRS to Galactic. The Sun is at (-8.15,0,0) in the chart frame.
GAL = np.array(
    [
        [-0.05487556, -0.8734371, -0.483835],
        [0.49410942, -0.44482964, 0.7469822],
        [-0.8676661, -0.19807637, 0.4559838],
    ]
)
SUN = np.array([-8.15, 0.0, 0.0])
ORBITS = "https://people.smp.uq.edu.au/HolgerBaumgardt/globular/orbits_table.txt"
SAGITTARIUS = (
    "https://raw.githubusercontent.com/cmateu/galstreams/"
    "6a304c05bea7f774390a11082ea127719e99b70a/"
    "galstreams/tracks/track.st.Sagittarius.antoja2020.ecsv"
)


def catalog(root, name, key):
    url = VIZ + "?" + urlencode({"-source": key}) + "&-out.all&-out.max=unlimited"
    return table(source(root, name + ".tsv", url, 16_000_000))


def direction(lon, lat):
    a, b = np.radians([float(lon), float(lat)])
    return np.array([math.cos(a) * math.cos(b), math.sin(a) * math.cos(b), math.sin(b)])


def disk_tracers(root):
    # The integer part identifies the population. Fractional values encode
    # age for open clusters, or a compressed emission/size proxy for H II.
    for r in catalog(root.parent / "deep-sky-v1", "clusters", "J/A+A/686/A42/clusters"):
        if r["Type"] == "o" and r["dist50"]:
            age = float(r["logAge50"] or 8.5)
            p = SUN + direction(r["GLON"], r["GLAT"]) * float(r["dist50"]) / 1000
            yield [*p, np.clip((age - 6) / 4, 0.01, 0.99)]
    for r in catalog(root, "wise", "II/392/catv3"):
        if r["Cl"] == "K" and r["Dist"]:
            d = float(r["Dist"])
            p = SUN + direction(r["GLON"], r["GLAT"]) * d
            yield [*p, 1 + min(0.99, math.sqrt(float(r["Rad"]) * d / 6000))]
    # Urquhart et al. (2018), Table 2. Prefer the adopted complex distance.
    for r in catalog(root, "dense", "J/MNRAS/473/1059/table2"):
        d = float(r["DistCl"] or r["Dist"] or 0)
        if d > 0:
            name = r["Clump"]
            yield [*(SUN + direction(name[4:11], name[11:]) * d), 5.0]


def m31_regions(root):
    # Project Azimlu et al.'s sky positions onto the inclined M31 plane.
    # Exclude possible planetary nebulae from their Table 3.
    def key(r):
        return r["RAJ2000"], r["DEJ2000"]

    excluded = {key(r) for r in catalog(root, "pn31", "J/AJ/142/139/table3")}
    center = direction(10.684583, 41.269167)
    east = direction(100.684583, 0)
    north = np.cross(center, east)
    pa, tilt = np.radians([38.0, 77.0])
    major = north * np.cos(pa) + east * np.sin(pa)
    minor = np.cross(major, center) * np.cos(tilt) + center * np.sin(tilt)
    pole = np.cross(major, minor)
    for r in catalog(root, "hii31", "J/AJ/142/139/table2"):
        if key(r) in excluded:
            continue
        ray = direction(*key(r))
        p = 783 * (ray * (center @ pole) / (ray @ pole) - center)
        lum = np.clip((math.log10(float(r["Lum"])) - 33) / 5.5, 0.01, 0.99)
        yield [p @ major, p @ minor, 0, 3 + lum]


def streams(root, rng):
    # galstreams Antoja 2020 track. Width and particles are illustrative.
    with source(root, "sgr.ecsv", SAGITTARIUS, 5_000_000).open() as data:
        rows = csv.DictReader(line for line in data if not line.startswith("#"))
        track = np.array(
            [direction(r["ra"], r["dec"]) * float(r["distance"]) for r in rows]
        )
    if len(track) != 28000:
        raise ValueError("Incomplete Sagittarius track")
    p = SUN + track @ GAL.T
    yield np.column_stack((p + rng.normal(size=p.shape) * 1.25, np.full(len(p), 2.0)))
    # McConnachie et al. 2003 Table 1, SE fields 8–1. Tangent offsets
    # (degrees) and line-of-sight distances (kpc), relative to M31.
    fields = np.array(
        [
            # Extrapolate the unmeasured inner stretch toward the disk.
            [0.0, 0.0, 783],
            [0.219, -0.886, 780],
            [0.467, -1.327, 829],
            [0.717, -1.768, 836],
            [0.969, -2.264, 840],
            [1.226, -2.653, 855],
            [1.483, -3.087, 860],
            [1.745, -3.525, 877],
            [2.015, -3.965, 886],
        ]
    )
    t = rng.uniform(0, len(fields) - 1, 15000)
    x, y, d = (np.interp(t, np.arange(len(fields)), v) for v in fields.T)
    p = np.column_stack((np.radians(x) * d, np.radians(y) * d, d - 783))
    yield np.column_stack(
        (p + rng.normal(size=p.shape) * [3.2, 3.2, 6.0], np.full(len(p), 4.0))
    )


def globular_paths(root):
    # Baumgardt's X and U point outward. Use the observed sky position and
    # distance for the present and rotate velocities to our inward X axis.
    data = np.loadtxt(
        source(root, "orbits.txt", ORBITS, 200000), usecols=(3, 4, 5, 21, 23, 25)
    )
    start = SUN + np.array([direction(l, b) * d for l, b, d in data[:, :3]])
    velocity = data[:, 3:] * [-0.001022712, 0.001022712, 0.001022712]
    # Leapfrog in a softened spherical logarithmic potential. Flat outer
    # rotation curve at 236 km/s. Sample every 2 Myr, integrate at 0.1 Myr.
    paths = np.empty((3001, len(start), 3), dtype="<f4")
    paths[1500] = start

    def acceleration(p):
        return (
            -((0.236 * 1.022712) ** 2)
            * p
            / (0.45**2 + (p * p).sum(axis=1, keepdims=True))
        )

    for sign in (-1, 1):
        p = start.copy()
        v = velocity * sign + 0.05 * acceleration(p)
        for i in range(1, 30001):
            p += 0.1 * v
            v += 0.1 * acceleration(p)
            if i % 20 == 0:
                paths[1500 + sign * (i // 20)] = p
    return paths


def structure(root):
    rng = np.random.default_rng(90377)
    stars = np.vstack(
        [list(disk_tracers(root)), list(m31_regions(root)), *streams(root, rng)]
    ).astype("<f4")
    counts = np.bincount(stars[:, 3].astype(int), minlength=6)
    paths = globular_paths(root)
    if (
        np.any(counts < [5000, 1000, 28000, 3000, 15000, 6000])
        or not 160 <= paths.shape[1] <= 256
        or not np.isfinite(paths).all()
        or not np.isfinite(stars).all()
    ):
        raise ValueError("Incomplete galactic tracers")
    print("Galactic tracers", counts, "globular paths", paths.shape)
    compress(root / "tracers.zst", stars.tobytes())
    compress(root / "globular.zst", paths.tobytes())


ALIASES = {
    "NGC 4414": ["Dusty Spiral Galaxy", "Dusty Spiral"],
    "NGC 5194": ["M51", "M51a", "Whirlpool Galaxy"],
    "NGC 3031": ["M81", "Bode's Galaxy"],
    "NGC 5457": ["M101", "Pinwheel Galaxy"],
    "NGC 5236": ["M83", "Southern Pinwheel Galaxy"],
    "NGC 628": ["M74", "Phantom Galaxy"],
    "NGC 4321": ["M100"],
    "NGC 3627": ["M66"],
    "NGC 4258": ["M106"],
    "NGC 4303": ["M61"],
    "NGC 3351": ["M95"],
    "NGC 3368": ["M96"],
    "NGC 3623": ["M65"],
    "NGC 5055": ["M63", "Sunflower Galaxy"],
}


def canonical(name):
    import re

    return re.sub(r"^([A-Z]+) *0*(?=[1-9])", r"\1 ", name.strip())


def arm_class(m):
    stage = float(m["<T>"])
    morph = {
        "F": "Flocculent spiral",
        "M": "Multi-armed spiral",
        "G": "Grand-design spiral",
    }.get(m["AC"])
    if not morph:
        morph = (
            "Irr"
            if stage >= 9
            else "Spiral"
            if stage > 0
            else "Lenticular"
            if stage >= -3
            else "Elliptical"
        )
    return morph


def survey_galaxies(root):
    # Díaz-García et al. distances, Salo et al. geometry, Buta et al.
    # classifications. Reject ambiguous matches and the local volume.
    sizes = {
        canonical(r["Name"]): r for r in catalog(root, "sizes", "J/ApJS/219/4/galaxies")
    }
    types = {
        canonical(r["Name"]): r
        for r in catalog(root, "morphology", "J/ApJS/217/32/cvrhs")
    }
    for r in catalog(root, "properties", "J/A+A/587/A160/tablea1"):
        name = canonical(r["Galaxy"])
        pc = float(r["Dist"]) * 1e6
        s, m = sizes.get(name), types.get(name)
        if not (3.2e6 <= pc < 80e6 and s and m and m["<T>"]):
            continue
        if not all(s[k] for k in ("PA", "Ell", "_RA", "_DE", "Re")):
            continue
        ratio = 1 - float(s["Ell"])
        half = float(s["Re"]) * pc / 206265
        radius = max(3 * half, float(r["Ropt"] or 0) * pc / 206265)
        if not (0 < ratio <= 1 and 200 < radius < 100000):
            continue
        galaxy = {
            "radius": round(radius),
            "half_light": round(half),
            "axis_ratio": ratio,
            "pa": float(s["PA"]),
            "inclination": math.degrees(math.acos(ratio)),
            "morph": arm_class(m),
            "primary": False,
            "bar": float(m["<F>"] or 0),
            "stellar_mass": float(r["M*"]) if r["M*"] else None,
        }
        yield {
            "names": list(
                dict.fromkeys(
                    [name, name.replace(" ", ""), r["Galaxy"], *ALIASES.get(name, [])]
                )
            ),
            "kind": "Galaxy",
            "ra": float(s["_RA"]),
            "dec": float(s["_DE"]),
            "pc": pc,
            "span": math.degrees(2 * math.atan(radius / pc)),
            "galaxy": galaxy,
        }


def extended(root):
    import json

    from prepare_solar_catalogs import atomic_write

    galaxies = list(survey_galaxies(root))
    if len(galaxies) < 1000 or not any("NGC4414" in g["names"] for g in galaxies):
        raise ValueError("Incomplete Spitzer galaxy catalog")
    atomic_write(
        root / "spitzer.json", json.dumps(galaxies, separators=(",", ":")).encode()
    )


def modeled_web(root, groups, observed, ids):
    """Illustrative filaments outside the angular footprint of Tempel et al."""
    from scipy.spatial import Voronoi, cKDTree

    rng = np.random.default_rng(151421)

    def norm(x):
        return np.linalg.norm(x, axis=1)

    def unit(x):
        return x / norm(x)[:, None]

    coverage = cKDTree(unit(observed[::5]))
    # Voronoi edges trace the boundaries of neighboring voids. Thin the
    # network with a spatially correlated selection, falling off with range
    # like the observed luminosity-limited sample.
    foam = Voronoi(rng.uniform(-725, 725, (22000, 3)))
    edges = set()
    for ridge in foam.ridge_vertices:
        for a, b in zip(ridge, ridge[1:] + ridge[:1]):
            if min(a, b) >= 0:
                edges.add((min(a, b), max(a, b)))
    nodes = foam.vertices
    nearby = np.flatnonzero(norm(nodes) < 390)
    d, i = cKDTree(groups).query(nodes[nearby])
    nodes[nearby] += (groups[i] - nodes[nearby]) * np.exp(-((d[:, None] / 19) ** 2))
    a, b = np.array(sorted(edges)).T
    r = norm((nodes[a] + nodes[b]) * 0.5)
    contrast = rng.random(len(nodes))
    keep = (r < 650) & (r > 35) & (norm(nodes[a] - nodes[b]) < 68)
    keep &= contrast[a] + contrast[b] > 0.60 + 0.00161 * r
    a, b = a[keep], b[keep]
    outside = coverage.query(unit(nodes), distance_upper_bound=0.047)[0] > 0.046
    # Orient crossing edges outwards. For each, consider the eight nearest
    # ends of actual spines. Favor a tangent continuing into the open sky.
    select = outside[a] | outside[b]
    a, b = a[select], b[select]
    x = nodes[np.where(outside[b], a, b)]
    y = nodes[np.where(outside[b], b, a)]
    crossing = np.flatnonzero(outside[a] != outside[b])
    cuts = np.flatnonzero(np.diff(ids)) + 1
    start, end = np.r_[0, cuts], np.r_[cuts - 1, len(ids) - 1]
    tip = observed[np.r_[start, end]]
    inner = observed[np.r_[np.minimum(start + 3, end), np.maximum(end - 3, start)]]
    tangent = unit(tip - inner)
    d, i = cKDTree(tip).query(x[crossing], k=8)
    delta = y[crossing, None, :] - tip[i]
    alignment = np.sum(delta * tangent[i], axis=2) / np.maximum(
        0.01, np.linalg.norm(delta, axis=2)
    )
    best = np.argmin(d - alignment * 12, axis=1)
    pick = (np.arange(len(best)), best)
    valid = (d[pick] < 24) & (alignment[pick] > 0.28)
    attached = crossing[valid]
    x[attached] = tip[i[pick][valid]]
    continuation = np.zeros_like(x)
    continuation[attached] = tangent[i[pick][valid]]
    print("Filament connections to Sloan", len(attached))
    length = norm(x - y)
    n = np.maximum(1, np.ceil(length / 1.38).astype(int))
    index = np.repeat(np.arange(len(n)), n)
    t = ((np.arange(n.sum()) - np.repeat(n.cumsum() - n, n)) + 0.5) / n[index]
    # Two spatial scales of curvature with shared endpoints.
    phase = rng.normal(size=(len(n), 3)) * 0.095
    bend = rng.normal(size=(len(n), 3)) * 0.024
    points = x[index] + (y - x)[index] * t[:, None]
    points += length[index, None] * (
        phase[index] * np.sin(np.pi * t[:, None])
        + bend[index] * np.sin(3 * np.pi * t[:, None])
    )
    # Match the outgoing direction at the join, then ease onto the same
    # curved path as the rest of the network over the first ~10 Mpc.
    joined = np.zeros(len(x), dtype=bool)
    joined[attached] = True
    travel = t * length[index]
    blend = np.clip(travel / 10.0, 0.0, 1.0)
    blend = blend * blend * (3.0 - 2.0 * blend)
    straight = x[index] + travel[:, None] * continuation[index]
    points += (straight - points) * (joined[index] * (1.0 - blend))[:, None]
    strength = rng.uniform(0.11, 0.84, len(n))[index] * (0.8 + 0.2 * np.cos(8 * t))
    # Keep short joins to observed tips, but mask other excursions into the survey.
    r = norm(points)
    mask = (
        (r < 645)
        & (r > 35)
        & (
            (coverage.query(unit(points), distance_upper_bound=0.029)[0] > 0.028)
            | joined[index]
        )
    )
    w = np.minimum(0.99, strength * np.clip((645 - r) / 60, 0.08, 1.0))
    model = np.column_stack((points, -1.0 - w))[mask].astype("<f4")
    if not 100000 < len(model) <= 950000 or not np.isfinite(model).all():
        raise ValueError(f"Unexpected modeled filament volume: {len(model)}")
    print("Illustrative web samples", len(model))
    compress(root / "modeled-web.zst", model.tobytes())
