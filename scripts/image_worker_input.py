"""Input admission for the background-removal and depth workers."""

import importlib.util
import io
import os
from pathlib import Path
import re
import sys

MAX_IMAGE_BYTES = 256 * 1024 * 1024


def use_worker_environment(*packages):
    missing = [name for name in packages if importlib.util.find_spec(name) is None]
    if not missing:
        return
    interpreter = Path("~/.local/share/little-screen-clip/nobg-venv/bin/python").expanduser()
    if interpreter.is_file() and sys.executable != str(interpreter):
        os.execv(interpreter, [str(interpreter), *sys.argv])
    raise SystemExit(f"Missing image worker dependencies: {', '.join(missing)}. Install them in {interpreter.parent.parent}.")


def load_image(source):
    from PIL import Image

    if source == "-":
        payload = sys.stdin.buffer.read(MAX_IMAGE_BYTES + 1)
    else:
        with open(source, "rb") as stream:
            payload = stream.read(MAX_IMAGE_BYTES + 1)
    if not payload:
        raise ValueError("No input image data")
    if len(payload) > MAX_IMAGE_BYTES:
        raise ValueError("Input image exceeds the 256 MiB byte limit")
    with Image.open(io.BytesIO(payload)) as image:
        return image.convert("RGB")


def pinned_revision(model, revision):
    """Resolve mutable custom references before loading any model assets."""
    if Path(model).is_dir():
        return None
    if revision and re.fullmatch(r"[a-f0-9]{40}", revision):
        return revision
    from huggingface_hub import model_info

    commit = model_info(model, revision=revision).sha
    if not commit or not re.fullmatch(r"[a-f0-9]{40}", commit):
        raise ValueError(f"Cannot resolve an immutable model revision for {model}")
    return commit
