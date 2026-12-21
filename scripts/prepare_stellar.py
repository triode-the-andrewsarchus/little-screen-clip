"""Small, offline, independently renewable stellar system catalogs."""
import csv
import io
import json
import math
import tarfile
from urllib.parse import urlencode

from prepare_solar_catalogs import atomic_write, fetch

PLANETS = "https://exoplanetarchive.ipac.caltech.edu/TAP/sync?" + urlencode({
    "query": (
        "select pl_name,hostname,hip_name,ra,dec,sy_dist,st_rad,st_teff,st_mass,"
        "pl_orbper,pl_orbsmax,pl_orbeccen,pl_orbincl,pl_orblper,pl_orbtper,pl_tranmid,"
        "pl_rade,pl_bmasse,pl_bmassprov,pl_eqt,cb_flag,discoverymethod,"
        "pl_rade_reflink,pl_radeerr1,pl_radeerr2,pl_radelim,pl_bmasselim,pl_dens,pl_denslim,"
        "pl_insol,pl_insollim,pl_eqtlim,pl_orbeccenlim,st_lum,st_lumlim,st_age,st_agelim "
        "from pscomppars where sy_dist is not null"
    ),
    "format": "csv",
})
PULSARS = "https://www.atnf.csiro.au/research/pulsar/psrcat/downloads/psrcat_pkg.tar.gz"
SUN = 0.00465047
EARTH = 0.000042635
ALIASES = {"55 Cnc": "55 Cancri", "Proxima Cen": "Proxima Centauri"}

# IDs are part of the viewer's rendering contract. Labels describe scenarios.
UNKNOWN, ROCKY, HOT_ROCKY, COLD_ROCKY, SUB_NEPTUNE, ICE_GIANT, GAS_GIANT, HOT_GIANT, BLUE_GIANT = range(9)
FAMILIES = (
    "Undetermined", "Rocky", "Highly irradiated rocky", "Cold rocky",
    "Sub-Neptune", "Neptune-like", "Gas giant", "Highly irradiated gas giant", "Blue hot gas giant",
)
# Each tuple sets (family, reflectivity, cloud strength, synchronous rotation proxy).
# A None component retains the archive-based model for that component.
OBSERVATION_GUIDES = {
    # https://www.nature.com/articles/s41550-026-02806-9
    "TRAPPIST-1 b": ((ROCKY, .12, 0., .96), "Webb thermal phase curve favors exposed rock over a thick atmosphere"),
    "TRAPPIST-1 c": ((ROCKY, .24, 0., .95), "Webb thermal phase curve is consistent with exposed rock and weak heat redistribution"),
    # https://ora.ox.ac.uk/objects/uuid:d313ea32-b1ce-4ade-8e6c-3da5ab2b64b5
    "TRAPPIST-1 d": ((ROCKY, .30, .04, .94), "Webb rules out several clear atmospheres; thin or cloudy atmospheres remain possible"),
    # https://iopscience.iop.org/article/10.3847/2041-8213/adf62e
    "TRAPPIST-1 e": ((ROCKY, .32, .12, .92), "Webb permits bare rock or an atmosphere; surface and liquid water remain unknown"),
    # https://arxiv.org/abs/2608.17207
    "TRAPPIST-1 f": ((COLD_ROCKY, .45, .06, .90), "Webb rules out clear hydrogen-rich atmospheres above a few millibars; heavy gases remain possible"),
    # https://arxiv.org/abs/1811.04877
    "TRAPPIST-1 g": ((COLD_ROCKY, .55, .05, .87), "Hubble analysis disfavors a clear solar-composition hydrogen envelope; frost is illustrative"),
    # https://iopscience.iop.org/article/10.3847/1538-3881/aeb943
    "TRAPPIST-1 h": ((COLD_ROCKY, .65, .04, .82), "Webb rules out several clear light-gas atmospheres; a Titan-like atmosphere remains possible"),
    # https://www.nature.com/articles/s41586-024-07432-x
    "55 Cnc e": ((HOT_ROCKY, .14, .16, None), "Webb emission favors a secondary atmosphere; a magma surface and cloud pattern are illustrative"),
    # https://arxiv.org/abs/2605.00100
    "LHS 3844 b": ((ROCKY, .08, 0., None), "Webb mid-infrared spectrum favors a dark exposed rocky surface"),
    # https://iopscience.iop.org/article/10.3847/2041-8213/ad1a07
    "GJ 367 b": ((HOT_ROCKY, .11, 0., None), "Webb dayside emission favors dark rock with little or no atmosphere"),
    # https://iopscience.iop.org/article/10.3847/2041-8213/ad8161
    "GJ 486 b": ((ROCKY, .16, 0., None), "Webb secondary eclipses favor an airless rocky planet"),
    # https://www.nature.com/articles/nature12888
    "GJ 1214 b": ((SUB_NEPTUNE, .62, .90, None), "Transmission spectra favor high clouds or haze; global cloud coverage is illustrative"),
    # https://science.nasa.gov/missions/hubble/nasas-hubble-finds-a-true-blue-planet/
    "HD 189733 b": ((BLUE_GIANT, .28, .58, None), "Hubble measured a deep blue visible color; banding and weather are illustrative"),
    # https://iopscience.iop.org/article/10.3847/2041-8213/aa876c
    "WASP-12 b": ((HOT_GIANT, .06, .06, None), "Hubble found very low optical reflectivity"),
    # https://www.nature.com/articles/s41586-023-06230-1
    "WASP-18 b": ((HOT_GIANT, .12, .10, None), "Webb dayside temperatures support a thermal inversion and molecular dissociation"),
    # https://www.nature.com/articles/s41586-023-05902-2
    "WASP-39 b": ((HOT_GIANT, .42, .64, None), "Webb detected sulfur dioxide produced by atmospheric photochemistry"),
    # https://www.nature.com/articles/s41586-023-06849-0
    "WASP-107 b": ((ICE_GIANT, .54, .84, None), "Webb spectra favor silicate clouds and detect sulfur dioxide"),
}


