"""Render a bounded dotLottie animation window."""

import ctypes as c
import json
import sys
import zipfile

_, page, section, large = sys.argv[1:]
page, section = int(page), int(section)
source = "/input"
edge = 1600 if large == "large" else 320


def emit(w, h, pages, *, sections=(), count=1, first=0, total=1, fps=0):
    header = dict(
        width=w,
        height=h,
        count=count,
        first=first,
        total=total,
        fps=fps,
        pages=pages,
        sections=sections,
    )
    print(json.dumps(header), flush=True)


def archive_json(z, name):
    raw = z.open(name).read((8 << 20) + 1)
    if len(raw) > 8 << 20:
        raise ValueError("Oversized animation")
    return json.loads(raw)


def animation_data():
    with zipfile.ZipFile(source) as z:
        manifest = archive_json(z, "manifest.json")
        ids = [a["id"] for a in manifest["animations"][:256]]
        if any(not isinstance(n, str) or len(n) > 120 for n in ids):
            raise ValueError("Invalid animation identifier")
        choices = [folder + "/" + ids[section] + ".json" for folder in ("a", "animations")]
        obj = archive_json(z, next(name for name in choices if name in z.namelist()))
        embed_images(z, obj)
        raw = json.dumps(obj).encode()
    return raw, ids


def embed_images(z, obj):
    # Keep all image lookups inside the package. No external paths.
    import base64

    amount = 0
    for asset in obj.get("assets", []):
        p = asset.get("p", "")
        if p and not p.startswith("data:"):
            key = next(
                (s for s in (asset.get("u", "") + p, "i/" + p, "images/" + p) if s in z.namelist()),
                None,
            )
            if not key:
                raise ValueError("Missing image in animation package")
            data = z.open(key).read((4 << 20) + 1)
            amount += len(data)
            if amount > 4 << 20:
                raise ValueError("Oversized embedded artwork")
            asset.update(
                p="data:image/"
                + ("png" if data.startswith(b"\x89PNG") else "jpeg")
                + ";base64,"
                + base64.b64encode(data).decode(),
                u="",
                e=1,
            )


def animation():
    raw, ids = animation_data()
    lib = c.CDLL("libtlottie.so")
    ptr = c.c_void_p
    lib.tlottie_new.argtypes = [c.c_char_p, c.c_size_t]
    lib.tlottie_new.restype = ptr
    obj = lib.tlottie_new(raw, len(raw))
    if not obj:
        raise ValueError("Invalid Lottie animation")

    def prop(key, ty=c.c_uint32):
        f = getattr(lib, "tlottie_" + key)
        f.argtypes = [ptr]
        f.restype = ty
        return f(obj)

    w, h = prop("width"), prop("height")
    total = prop("frame_count")
    fps = prop("frame_rate", c.c_float)
    if not (w and h and 0 < fps <= 1000 and 0 < total <= 1000000):
        raise ValueError("Invalid timeline")
    scale = (320 if edge > 320 else 144) / max(w, h)
    w, h = max(1, round(scale * w)), max(1, round(scale * h))
    start = page
    count = min(total - start, 64 if edge > 320 else 12)
    emit(w, h, total, sections=ids, count=count, first=start, total=total, fps=fps)
    render = lib.tlottie_render
    render.argtypes = [ptr, c.c_float, c.c_uint32, c.c_uint32, ptr, c.c_size_t, c.c_uint32]
    buf = (c.c_uint32 * (w * h))()
    for frame in range(start, start + count):
        if render(obj, frame, w, h, buf, w * h, 1):
            raise ValueError("Could not render animation")
        sys.stdout.buffer.write(buf)


try:
    animation()
except Exception as e:
    sys.exit(str(e)[:500])
