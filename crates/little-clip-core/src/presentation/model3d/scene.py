"""Run only in the disposable preview namespace. No GUI, renderer, or scripts."""
import io
import json
from pathlib import Path
import re
import subprocess
import sys
import urllib.parse

sys.path.append("/packages")
import numpy as np


class Scene:
    """Tightly packed triangles, optional UV atlas and named selection ranges."""

    def __init__(self):
        self.count = 0
        self.faces = []
        self.maps = []
        self.atlas = None
        self.tiles = {}
        self.groups = []
        self.properties = []

    def detail(self, key, value):
        if len(self.properties) < 88 and value is not None:
            self.properties.append((key[:80], str(value)[:200]))

    def group(self, label, start):
        if label and start < self.count and len(self.groups) < 512:
            self.groups.append((label[:128], start, self.count))

    def tile(self, source):
        if source is None:
            return None
        if source in self.tiles:
            return self.tiles[source]
        if len(self.tiles) >= 16:
            return None
        try:
            image = picture(source)
        except (OSError, ValueError, ImportError, RuntimeError):
            self.detail("Unavailable texture", source)
            return None
        if self.atlas is None:
            self.atlas = np.full((1024, 1024, 4), 255, dtype="u1")
        y, x = divmod(len(self.tiles), 4)
        x, y = x * 256 + 2, y * 256 + 2
        self.atlas[y:y + 252, x:x + 252] = image
        self.tiles[source] = (x, y)
        self.detail("Diffuse map", source.removeprefix("/asset/"))
        return x, y

    def emit(self, points, indices, color, tile=None, uv=None, flip=False):
        n = len(indices)
        if not n:
            return
        if self.count + n > 1_000_000 or len(self.faces) >= 32768:
            raise ValueError("Scene exceeds the mesh or face budget")
        if indices.min() < 0 or indices.max() >= len(points):
            raise ValueError("Vertex outside the source mesh")
        output = np.empty((n, 12), dtype="<f4")
        output[:, :9] = points[indices[:, ::-1] if flip else indices].reshape(n, 9)
        output[:, 9:] = np.clip(color, 0, 1)
        coords = None
        if tile is not None and uv is not None:
            coords = np.array(uv[:, ::-1] if flip else uv, dtype="<f4")
            coords -= np.floor(coords.min(axis=1, keepdims=True))
            coords[:, :, 1] = 1 - coords[:, :, 1]
            coords = (np.clip(coords, 0, 1) * 251 + np.array(tile, dtype="<f4") + 0.5)
            # The strip and reduced renderers keep a representative texel.
            u, v = coords.mean(axis=1).astype(int).T
            output[:, 9:] = self.atlas[v, u, :3] / 255
            coords /= 1024
        self.faces.append(output)
        self.maps.append(coords)
        self.count += n

    def write(self):
        if not self.count:
            raise ValueError("No visible supported faces in this scene")
        header = dict(count=self.count, properties=self.properties, groups=self.groups,
                      textured=self.atlas is not None)
        output = sys.stdout.buffer
        output.write(json.dumps(header, ensure_ascii=False).encode() + b"\n")
        for array in self.faces:
            output.write(array.tobytes())
        if self.atlas is not None:
            output.write(self.atlas.tobytes())
            for face, uv in zip(self.faces, self.maps):
                output.write(uv.tobytes() if uv is not None else bytes(len(face) * 24))


def picture(source):
    """Read a staged regular file or a packed USDZ image, never a host URI."""
    from PIL import Image

    if source.startswith("/asset/__preview__.usdz[") and source.endswith("]"):
        from pxr import Ar
        asset = Ar.GetResolver().OpenAsset(Ar.ResolvedPath(source))
        if not asset or asset.GetSize() > 16 << 20:
            raise ValueError("Bad package texture")
        handle = io.BytesIO(asset.GetBuffer())
    else:
        path = Path(urllib.parse.unquote(source))
        if not path.resolve().is_relative_to("/asset") or not path.is_file():
            raise ValueError("Missing local map")
        handle = path
    with Image.open(handle) as image:
        if image.width * image.height > 16_777_216:
            raise ValueError("Large diffuse texture")
        return np.asarray(image.convert("RGBA").resize((252, 252)))