def num(row, key, default=0.):
    try:
        value = float(row[key])
        if math.isfinite(value):
            return value
    except (ValueError, TypeError, KeyError):
        pass
    return default


def point(row, key, default=0.):
    """Read a catalog value, excluding upper and lower limits."""
    return num(row, key, default) if row.get(key + "lim") in (None, "", "0") else default


def periastron(row, period, e, w):
    # For transits use inferior conjunction (edge-on approximation).
    # Our line-of-sight coordinate increases away from the observer.
    mid = num(row, "pl_tranmid")
    if mid and row["discoverymethod"] == "Transit":
        f = math.radians(270 - w)
        E = math.atan2(math.sqrt(1 - e * e) * math.sin(f), e + math.cos(f))
        return mid - 2451545 - period * (E - e * math.sin(E)) / math.tau
    return num(row, "pl_orbtper", 2451545) - 2451545


def ellipse(row):
    period, axis = num(row, "pl_orbper"), num(row, "pl_orbsmax")
    star = num(row, "st_mass")
    if axis <= 0 and period > 0 and star > 0:
        axis = (star * (period / 365.25) ** 2) ** (1/3)
    if period <= 0 and axis > 0 and star > 0:
        period = 365.25 * math.sqrt(axis ** 3 / star)
    if not (0 < period < 1e11 and 0 < axis < 1e6):
        return
    e = num(row, "pl_orbeccen")
    if not 0 <= e < 1:
        return
    w = num(row, "pl_orblper")
    inc = num(row, "pl_orbincl", 60.)
    return [axis, e, period, periastron(row, period, e, w), inc, 0, w]


def thermal_context(row, axis, eccentricity):
    flux = point(row, "pl_insol")
    flux_source = "catalog"
    # Stellar table entries for unresolved binaries can describe only the primary.
    if flux <= 0 and row["cb_flag"] != "1":
        luminosity = point(row, "st_lum", math.nan)
        star_radius, star_temp = num(row, "st_rad"), num(row, "st_teff")
        if -12 < luminosity < 10:
            flux = 10**luminosity / axis**2
        elif star_radius > 0 and star_temp > 0:
            flux = (star_radius / axis)**2 * (star_temp / 5772)**4
        if flux > 0:
            e = max(0., eccentricity or 0.)
            flux /= math.sqrt(1 - e**2)  # time average of inverse-square irradiation
            flux_source = "modeled orbital mean"
    irradiation_temp = 278.3 * max(0., flux)**.25
    temp = point(row, "pl_eqt")
    if row["discoverymethod"] == "Imaging":
        description = "Catalog effective temperature" if temp > 0 else "Modeled equilibrium"
    else:
        irradiation_temp = irradiation_temp or max(0., temp)
        description = "Catalog equilibrium" if temp > 0 else "Modeled equilibrium"
    return max(0., temp) or irradiation_temp, irradiation_temp, description, flux, flux_source


