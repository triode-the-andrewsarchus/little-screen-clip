"""MicroStation V7 lines, symbols and polygon outlines in the private namespace."""
import sys
from itertools import pairwise

sys.path.extend(["/packages", "/cad-packages"])
# This disposable reader only uses raw WKB and level numbers. Avoid probing
# the optional dataframe, Arrow and reprojection backends on every drawing.
for optional in ("geopandas", "pandas", "pyarrow", "pyproj"):
    sys.modules[optional] = None

try:
    import pyogrio.raw
    import shapely
except ImportError:
    sys.exit("Install the optional DGN reader with scripts/prepare_cad.sh dgn")


def outlines(geom, depth=0):
    if depth > 32:
        raise ValueError("DGN geometry nested too deeply")
    if geom is None or geom.is_empty:
        return
    if geom.geom_type == "Polygon":
        yield geom.exterior.coords
        for ring in geom.interiors:
            yield ring.coords
    elif hasattr(geom, "geoms"):
        for part in geom.geoms:
            yield from outlines(part, depth + 1)
    else:
        yield geom.coords


def xyz(point, side):
    return "".join(f"{axis * 10 + side}\n{value:.10g}\n"
                   for axis, value in enumerate(point[:3], 1))


def drawing(path):
    # Let the host's DXF parser enforce coordinate, layer and edge bounds.
    _, _, shapes, columns = pyogrio.raw.read(path, columns=["Level"], max_features=100001)
    if len(shapes) > 100000:
        raise ValueError("DGN exceeds the feature budget")
    print("0\nSECTION\n2\nENTITIES")
    edges = 0
    for shape, level in zip(shapes, columns[0]):
        for line in outlines(shapely.from_wkb(shape)):
            edges += max(1, len(line) - 1)
            if edges > 250000:
                raise ValueError("DGN exceeds the edge budget")
            layer = f"8\nLevel {int(level)}\n"
            if len(line) == 1:
                print("0\nPOINT\n" + layer + xyz(line[0], 0), end="")
            for a, b in pairwise(line):
                print("0\nLINE\n" + layer + xyz(a, 0) + xyz(b, 1), end="")
    print("0\nENDSEC\n0\nEOF")


try:
    drawing(sys.argv[1])
except Exception as error:
    sys.exit(str(error))