def transformed(points, matrix):
    return np.asarray(points) @ matrix[:3, :3].T + matrix[:3, 3]


def ifc_header(scene, path):
    source = path.read_bytes()
    header = source[:131072]
    schema = re.search(rb"FILE_SCHEMA\s*\(\s*\(\s*'([^']+)'", header, re.I)
    if schema:
        scene.detail("Schema", schema[1].decode(errors="replace"))
    project = re.search(rb"IFCPROJECT\s*\(\s*'[^']*'\s*,[^,]*,\s*'([^']*)'", source, re.I)
    if project:
        scene.detail("Project", project[1].decode(errors="replace"))
    from collections import Counter
    ids = Counter(each[1].upper() for each in re.finditer(rb"#\d+\s*=\s*(IFC\w{1,80})\s*\(", source, re.I))
    scene.detail("Entities", sum(ids.values()))
    scene.detail("Storeys", ids[b"IFCBUILDINGSTOREY"])
    scene.detail("Spaces", ids[b"IFCSPACE"])
    names = re.finditer(rb"IFCBUILDINGSTOREY\s*\(\s*'([^']{1,22})'\s*,[^,]*,\s*'([^']*)'", source, re.I)
    return {m[1].decode(errors="replace"): m[2].decode(errors="replace") for m in names}


def material(scene, record):
    color, source = [0.65, 0.67, 0.7], None
    for prop in record.get("properties", []):
        if prop["key"] == "$clr.diffuse":
            color = prop["value"][:3]
        if prop["key"] == "$tex.file" and prop["semantic"] in (1, 12):
            source = prop["value"]
        if prop["key"] == "?mat.name":
            scene.detail("Material", prop["value"])
    return color, scene.tile(source)


def inverted_x3d_cone(points):
    # Assimp emits a collapsed bottom ring for Cone. Detect its repeated
    # on-axis vertices and opposite circular rim before any node transforms.
    if len(points) < 12:
        return False
    y = points[:, 1]
    half = y.max()
    if half <= 0 or not np.all(np.abs(y) == half):
        return False
    radius = np.hypot(points[:, 0], points[:, 2])
    tip = radius[y < 0]
    rim = radius[radius > 0]
    return (len(tip) >= 3 and not tip.any() and len(rim) >= 3
            and np.allclose(rim, rim[0], atol=0, rtol=2e-5))


def assimp_mesh(scene, mesh, matrix, materials, x3d):
    points = np.asarray(mesh["vertices"]).reshape(-1, 3)
    if x3d and inverted_x3d_cone(points):
        # Rotate around local X, preserving winding and the parent transform.
        points[:, 1:] *= -1
    faces = np.array([face for face in mesh["faces"] if len(face) == 3], dtype=int)
    color, tile = materials[mesh["materialindex"]]
    uv = None
    if len(faces) and mesh.get("texturecoords"):
        uv = np.asarray(mesh["texturecoords"][0]).reshape(len(points), -1)[faces, :2]
    scene.emit(transformed(points, matrix), faces, color, tile, uv, np.linalg.det(matrix[:3, :3]) < 0)


def legacy(scene, path):
    # Assimp never sees the source directory. Its intermediate file lives
    # entirely on a private, size-limited tmpfs.
    storeys = ifc_header(scene, path) if path.suffix == ".ifc" else {}
    dst = Path("/tmp/converted.json")
    subprocess.run(["/usr/bin/assimp", "export", path, dst, "-fassjson", "-tri"],
                   check=True, stdout=subprocess.DEVNULL)
    data = json.loads(dst.read_bytes())
    scene.detail("Meshes", len(data["meshes"]))
    scene.detail("Materials", len(data["materials"]))
    materials = [material(scene, m) for m in data["materials"]]
    has_cones = path.suffix == ".x3d" and b"<Cone" in path.read_bytes()

    def visit(node, parent, depth):
        matrix = parent @ np.array(node["transformation"]).reshape(4, 4)
        label = node.get("name", "")
        if label and label != str(path) and not label.startswith("$"):
            scene.detail(f"Level {depth}", label)
        start = scene.count
        for index in node.get("meshes", []):
            assimp_mesh(scene, data["meshes"][index], matrix, materials, has_cones)
        for child in node.get("children", []):
            visit(child, matrix, depth + 1)
        if label.startswith("IfcBuildingStorey"):
            name, _, guid = label.removeprefix("IfcBuildingStorey_").rpartition("_")
            scene.group(storeys.get(guid) or name or label, start)
        elif depth == 1 and path.suffix != ".ifc":
            scene.group(label, start)

    visit(data["rootnode"], np.eye(4), 0)


