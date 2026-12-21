#!/usr/bin/env python3
"""Build the optional stellar metadata and visible spectral library in sky-v1."""

import argparse
import csv
import io
import json
import re
import struct
from pathlib import Path
from urllib.parse import urlencode

from prepare_solar_catalogs import atomic_write, compress_bytes, fetch, source

SQL = "SELECT h.original_ext_source_id AS hip,g.source_id,g.teff_gspphot,g.mass_flame,g.radius_flame,g.lum_flame,g.age_flame,g.flags_flame FROM gaiadr3.hipparcos2_best_neighbour AS h JOIN gaiadr3.astrophysical_parameters AS g ON h.source_id=g.source_id"
TAP = "https://gea.esac.esa.int/tap-server/tap/sync"
VIZIER = "https://vizier.cfa.harvard.edu/viz-bin/asu-tsv"
STSCI = "https://ssb.stsci.edu/trds/"
CALSPEC = {
    0: "sun_reference_stis_002",
    91262: "alpha_lyr_stis_012",
    32349: "sirius_stis_005",
}


def vizier(root, catalog, columns, cache_name=None):
    url = (
        VIZIER
        + "?"
        + urlencode({"-source": catalog, "-out": columns, "-out.max": "unlimited"})
    )
    file = source(root, cache_name or catalog.split("/")[-1] + ".tsv", url, 8_000_000)
    with file.open() as data:
        for line in csv.reader(data, delimiter="\t"):
            if line and line[0].strip().isdigit():
                yield int(line[0]), [field.strip() for field in line[1:]]


def light_curves(directory):
    # P7, P9, P11 and P13 are Hipparcos passband extrema, period and zero
    # phase. Fall back to the paired literature ephemeris (P18 and P19).
    columns = "HIP,VarType,maxMag,minMag,Period,Ep-2440000,period,epoch"
    rows = {}
    for hip, values in vizier(directory, "I/239/hip_va_1", columns, "periodic.tsv"):
        kind, bright, faint, period, epoch, lit_period, lit_epoch = values
        if period and epoch:
            zero = float(epoch) - 11545.0
        elif lit_period and lit_epoch:
            period, zero = lit_period, float(lit_epoch) - 2451545.0
        else:
            continue
        if hip == 14576:  # Algol AB, Baron et al. 2012, primary eclipse
            period, zero = 2.867328, 2441771.353 - 2451545.0
        if float(period) > 0 and float(faint) > float(bright):
            rows[hip] = [float(period), zero, float(bright), float(faint), kind]
    if len(rows) < 2000:
        raise ValueError("Incomplete Hipparcos variability annex")
    atomic_write(directory / "periodic-v1.json", json.dumps(rows, allow_nan=False).encode())
    print(len(rows), "periodic variables")


def physical_properties(root):
    url = (
        TAP
        + "?"
        + urlencode(
            {
                "query": SQL,
                "request": "doQuery",
                "lang": "ADQL",
                "format": "csv",
                "MAXREC": 180000,
            }
        )
    )
    rows = {}
    with source(root, "gaia-hip.csv", url, 16_000_000).open() as data:
        for r in csv.DictReader(data):
            if r["flags_flame"] in {"00", "10", "20"}:
                rows[int(r["hip"])] = [
                    float(r[key] or 0)
                    for key in (
                        "teff_gspphot",
                        "mass_flame",
                        "radius_flame",
                        "lum_flame",
                        "age_flame",
                    )
                ] + [1]
    for hip, (temp, lum) in vizier(root, "J/MNRAS/427/343/table2", "HIP,Teff,Lum"):
        if hip not in rows and temp and lum and float(lum) > 0:
            rows[hip] = [float(temp), 0, 0, float(lum), 0, 2]
    return rows


def parameters(root):
    rows = physical_properties(root)
    variable = {}
    for table in ("hip_va_1", "hip_va_2"):
        for hip, (kind,) in vizier(root, "I/239/" + table, "HIP,VarType"):
            if kind:
                variable[hip] = kind
    if len(rows) < 80000 or len(variable) < 1000:
        raise ValueError(
            f"Incomplete catalogs: {len(rows)} stars, {len(variable)} variables"
        )
    ids = rows.keys() | variable.keys()
    print(
        len(ids),
        "profiles,",
        sum(row[4] > 0 for row in rows.values()),
        "ages,",
        len(variable),
        "variable types",
    )
    return b"".join(
        struct.pack(
            "<I5fB7s",
            hip,
            *rows.get(hip, [0] * 6),
            variable.get(hip, "").encode("ascii"),
        )
        for hip in sorted(ids)
    )


def spectral_strip(url):
    import numpy as np
    from astropy.io import fits

    with fits.open(io.BytesIO(fetch(STSCI + url + ".fits", 2_000_000))) as hdus:
        table = hdus[1].data
        # Flux per wavelength, binned to 1 nm from 380 through 780 nm.
        wave = np.arange(3795, 7805, 1)
        flux = (
            np.interp(wave, table["WAVELENGTH"], table["FLUX"]).reshape(401, 10).mean(1)
        )
        if not np.isfinite(flux).all() or flux.max() <= 0:
            raise ValueError(f"Invalid reference spectrum: {url}")
        return np.rint(255 * np.clip(flux / flux.max(), 0, 1)).astype(np.uint8).tolist()


def references():
    from astropy.utils.data import get_pkg_data_filename

    measured = {hip: spectral_strip("calspec/" + name) for hip, name in CALSPEC.items()}
    grid = "grid/pickles/dat_uvk/"
    with fits.open(io.BytesIO(fetch(STSCI + grid + "pickles_uk.fits", 100000))) as hdus:
        templates = {
            kind: spectral_strip(grid + name)
            for name, kind in hdus[1].data
            if re.fullmatch("[OBAFGKM][0-9](V|III|I)", kind)
        }
    boundary = get_pkg_data_filename(
        "data/constellation_data_roman87.dat", package="astropy.coordinates"
    )
    borders = [
        [float(a), float(b), float(dec), name]
        for a, b, dec, name in (
            line.split()
            for line in Path(boundary).read_text().splitlines()
            if not line.startswith("#")
        )
    ]
    return json.dumps(
        {"measured": measured, "templates": templates, "borders": borders}
    ).encode()


def prepare(directory):
    cache = directory / "stellar-profiles"
    cache.mkdir(parents=True, exist_ok=True)
    for name, build in [
        ("hip-properties", lambda: parameters(cache)),
        ("stellar-reference", references),
    ]:
        packed = compress_bytes(build(), 8)
        atomic_write(directory / (name + "-v1.zst"), packed)
        print(name, len(packed), "bytes")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--assets-dir", required=True, type=Path)
    prepare(parser.parse_args().assets_dir / "sky-v1")