def planet_family(radius, radius_error, mass, minimum_mass, density, heat):
    # Nominal rendering classes with conservative guard bands around the rocky /
    # volatile-rich transition (Rogers 2015, https://doi.org/10.1088/0004-637X/801/1/41).
    # Mass and radius do not uniquely determine composition, especially for cold worlds.
    giant_mass = max(mass, minimum_mass)
    if radius >= 7.5 or giant_mass >= 70:
        return HOT_GIANT if heat >= 950 else GAS_GIANT
    if not radius:
        return ICE_GIANT if giant_mass >= 15 else UNKNOWN
    if radius >= 3.5:
        return ICE_GIANT
    if 0 < density < 3.0:
        return SUB_NEPTUNE
    compact = radius < 2.1 and density >= 6.0 and radius_error <= .22
    if radius + radius_error <= 1.65 or compact:
        if heat >= 1100:
            return HOT_ROCKY
        if 0 < heat <= 230:
            return COLD_ROCKY
        return ROCKY
    if radius - radius_error >= 1.55:
        return SUB_NEPTUNE
    return UNKNOWN


def planet_palette(row, orbit, radius, mass, family, heat, eccentricity):
    # Illustrative reflectivity and cloud strength. Thermal conditions and gravity
    # tune each palette within its family without claiming a measured atmosphere.
    reflectivity, clouds = (
        (.24, 0.), (.24, .11), (.15, .03), (.53, .05), (.39, .49),
        (.43, .55), (.48, .66), (.31, .52), (.28, .58),
    )[family]
    temperature = math.tanh(math.log(heat / 300)) if heat > 0 else 0.
    if family != UNKNOWN:
        gravity = math.tanh(math.log(mass / radius**2)) if mass and radius else 0.
        reflectivity -= .08 * temperature
        clouds += .06 * gravity - .06 * temperature
        if family == HOT_GIANT and heat > 1500:
            clouds -= .30 * math.tanh((heat - 1500) / 800)
    else:
        reflectivity -= .035 * temperature

    # Period is a proxy for tidal forcing (M_star/a^3). The class scale and
    # stellar age steer the illustration; eccentricity disfavors a 1:1 state.
    # Unknown eccentricity admits only closer orbits. Unresolved binaries and
    # unknown composition use the ordinary rotation illustration.
    lock = 0.
    if family != UNKNOWN and row["cb_flag"] != "1":
        age = point(row, "st_age")
        period_scale = 22. if family in (ROCKY, HOT_ROCKY, COLD_ROCKY) else 12.
        if age > 0:
            period_scale *= (age / 4.5)**(1 / 4)
        circularity = .66 if eccentricity is None else max(0., 1 - eccentricity / .24)
        lock = circularity / (1 + (orbit[2] / period_scale)**4)
    return [family, reflectivity, clouds, lock]


def planet_mass(row, facts):
    mass, provenance = max(0., num(row, "pl_bmasse")), row["pl_bmassprov"]
    true_mass = max(0., point(row, "pl_bmasse")) if provenance in ("Mass", "Msin(i)/sin(i)", "M*sin(i)/sin(i)") else 0.
    is_minimum = provenance in ("Msini", "M*sini", "M*sin(i)")
    minimum_mass = max(0., point(row, "pl_bmasse")) if is_minimum else 0.
    if mass:
        mass_label = "minimum mass" if is_minimum else "mass–radius estimate" if provenance == "M-R relationship" else provenance or "catalog"
        mass_limit = {"1": "≤", "-1": "≥"}.get(row.get("pl_bmasselim"), "")
        facts.append(f"{mass_limit}{mass:.4g} Earth masses ({mass_label})")
    return true_mass, minimum_mass