def vrml_appearances(path, count):
    # VTK exposes transformed geometry and UVs but discards ImageTexture.
    # Only pair literal shape definitions when the actor count matches.
    source = re.sub(r"#.*", "", path.read_text(errors="replace"))
    matches = list(re.finditer(r"\b(?:DEF\s+([\w.-]+)\s+)?Shape\s*\{", source))
    if len(matches) != count:
        return {}
    appearances = {}
    for i, match in enumerate(matches):
        end = matches[i + 1].start() if i + 1 < count else len(source)
        image = re.search(r'\bImageTexture\s*\{[^{}]*?\burl\s*\[?\s*"([^"]+)"', source[match.end():end])
        appearances[i] = match[1], image[1] if image else None
    return appearances


def vrml(scene, path):
    from vtkmodules.vtkIOImport import vtkVRMLImporter
    from vtkmodules.vtkFiltersCore import vtkTriangleFilter
    from vtkmodules.util.numpy_support import vtk_to_numpy
    importer = vtkVRMLImporter()
    importer.SetFileName(str(path))
    importer.Update()
    actors = importer.GetRenderer().GetActors()
    scene.detail("Shapes", actors.GetNumberOfItems())
    appearances = vrml_appearances(path, actors.GetNumberOfItems())
    for index, actor in enumerate(actors):
        start = scene.count
        triangles = vtkTriangleFilter()
        triangles.SetInputConnection(actor.GetMapper().GetInputConnection(0, 0))
        triangles.Update()
        mesh = triangles.GetOutput()
        if not mesh.GetNumberOfPolys():
            continue
        points = vtk_to_numpy(mesh.GetPoints().GetData())
        faces = vtk_to_numpy(mesh.GetPolys().GetConnectivityArray()).reshape(-1, 3)
        matrix = np.array([actor.GetMatrix().GetElement(i, j) for i in range(4) for j in range(4)]).reshape(4, 4)
        label, image = appearances.get(index, (None, None))
        coords = mesh.GetPointData().GetTCoords()
        uv = vtk_to_numpy(coords)[faces] if coords else None
        scene.emit(transformed(points, matrix), faces, actor.GetProperty().GetDiffuseColor(),
                   scene.tile(image), uv, np.linalg.det(matrix[:3, :3]) < 0)
        scene.group(label or f"Shape {index + 1}", start)


def usd_material(scene, prim):
    from pxr import UsdShade
    material, _ = UsdShade.MaterialBindingAPI(prim).ComputeBoundMaterial()
    if material:
        scene.detail("Material", material.GetPath())
        shader, _, _ = material.ComputeSurfaceSource()
        if shader:
            base = shader.GetInput("diffuseColor")
            if base and base.HasConnectedSource():
                src, _, _ = base.GetConnectedSource()
                texture = src.GetInput("file")
                if texture and (file := texture.Get()):
                    return (1, 1, 1), scene.tile(file.resolvedPath or file.path)
            if base and base.Get() is not None:
                return base.Get(), None
    color = prim.GetAttribute("primvars:displayColor").Get()
    return (color[0] if color else [0.7, 0.7, 0.7]), None


def usd_mesh(prim, time):
    from pxr import UsdGeom
    mesh = UsdGeom.Mesh(prim)
    points = np.asarray(mesh.GetPointsAttr().Get(time))
    indices = np.asarray(mesh.GetFaceVertexIndicesAttr().Get(time))
    sizes = np.asarray(mesh.GetFaceVertexCountsAttr().Get(time), dtype=np.int64)
    if sizes.size == 0 or sizes.min() < 3 or sizes.sum() != len(indices) or len(indices) > 3_000_000:
        raise ValueError("Invalid or oversized face buffer")
    # Triangulate the saved mesh cage, retaining face-varying UV indices.
    start = np.cumsum(sizes) - sizes
    first = np.repeat(start, sizes - 2)
    second = np.arange(len(first)) + np.repeat(np.arange(len(sizes)) * 2, sizes - 2) + 1
    corners = np.stack([first, second, second + 1], axis=1)
    triangles = indices[corners]
    st = UsdGeom.PrimvarsAPI(prim).GetPrimvar("st")
    uv = None
    if st and st.HasValue():
        coords = np.asarray(st.ComputeFlattened(time))
        lookup = corners if st.GetInterpolation() == "faceVarying" else triangles
        if coords.ndim == 2 and coords.shape[1] == 2 and lookup.max() < len(coords):
            uv = coords[lookup]
    return points, triangles, uv


