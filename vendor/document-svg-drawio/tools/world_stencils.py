"""Build neutral draw.io world stencils using public-domain Natural Earth map subunits.

Input is ne_50m_admin_0_map_subunits.geojson from Natural Earth 5.1.2. The
output is mxStencil geometry in normalized, north-up Mercator bounds.
"""

from collections import defaultdict
import argparse
from itertools import chain, repeat
import json
import math
from pathlib import Path
import re
import unicodedata
from xml.sax.saxutils import quoteattr

from shapely import union_all
from shapely.geometry import Polygon, shape
from shapely.geometry.polygon import orient

ALIASES = {
    "acores": "azores",
    "antigua_and_barbadua": "antigua_and_barbuda",
    "archipel_des_comores": "comoros",
    "cabo_verde": "cape_verde",
    "canarias": "canary_islands",
    "cote_divoire": "cote_d_ivoire",
    "czechia": "czech_republic",
    "galapagos": "galapagos_islands",
    "liechstenstein": "liechtenstein",
    "macedonia": "north_macedonia",
    "russian_federation": "russia",
    "south_georgia_and_the_south_sandwich_islands": "south_georgia_and_the_islands",
    "st_kitts_and_nevis": "saint_kitts_and_nevis",
    "st_lucia": "saint_lucia",
    "st_vincent_and_the_grenadines": "saint_vincent_and_the_grenadines",
    "swaziland": "eswatini",
    "the_gambia": "gambia",
    "us_virgin_islands": "united_states_virgin_islands",
}

COLLECT_ADMIN = {
    "Antigua and Barbuda", "Belgium", "Equatorial Guinea", "São Tomé and Principe",
    "South Georgia and the Islands", "Trinidad and Tobago", "United Kingdom",
}

COMPOSITE_SUBUNITS = {
    "Alaska": "united_states_of_america",
    "United States": "united_states_of_america",
    "Corsica": "france",
    "Kaliningrad": "russia",
    "North Island": "new_zealand",
    "South Island": "new_zealand",
    "Chatham Islands": "new_zealand",
    "West Bank": "palestine",
}


def slug(name):
    text = unicodedata.normalize("NFKD", name).encode("ascii", "ignore").decode()
    return re.sub(r"[^a-z0-9]+", "_", text.lower()).strip("_")


def project_polygon(polygon, start):
    """Choose a single longitude interval before scaling split date-line rings."""
    def coordinates(ring):
        return [
            ((x - start + 1e-9) % 360, -math.degrees(math.asinh(math.tan(
                math.radians(max(-85, min(85, y)))
            ))))
            for x, y in ring.coords
        ]
    mapped = Polygon(coordinates(polygon.exterior), [coordinates(r) for r in polygon.interiors])
    simplified = mapped.simplify(0.17, preserve_topology=True)
    return orient(simplified, sign=1) if simplified.area else None


def stencil(name, polygons):
    longitudes = sorted({x % 360 for p in polygons for x, _ in p.exterior.coords})
    gaps = zip(longitudes, longitudes[1:] + [longitudes[0] + 360])
    start = max(gaps, key=lambda gap: gap[1] - gap[0])[1] % 360
    merged = union_all(polygons)
    parts = [merged] if merged.geom_type == "Polygon" else list(merged.geoms)
    mapped = [q for p in parts if (q := project_polygon(p, start))]
    if not mapped:
        return ""
    x = min(p.bounds[0] for p in mapped)
    y = min(p.bounds[1] for p in mapped)
    width = max(p.bounds[2] for p in mapped) - x
    height = max(p.bounds[3] for p in mapped) - y
    def ring_path(ring):
        # Shapely closes each ring explicitly. The stencil closes it once.
        coords = iter(list(ring.coords)[:-1])
        for command, (u, v) in zip(chain(("move",), repeat("line")), coords):
            longitude = f"{(u - x) / width * 100:.3f}".rstrip("0").rstrip(".")
            latitude = f"{(v - y) / height * 100:.3f}".rstrip("0").rstrip(".")
            yield f'<{command} x="{longitude}" y="{latitude}"/>'
        yield "<close/>"

    rows = [
        line
        for polygon in mapped
        for ring in (polygon.exterior, *polygon.interiors)
        for line in ring_path(ring)
    ]
    return (
        f"<shape name={quoteattr(name)} strokewidth=\"inherit\"><foreground><path>\n"
        + "".join(rows) + "\n</path><fillstroke/></foreground></shape>\n"
    )


def collect_outlines(features):
    outlines = defaultdict(list)
    for feature in features:
        props = feature["properties"]
        geo = shape(feature["geometry"])
        polygons = [geo] if geo.geom_type == "Polygon" else list(geo.geoms)
        names = {slug(props[key]) for key in ("SUBUNIT", "NAME_LONG", "NAME_EN") if props[key]}
        if props["ADMIN"] in COLLECT_ADMIN:
            names.add(slug(props["ADMIN"]))
        composite = COMPOSITE_SUBUNITS.get(props["SUBUNIT"])
        if composite:
            names.add(composite)
        if props["SUBREGION"] == "Polynesia" and props["SUBUNIT"] != "Hawaii":
            names.add("polynesia")
        if props["SUBREGION"] == "Micronesia":
            names.add("micronesia_region")
        for name in names:
            outlines[name].extend(polygons)
    outlines["micronesia"] = outlines.pop("micronesia_region")
    # Use the older mxGraph labels as aliases of the published geography.
    for old, current in ALIASES.items():
        if current in outlines:
            outlines.setdefault(old, outlines[current])
    return outlines


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("map_units", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    features = json.loads(args.map_units.read_bytes())["features"]
    outlines = collect_outlines(features)
    with args.output.open("w", encoding="utf-8") as output:
        output.write('<!-- Generated from Natural Earth 5.1.2 public-domain map subunits. -->\n')
        output.write('<shapes name="mxgraph.world">\n')
        for name, polygons in sorted(outlines.items()):
            output.write(stencil(name, polygons))
        output.write("</shapes>\n")


if __name__ == "__main__":
    main()