def planet_radius(row, facts):
    radius = max(0., num(row, "pl_rade"))
    radius_ref = (row.get("pl_rade_reflink") or "").upper()
    inferred_radius = "CALCULATED_VALUE" in radius_ref or "CALCULATED VALUE" in radius_ref
    independent_radius = max(0., point(row, "pl_rade")) if radius_ref and not inferred_radius else 0.
    radius_error = max(abs(num(row, "pl_radeerr1")), abs(num(row, "pl_radeerr2")))
    if radius:
        radius_label = "literature" if independent_radius else "mass–radius estimate" if inferred_radius else "catalog estimate or limit"
        radius_limit = {"1": "≤", "-1": "≥"}.get(row.get("pl_radelim"), "")
        facts.append(f"{radius_limit}{radius:.4g} Earth radii ({radius_label})")
    else:
        facts.append("Unknown radius · illustrative size")
    return radius, independent_radius, radius_error


def planet_density(row, true_mass, independent_radius):
    # Reject densities that just invert a mass–radius relationship.
    if not true_mass or not independent_radius:
        return 0.
    density = 5.51 * true_mass / independent_radius**3
    catalog = point(row, "pl_dens")
    return catalog if .65 * density <= catalog <= 1.55 * density else density


def planet(row):
    orbit = ellipse(row)
    if not orbit:
        return
    facts = [row["discoverymethod"]]
    true_mass, minimum_mass = planet_mass(row, facts)
    radius, independent_radius, radius_error = planet_radius(row, facts)
    density = planet_density(row, true_mass, independent_radius)
    eccentricity = point(row, "pl_orbeccen", None)
    temp, heat, thermal_source, flux, flux_source = thermal_context(row, orbit[0], eccentricity)
    family = planet_family(independent_radius, radius_error, true_mass, minimum_mass, density, heat)
    look = planet_palette(row, orbit, independent_radius, true_mass, family, heat, eccentricity)
    if density:
        facts.append(f"Bulk density ≈ {density:.3g} g/cm³ (composite)")
    if temp:
        facts.append(f"{thermal_source} {temp:.4g} K")
    if flux > 0:
        facts.append(f"{flux:.3g}× Earth irradiation ({flux_source})")
    if guide := OBSERVATION_GUIDES.get(row["pl_name"]):
        overrides, evidence = guide
        look = [value if override is None else override for value, override in zip(look, overrides)]
        facts.append(evidence)
    look[1:] = [round(min(1., max(0., value)), 3) for value in look[1:]]
    facts.append(f"{FAMILIES[look[0]]} appearance model")
    if look[3] >= .5:
        facts.append("Synchronous rotation assumed")
    if not row["pl_orbincl"]:
        facts.append("Inclination assumed")
    return dict(name=row["pl_name"], kind="Planet", orbit=orbit,
                radius=(radius or 1.) * EARTH, temp=temp, appearance=look,
                detail=" · ".join(facts))


def host(row):
    name = row["hostname"]
    hip = row["hip_name"].split()
    aliases = [ALIASES[name]] if name in ALIASES else []
    primary = dict(name=name + (" A" if name == "Kepler-16" else " · host"), kind="Star", temp=num(row, "st_teff"),
                   radius=(num(row, "st_rad") or 1) * SUN, mass=num(row, "st_mass"))
    bodies = [primary]
    note = ("Keplerian overview with modeled nodes and missing orbital elements. "
            "Planet appearances draw on catalog data and selected published observations. "
            "Surfaces, reflectivity, clouds and rotation are illustrative unless described as observed.")
    if not row["st_rad"]:
        note += " Host radius assumed solar."
    if name == "Kepler-16":
        # Doyle et al. (2011), Table 1. Opposite barycentric offsets.
        binary = [0.15944, 41.07922, 0, 90.34, 0, 263.46]
        primary["orbit"] = [-0.0506, *binary]
        bodies.append(dict(name=name + " B", kind="Star", temp=3311,
                           radius=0.2262 * SUN, mass=0.20255, orbit=[0.1737, *binary]))
        note += " Binary phase illustrative."
    elif row["cb_flag"] == "1":
        note += " Unresolved central binary."
    return dict(name=name, aliases=aliases, category="Exoplanet system", note=note,
                source="NASA Exoplanet Archive · PSCompPars",
                hip=int(hip[-1]) if hip and hip[-1].isdigit() else None,
                location=[num(row, k) for k in ("ra", "dec", "sy_dist")], bodies=bodies)


