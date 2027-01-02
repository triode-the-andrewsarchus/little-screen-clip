"""Read one bounded, strided plane in a disposable process. Never execute workspace code."""
import itertools
import json
import math
import os
import sys

sys.path.insert(0, "/packages")
os.environ["HDF5_PLUGIN_PRELOAD"] = "::"
os.environ["HDF5_USE_FILE_LOCKING"] = "FALSE"

try:
    import numpy as np
except ImportError:
    sys.exit("Install the optional scientific Python readers from README.md.")

PATH = "/input"
ext, row, indices, mode, edge = sys.argv[1:]
row, indices, EDGE = int(row), json.loads(indices), int(edge)
catalog = []
limited = False
budget = 0


def clean(value, limit=128):
    if isinstance(value, bytes):
        value = value.decode("utf8", "replace")
    return str(value).strip()[:limit]


def attributes(items):
    return "\n".join(f"{clean(k)} = {clean(v, 256)}" for k, v in itertools.islice(items, 24))


def coverage(attributes):
    keys = ("time_coverage_start", "time_coverage_end", "geospatial_lat_min",
            "geospatial_lat_max", "geospatial_lon_min", "geospatial_lon_max")
    return {k: clean(attributes[k], 256) for k in keys if k in attributes}


def register(name, shape, dtype, read, *, axes=(), detail="", units="", weather=None,
             compression="", bounds=None):
    global budget, limited
    shape = list(map(int, shape))
    if len(shape) > 32 or any(d < 0 or d > 2**53 for d in shape):
        limited = True
        return
    if len(catalog) >= 512 or budget >= 700_000:
        limited = True
        return
    axes = [clean(a or f"dim {i}", 48) for i, a in enumerate(itertools.islice(axes or (), len(shape)))]
    item = dict(name=clean(name, 500), shape=shape, dtype=clean(dtype), axes=axes,
                detail=clean(detail, 4096), units=clean(units), weather=weather,
                numeric=read is not None and all(shape))
    if compression:
        item['compression'] = clean(compression)
    if bounds:
        item['coverage'] = bounds
    budget += len(json.dumps(item))
    catalog.append((item, read))


def numeric(dtype):
    return np.dtype(dtype).kind in "biufc"


def hdf5(matlab=False):
    import h5py
    db = h5py.File(PATH, "r")
    bounds = coverage(db.attrs)

    def visit(name, obj):
        if len(catalog) >= 512:
            global limited
            limited = True
            return True
        if not isinstance(obj, h5py.Dataset) or name.startswith("#refs#/"):
            return
        shape = obj.shape or ()
        axes = [dim.label for dim in obj.dims] if shape else []
        if matlab:
            shape = shape[::-1]
            axes.reverse()

        def read(key):
            values = obj[key[::-1]].T if matlab else obj[key]
            if "_FillValue" in obj.attrs:
                values = np.ma.masked_equal(values, obj.attrs["_FillValue"])
            return values

        safe = obj.shape is not None and not obj.is_virtual and not obj.external
        detail = attributes(obj.attrs.items())
        if not safe:
            detail += "\nExternal, virtual or null dataset · metadata only"
        register(name, shape, obj.dtype, read if safe and numeric(obj.dtype) else None,
                 detail=detail, axes=axes, units=obj.attrs.get("units", ""),
                 compression=obj.compression or "None", bounds=bounds | coverage(obj.attrs))

    db.visititems(visit)
    return "HDF5", attributes(db.attrs.items())


def hdf4():
    from pyhdf.SD import SD, SDC
    db = SD(PATH, SDC.READ)
    kinds = {getattr(SDC, k): k.lower() for k in
             ("INT8", "UINT8", "INT16", "UINT16", "INT32", "UINT32", "FLOAT32", "FLOAT64")}
    for name, (axes, shape, kind, index) in db.datasets().items():
        var = db.select(index)
        attrs = var.attributes()

        def read(key, var=var, attrs=attrs):
            start = [s.start if isinstance(s, slice) else s for s in key]
            stride = [s.step if isinstance(s, slice) else 1 for s in key]
            count = [len(range(s.start, s.stop, s.step)) if isinstance(s, slice) else 1 for s in key]
            values = var.get(start, count, stride)
            if "_FillValue" in attrs:
                values = np.ma.masked_equal(values, attrs["_FillValue"])
            return values

        register(name, shape, kinds.get(kind, f"type {kind}"), read if kind in kinds else None,
                 detail=attributes(attrs.items()), axes=axes, units=attrs.get("units", ""))
    return "HDF4", attributes(db.attributes().items())