def cube(prim, time):
    s = prim.GetAttribute("size").Get(time) / 2
    points = np.array([[-s,-s,-s], [s,-s,-s], [s,s,-s], [-s,s,-s],
                       [-s,-s,s], [s,-s,s], [s,s,s], [-s,s,s]])
    quads = np.array([[3,2,1,0], [4,5,6,7], [0,1,5,4], [1,2,6,5], [2,3,7,6], [3,0,4,7]])
    return points, quads[:, [[0,1,2], [0,2,3]]].reshape(-1,3), None


def round_primitive(prim, time):
    kind = prim.GetTypeName()
    radius = prim.GetAttribute("radius").Get(time)
    theta = np.arange(24) * np.pi / 12
    if kind == "Sphere":
        angles = np.linspace(-np.pi / 2, np.pi / 2, 13)
        profile = zip(radius * np.sin(angles), radius * np.cos(angles))
    else:
        h = prim.GetAttribute("height").Get(time) / 2
        profile = [(-h, 0), (-h, radius), (h, 0 if kind == "Cone" else radius), (h, 0)]
    rings = [[[r * np.cos(t), r * np.sin(t), z] for t in theta] for z, r in profile]
    points = np.asarray(rings).reshape(-1, 3)
    axis = prim.GetAttribute("axis").Get()
    points = np.roll(points, {"X": 1, "Y": 2}.get(axis, 0), axis=1)
    faces = []
    for i in range(len(points) - 24):
        j = i - i % 24 + (i + 1) % 24
        faces.extend(((i, j, i + 24), (i + 24, j, j + 24)))
    return points, np.array(faces), None


def usd(scene, path):
    from pxr import Usd, UsdGeom
    stage = Usd.Stage.Open(str(path))
    axis = UsdGeom.GetStageUpAxis(stage)
    units = UsdGeom.GetStageMetersPerUnit(stage)
    time = Usd.TimeCode(stage.GetStartTimeCode())
    scene.detail("Up axis", axis)
    scene.detail("Meters per unit", units)
    scene.detail("Default prim", stage.GetDefaultPrim().GetPath() if stage.GetDefaultPrim() else None)
    scene.detail("Description", stage.GetRootLayer().documentation)
    scene.detail("Comment", stage.GetRootLayer().comment)
    transforms = UsdGeom.XformCache(time)
    shapes = {"Mesh": usd_mesh, "Cube": cube, "Cone": round_primitive,
              "Cylinder": round_primitive, "Sphere": round_primitive}
    for prim in Usd.PrimRange.Stage(stage, Usd.TraverseInstanceProxies()):
        scene.detail(prim.GetTypeName() or "Prim", prim.GetPath())
        if prim.GetTypeName() not in shapes or UsdGeom.Imageable(prim).ComputeVisibility(time) == "invisible":
            continue
        points, faces, uv = shapes[prim.GetTypeName()](prim, time)
        color, tile = usd_material(scene, prim)
        matrix = np.asarray(transforms.GetLocalToWorldTransform(prim)).T
        points = transformed(points, matrix) * units
        if axis == "Z":
            points = points[:, [0, 2, 1]] * (1, 1, -1)
        start = scene.count
        left = prim.GetAttribute("orientation").Get() == "leftHanded"
        scene.emit(points, faces, color, tile, uv, left != (np.linalg.det(matrix[:3,:3]) < 0))
        scene.group(str(prim.GetPath()), start)


path = Path(sys.argv[1])
scene = Scene()
reader = usd if path.suffix.startswith(".usd") else vrml if path.suffix == ".wrl" else legacy
reader(scene, path)
scene.write()
