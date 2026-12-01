#!/usr/bin/env python3
"""
AI Image Inpainting Worker for little-screen-clip using LaMa (Large Mask Inpainting) ONNX.

Usage:
    python3 inpaint_lama.py <image_path> <mask_path> <output_path>
    python3 inpaint_lama.py --image <image_path> --mask <mask_path> --output <output_path>
"""

import os
import sys
import tempfile
import time

import argparse
import fcntl
import hashlib
import json
from pathlib import Path
import urllib.parse
import urllib.request

MODEL_CACHE_DIR = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "little-screen-clip/models"
MODEL_PINS = json.loads(Path(__file__).with_name("lama_models.json").read_text())
MAX_OVERRIDE_BYTES = 512 * 1024 * 1024


def require_https(url):
    parts = urllib.parse.urlsplit(url)
    if parts.scheme != "https" or not parts.hostname:
        raise ValueError("LaMa model downloads require HTTPS")
    return url


class HttpsRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return super().redirect_request(req, fp, code, msg, headers, require_https(newurl))


def model_spec(url):
    for pin in MODEL_PINS:
        if url == pin["url"] or url in pin["aliases"]:
            return pin
    require_https(url)
    key = hashlib.sha256(url.encode()).hexdigest()
    return {
        "name": f"lama-override-{key}.onnx",
        "url": url,
        "bytes": None,
        "sha256": None,
        "byte_scale": False,
    }


def cached_model_valid(path, model):
    try:
        with path.open("rb") as stream:
            size = os.fstat(stream.fileno()).st_size
            if model["bytes"] is None:
                return 1_000_000 < size <= MAX_OVERRIDE_BYTES
            if size != model["bytes"]:
                return False
            checksum = hashlib.sha256()
            for block in iter(lambda: stream.read(1024 * 1024), b""):
                checksum.update(block)
            return checksum.hexdigest() == model["sha256"]
    except FileNotFoundError:
        return False


def fetch_model(model, target, deadline):
    opener = urllib.request.build_opener(HttpsRedirect())
    request = urllib.request.Request(require_https(model["url"]), headers={"User-Agent": "little-screen-clip/1.0"})
    size = 0
    checksum = hashlib.sha256()
    temporary = None
    maximum = model["bytes"] or MAX_OVERRIDE_BYTES
    last_report = time.monotonic()
    try:
        with opener.open(request, timeout=30) as response, tempfile.NamedTemporaryFile(
            dir=target.parent, prefix=f"{target.name}.", suffix=".tmp", delete=False
        ) as output:
            temporary = Path(output.name)
            declared = response.headers.get("Content-Length")
            declared = int(declared) if declared is not None else None
            if declared is not None and not 0 < declared <= maximum:
                raise ValueError("Unexpected LaMa download size")
            while True:
                block = response.read1(64 * 1024)
                if time.monotonic() >= deadline:
                    raise TimeoutError("LaMa download exceeded ten minutes")
                if not block:
                    break
                size += len(block)
                if size > maximum:
                    raise ValueError("LaMa download exceeded its size limit")
                output.write(block)
                checksum.update(block)
                if declared and time.monotonic() - last_report >= 1:
                    print(f"Downloading LaMa: {size / declared:.0%}", file=sys.stderr, flush=True)
                    last_report = time.monotonic()
            if declared is not None and size != declared:
                raise ValueError("Incomplete LaMa download")
            if model["bytes"] is not None:
                if size != model["bytes"] or checksum.hexdigest() != model["sha256"]:
                    raise ValueError("LaMa download failed size or SHA-256 verification")
            elif size <= 1_000_000:
                raise ValueError("LaMa override model is too small")
            output.flush()
            os.fsync(output.fileno())
        os.replace(temporary, target)
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def prepare_cached_model(target, model):
    deadline = time.monotonic() + 600
    with target.with_name(f"{target.name}.lock").open("a+b") as lock:
        while True:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                break
            except BlockingIOError:
                if time.monotonic() >= deadline:
                    raise TimeoutError("LaMa cache lock timed out")
                time.sleep(0.05)
        if not cached_model_valid(target, model):
            print(f"Downloading LaMa model to {target}...", file=sys.stderr, flush=True)
            fetch_model(model, target, deadline)