def netcdf():
    from netCDF4 import Dataset
    db = Dataset(PATH, "r")
    bounds = coverage(db.__dict__)

    def attrs(obj):
        return attributes((k, obj.getncattr(k)) for k in obj.ncattrs())

    def visit(group):
        for var in group.variables.values():
            name = group.path.rstrip("/") + "/" + var.name
            filters = var.filters() or {}
            codec = next((k for k in ("zlib", "szip", "zstd", "bzip2", "blosc") if filters.get(k)), None)
            register(name, var.shape, var.dtype, var.__getitem__ if numeric(var.dtype) else None,
                     compression="Gzip" if codec == "zlib" else (codec or "None"),
                     bounds=bounds | coverage(var.__dict__),
                     axes=var.dimensions, detail=attrs(var), units=getattr(var, "units", ""))
        for child in group.groups.values():
            visit(child)

    visit(db)
    dims = ", ".join(f"{name} [{len(dim)}]" for name, dim in db.dimensions.items())
    return f"NetCDF · {db.data_model}", f"Dimensions · {dims}\n{attrs(db)}"


def matlab():
    with open(PATH, "rb") as f:
        header = f.read(128)
    endian = "little" if header[126:128] == b"IM" else "big"
    info = f"{clean(header[:116])} · {endian} endian"
    if header.startswith(b"MATLAB 7.3"):
        return "MATLAB 7.3", info + "\n" + hdf5(True)[1]

    from scipy.io import whosmat, loadmat
    kinds = {"single", "double", "logical", "int8", "uint8", "int16", "uint16",
             "int32", "uint32", "int64", "uint64", "sparse"}
    for name, shape, kind in whosmat(PATH, appendmat=False):
        def read(key, name=name):
            value = loadmat(PATH, appendmat=False, variable_names=[name])[name]
            if hasattr(value, "tocsr"):
                return value.tocsr()[key].toarray()
            return value[key]

        # Level 5 compression is per variable. Never inflate a whole workspace.
        ok = kind in kinds and math.prod(shape) <= 16_777_216
        register(name, shape, kind, read if ok else None)
    return "MATLAB Level 5", info