def exoplanets(data):
    systems = {}
    for row in csv.DictReader(io.StringIO(data.decode("utf-8"))):
        body = planet(row)
        if body and num(row, "sy_dist") > 0:
            name = row["hostname"]
            if name not in systems:
                systems[name] = host(row)
            systems[name]["bodies"].append(body)
    for system in systems.values():
        system["bodies"].sort(key=lambda b: b.get("orbit", [0])[0])
    return list(systems.values())


def angle(value):
    parts = value.lstrip("+-").split(":")
    return (-1 if value.startswith("-") else 1) * sum(
        float(x) / (60**k) for k, x in enumerate(parts))


def pulsar(row):
    j = row.get("PSRJ")
    f = num(row, "F0")
    period = num(row, "P0", 1 / f if f > 0 else 0)
    distance = num(row, "DIST_A") or num(row, "DIST_DM")
    if not j or period <= 0 or not 0 < distance < 1000:
        return
    coordinates = pointing(row)
    if not coordinates:
        return
    ra, dec = coordinates
    nick = pulsar_name(j)
    aliases = [j, "PSR " + j, "Neutron star"]
    if "PSRB" in row:
        aliases.append(row["PSRB"])
    kind = "Magnetar" if "AXP" in row.get("TYPE", "") else "Pulsar"
    deriv = num(row, "P1", -num(row, "F1")*period**2)
    detail = f"Period derivative {deriv:.3g} s/s" if deriv else ""
    return dict(name=nick or "PSR " + j, category=kind, aliases=aliases,
                location=[ra, dec, distance * 1000], source="ATNF Pulsar Catalogue · " + j,
                note="Spin period at catalog epoch. Magnetic geometry, hot caps and 12 km radius "
                     "are illustrative. Radio emission shown in false color. " +
                     ("Dispersion-based distance." if not num(row, "DIST_A") else ""),
                bodies=[dict(name=nick or j, kind=kind, radius=12/149597870.7,
                             spin=period, detail=detail)])


def pointing(row):
    if "RAJ" in row and "DECJ" in row:
        ra, dec = angle(row["RAJ"]) * 15, angle(row["DECJ"])
    elif "ELONG" in row and "ELAT" in row:
        lon, lat, tilt = map(math.radians, [num(row, "ELONG"), num(row, "ELAT"), 23.4393])
        x, y, z = math.cos(lat)*math.cos(lon), math.cos(lat)*math.sin(lon), math.sin(lat)
        ra = math.degrees(math.atan2(y*math.cos(tilt)-z*math.sin(tilt), x)) % 360
        dec = math.degrees(math.asin(z*math.cos(tilt)+y*math.sin(tilt)))
    else:
        return
    return ra, dec


def pulsar_name(j):
    return {"J0534+2200": "Crab Pulsar", "J0835-4510": "Vela Pulsar",
            "J1808-2024": "SGR 1806-20", "J1745-2900": "SGR J1745-2900",
            "J1935+2154": "SGR 1935+2154", "J0633+1746": "Geminga"}.get(j)


def pulsars(data):
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
        entry = archive.getmember("psrcat_tar/psrcat.db")
        if not entry.isfile() or entry.size > 40_000_000:
            raise ValueError("Unexpected ATNF database")
        lines = archive.extractfile(entry).read().decode("latin1").splitlines()
    records, row = [], {}
    for line in lines + ["@"]:
        fields = line.split()
        if line.startswith("@"):
            if item := pulsar(row):
                records.append(item)
            row = {}
        elif len(fields) >= 2:
            row[fields[0]] = fields[1]
    return records


def prepare(task, sky):
    url, convert = (PLANETS, exoplanets) if task == "exoplanets" else (PULSARS, pulsars)
    records = convert(fetch(url, 16_000_000))
    if len(records) < 3000:
        raise ValueError("Incomplete " + task + " catalog")
    atomic_write(sky / (task + "-v1.json"),
                 json.dumps(records, allow_nan=False, separators=(",", ":")).encode())