def ensure_model_path(model_arg: str | None, model_url: str | None = None):
    if model_arg:
        if not os.path.isfile(model_arg):
            raise FileNotFoundError(model_arg)
        local = Path(model_arg)
        byte_scale = any(
            pin["byte_scale"] and cached_model_valid(local, pin)
            for pin in MODEL_PINS
        )
        return model_arg, byte_scale

    env_url = os.environ.get("LAMA_MODEL_URL") or os.environ.get("BIG_LAMA_MODEL_URL")
    candidates = [model_spec(url.strip()) for url in (model_url, env_url) if url and url.strip()]
    candidates.extend(MODEL_PINS)
    MODEL_CACHE_DIR.mkdir(parents=True, exist_ok=True, mode=0o700)
    attempted = set()
    for model in candidates:
        name = model["name"]
        if name in attempted:
            continue
        attempted.add(name)
        target = MODEL_CACHE_DIR / name
        try:
            prepare_cached_model(target, model)
            return str(target), model["byte_scale"]
        except (OSError, ValueError) as error:
            print(f"Warning: Could not prepare {name}: {error}", file=sys.stderr, flush=True)
    raise RuntimeError("Failed to prepare a LaMa model from all available sources")


def load_inference_dependencies():
    try:
        import numpy as np
        from PIL import Image
        import onnxruntime as ort
    except ImportError:
        interpreter = os.path.expanduser("~/.local/share/little-screen-clip/nobg-venv/bin/python")
        if os.path.exists(interpreter) and sys.executable != interpreter:
            os.execv(interpreter, [interpreter] + sys.argv)
        raise RuntimeError("LaMa requires onnxruntime, numpy and pillow") from None
    return np, Image, ort


def inpaint(
    image_path: str,
    mask_path: str,
    output_path: str,
    model_path: str | None = None,
    model_url: str | None = None,
    output_scale: str | None = None,
):
    t0 = time.time()
    np, Image, ort = load_inference_dependencies()
    model_file, byte_scale = ensure_model_path(model_path, model_url)
    if output_scale is not None:
        byte_scale = output_scale == "byte"

    # Available execution providers
    available_providers = ort.get_available_providers()
    providers = []
    if "CUDAExecutionProvider" in available_providers:
        providers.append("CUDAExecutionProvider")
    providers.append("CPUExecutionProvider")

    sys.stderr.write(f"Loading ONNX session ({providers[0]})...\n")
    sys.stderr.flush()

    sess_options = ort.SessionOptions()
    sess_options.graph_optimization_level = ort.GraphOptimizationLevel.ORT_ENABLE_ALL
    sess_options.intra_op_num_threads = min(8, max(1, os.cpu_count() or 4))
    session = ort.InferenceSession(model_file, sess_options=sess_options, providers=providers)

    # Load source image
    orig_pil = Image.open(image_path)
    orig_w, orig_h = orig_pil.size
    has_alpha = orig_pil.mode in ("RGBA", "LA") or ("transparency" in orig_pil.info)
    orig_rgba = orig_pil.convert("RGBA")
    orig_np = np.array(orig_rgba)

    rgb_np = orig_np[:, :, :3]
    alpha_np = orig_np[:, :, 3] if has_alpha else None

    # Load mask image (8-bit grayscale: >0 is inpaint, 0 is keep)
    mask_pil = Image.open(mask_path).convert("L")
    if mask_pil.size != (orig_w, orig_h):
        mask_pil = mask_pil.resize((orig_w, orig_h), Image.Resampling.NEAREST)
    mask_arr = np.array(mask_pil)

    inputs = session.get_inputs()
    model_h, model_w = (None, None)
    for model_input in inputs[:2]:
        if len(model_input.shape) != 4:
            raise ValueError("LaMa expects rank-four image and mask inputs")
        height, width = model_input.shape[2:]
        if isinstance(height, int) and height > 0:
            if model_h is not None and model_h != height:
                raise ValueError("LaMa image and mask heights disagree")
            model_h = height
        if isinstance(width, int) and width > 0:
            if model_w is not None and model_w != width:
                raise ValueError("LaMa image and mask widths disagree")
            model_w = width

    # Fixed dimensions are resized for inference. Dynamic dimensions keep
    # their original resolution and are padded for the Fourier convolutions.
    infer_w = model_w or orig_w
    infer_h = model_h or orig_h
    infer_size = (infer_w, infer_h)
    if infer_size != (orig_w, orig_h):
        infer_rgb = np.asarray(orig_rgba.convert("RGB").resize(infer_size, Image.Resampling.BICUBIC))
        infer_mask = np.asarray(mask_pil.resize(infer_size, Image.Resampling.NEAREST))
    else:
        infer_rgb = rgb_np
        infer_mask = mask_arr
    img_tensor = (infer_rgb.astype(np.float32) / 255.0).transpose((2, 0, 1))[np.newaxis, ...]
    mask_tensor = (infer_mask > 0).astype(np.float32)[np.newaxis, np.newaxis, ...]

    pad_h = 0 if model_h else (-infer_h % 8)
    pad_w = 0 if model_w else (-infer_w % 8)
    if pad_h or pad_w:
        padding = ((0, 0), (0, 0), (0, pad_h), (0, pad_w))
        img_tensor = np.pad(img_tensor, padding, mode="reflect")
        mask_tensor = np.pad(mask_tensor, padding, mode="reflect")

    feed_dict = {inputs[0].name: img_tensor, inputs[1].name: mask_tensor}

    sys.stderr.write(f"Running LaMa inpainting on {orig_w}x{orig_h} image...\n")
    sys.stderr.flush()
    run_t0 = time.time()
    outputs = session.run(None, feed_dict)
    run_t1 = time.time()
    sys.stderr.write(f"Inference complete in {run_t1 - run_t0:.2f}s\n")
    sys.stderr.flush()

    out_tensor = outputs[0]
    if out_tensor.shape != img_tensor.shape:
        raise ValueError(f"Unexpected LaMa output dimensions: {out_tensor.shape}")
    out_rgb = out_tensor[0, :, :infer_h, :infer_w].transpose((1, 2, 0))
    out_rgb = np.clip(out_rgb if byte_scale else out_rgb * 255.0, 0, 255).astype(np.uint8)
    if infer_size != (orig_w, orig_h):
        out_rgb = np.asarray(Image.fromarray(out_rgb).resize((orig_w, orig_h), Image.Resampling.BICUBIC))

    # Composite: keep unmasked pixels exactly as original to avoid any loss/drift
    mask_3d = mask_arr[:, :, np.newaxis] > 0
    final_rgb = np.where(mask_3d, out_rgb, rgb_np)

    if has_alpha and alpha_np is not None:
        final_rgba = np.dstack([final_rgb, alpha_np])
        res_pil = Image.fromarray(final_rgba, mode="RGBA")
    else:
        res_pil = Image.fromarray(final_rgb, mode="RGB")

    os.makedirs(os.path.dirname(os.path.abspath(output_path)), exist_ok=True)
    res_pil.save(output_path, format="PNG")
    sys.stderr.write(f"Result saved to {output_path} (total time {time.time() - t0:.2f}s)\n")
    sys.stderr.flush()