def chunk_keys(array, key):
    def chunks(s, size):
        if isinstance(s, int):
            return [s // size]
        return sorted({i // size for i in range(s.start, s.stop, s.step)})[:257]

    selections = [chunks(s, n) for s, n in zip(key, array.shards or array.chunks)]
    if math.prod(map(len, selections)) > 256:
        raise ValueError("Slice spans more than 256 storage chunks")
    return [array.metadata.encode_chunk_key(index) for index in itertools.product(*selections)]


def zarr_compression(meta):
    # V2 has a single compressor. V3 also lists transforms and checksums.
    compressor = meta.get("compressor")
    if compressor:
        return compressor.get("id")
    codecs = (c.get("name") for c in meta.get("codecs", []))
    return ", ".join(c for c in codecs if c and c not in ("transpose", "bytes", "crc32c")) or "None"


def zarr_store():
    import zarr
    store = zarr.storage.ZipStore(PATH, mode="r")
    db = zarr.open(store=store, mode="r", use_consolidated=False)
    bounds = coverage(db.attrs)
    members = [("", db)] if isinstance(db, zarr.Array) else db.members(max_depth=None)
    for name, var in sorted(members):
        if not isinstance(var, zarr.Array):
            continue
        meta = var.metadata.to_dict()
        codecs = meta.get("codecs") or meta.get("compressor") or "none"
        detail = f"Chunks · {var.chunks}\nCodecs · {clean(codecs, 512)}\n{attributes(var.attrs.items())}"
        axes = meta.get("dimension_names") or var.attrs.get("_ARRAY_DIMENSIONS", [])
        register(name or "/", var.shape, var.dtype, var if numeric(var.dtype) else None,
                 compression=zarr_compression(meta), bounds=bounds | coverage(var.attrs),
                 axes=axes, detail=detail, units=var.attrs.get("units", ""))
    return f"Zarr v{db.metadata.zarr_format}", attributes(db.attrs.items())


def grids():
    import eccodes as ec

    def messages():
        with open(PATH, "rb") as handle:
            while (msg := ec.codes_grib_new_from_file(handle)) is not None:
                try:
                    yield msg
                finally:
                    ec.codes_release(msg)

    def get(msg, key, default=""):
        return ec.codes_get(msg, key) if ec.codes_is_defined(msg, key) else default

    def load(idx, key, nx, ny):
        for i, msg in enumerate(messages()):
            if i != idx:
                continue
            scan = get(msg, "jPointsAreConsecutive", 0)
            alt = get(msg, "alternativeRowScanning", 0)

            def plane(field):
                values = ec.codes_get_array(msg, field).reshape((nx, ny) if scan else (ny, nx))
                if alt:
                    values[1::2] = values[1::2, ::-1]
                return (values.T if scan else values)[key]

            values = plane("values")
            if get(msg, "bitmapPresent", 0):
                values = np.ma.masked_equal(values, get(msg, "missingValue"))
            return values, plane("latitudes"), plane("longitudes")
        raise ValueError("Missing GRIB field")

    editions = set()
    for i, msg in enumerate(messages()):
        if i == 512:
            global limited
            limited = True
            break
        editions.add(str(get(msg, "edition")))
        nx, ny = int(get(msg, "Nx", 0)), int(get(msg, "Ny", 0))
        size = get(msg, "numberOfPoints")
        regular = nx * ny == size and 0 < size <= 4_000_000
        time = f'{get(msg, "validityDate")} {int(get(msg, "validityTime", 0)):04d} UTC'
        level = f'{get(msg, "typeOfLevel")} {get(msg, "level")}'
        variable = clean(get(msg, "shortName"))
        fields = ["name", "paramId", "gridType", "centre", "dataDate", "dataTime",
                  "stepRange", "stepUnits", "tablesVersion", "table2Version", "numberOfPoints"]
        info = attributes((k, get(msg, k)) for k in fields if ec.codes_is_defined(msg, k))
        weather = dict(time=time, level=level, variable=variable)

        def read(key, i=i, nx=nx, ny=ny):
            return load(i, key, nx, ny)

        register(f"{variable} · {level} · {time}", (ny, nx) if regular else (size,),
                 get(msg, "name"), read if regular else None, units=get(msg, "units"),
                 axes=["row", "column"], weather=weather, detail=info)
    if not editions:
        raise ValueError("No GRIB messages")
    return "GRIB " + "/".join(sorted(editions)), "Valid times in UTC"


def packed(plane):
    data = np.ma.asarray(plane)
    if np.iscomplexobj(data):
        data = np.abs(data)
    data = data.astype("float64").filled(np.nan).ravel()
    return [v if math.isfinite(v) else None for v in data.tolist()]


def sample(item, read):
    shape = item["shape"]
    axes = shape[:-2]
    fixed = indices or [0] * len(axes)
    if len(fixed) != len(axes) or any(not 0 <= i < n for i, n in zip(fixed, axes)):
        raise ValueError("Invalid slice indices")
    key = tuple(fixed) + tuple(slice(0, n, (n + EDGE - 1) // EDGE) for n in shape[-2:])
    if ext == "zarr":
        keys = chunk_keys(read, key)
        if mode == "plan":
            return dict(group=read.path, keys=keys)
    result = read[key] if ext == "zarr" else read(key)
    coords = {}
    if item["weather"]:
        result, lat, lon = result
        coords = dict(lat=packed(lat), lon=packed(lon))
    samples = [len(range(s.start, s.stop, s.step)) for s in key if isinstance(s, slice)]
    height, width = ([1, 1] + samples)[-2:]
    if np.size(result) != height * width:
        raise ValueError("Unexpected slice dimensions")
    magnitude = bool(np.iscomplexobj(result))
    if magnitude:
        item["detail"] += "\nComplex values shown as magnitude"
    return dict(height=height, width=width, values=packed(result), magnitude=magnitude, **coords)


def main():
    if ext in ("grib", "grb", "grib2", "grb2"):
        title, info = grids()
    elif ext == "mat":
        title, info = matlab()
    elif ext in ("nc", "nc4"):
        title, info = netcdf()
    elif ext == "zarr":
        title, info = zarr_store()
    else:
        with open(PATH, "rb") as f:
            title, info = hdf4() if f.read(4) == b"\x0e\x03\x13\x01" else hdf5()

    # Lead with a plottable variable, ahead of coordinate vectors and metadata.
    catalog.sort(key=lambda entry: (not entry[0]["numeric"], len(entry[0]["shape"]) < 2))
    response = dict(title=title, info=clean(info, 8192), limited=limited,
                    items=[entry[0] for entry in catalog])
    if mode != "catalog" and catalog and catalog[row][0]["numeric"]:
        try:
            response["plan" if mode == "plan" else "plane"] = sample(*catalog[row])
        except (ValueError, IndexError, TypeError, RuntimeError, OSError) as e:
            response["error"] = clean(e, 500)
    print(json.dumps(response, allow_nan=False, separators=(",", ":")))


try:
    main()
except ImportError as e:
    sys.exit(f"Scientific reader missing ({e}). Install the optional Python packages from README.md.")
except Exception as e:
    sys.exit(f"Unable to inspect {ext.upper()}: {clean(e, 500)}")