def main():
    parser = argparse.ArgumentParser(description="LaMa Image Inpainting Tool")
    parser.add_argument("pos_image", nargs="?", default=None, help="Input image file path")
    parser.add_argument("pos_mask", nargs="?", default=None, help="Input mask file path")
    parser.add_argument("pos_output", nargs="?", default=None, help="Output image file path")

    parser.add_argument("--image", "-i", default=None, help="Input image file path")
    parser.add_argument("--mask", "-m", default=None, help="Input mask file path")
    parser.add_argument("--output", "-o", default=None, help="Output image file path")
    parser.add_argument("--model", default=None, help="Path to custom ONNX model")
    parser.add_argument(
        "--model-url", default=None, help="Custom download URL for the LaMa ONNX model"
    )

    parser.add_argument("--model-output-scale", choices=("unit", "byte"), help="Output range of a custom model")

    args = parser.parse_args()

    image_path = args.image or args.pos_image
    mask_path = args.mask or args.pos_mask
    output_path = args.output or args.pos_output

    if not image_path or not mask_path or not output_path:
        parser.print_help(sys.stderr)
        sys.exit(1)

    if not os.path.exists(image_path):
        sys.stderr.write(f"ERROR: Image file not found: {image_path}\n")
        sys.exit(1)

    if not os.path.exists(mask_path):
        sys.stderr.write(f"ERROR: Mask file not found: {mask_path}\n")
        sys.exit(1)

    try:
        inpaint(image_path, mask_path, output_path, args.model, args.model_url, args.model_output_scale)
    except Exception as err:
        sys.stderr.write(f"ERROR: Inpainting failed: {err}\n")
        sys.exit(1)


if __name__ == "__main__":
    main()
