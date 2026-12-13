#!/usr/bin/env python3
"""
AI Depth Estimation Worker for little-screen-clip.
Extracts high-resolution depth maps from images using Depth Anything V3 Small via ONNX Runtime.

Writes a grayscale PNG. Run python3 depth_estimation.py --help for options.
"""

import argparse
import io
import os
from pathlib import Path
import sys
import time

from image_worker_input import load_image, pinned_revision, use_worker_environment

MODEL = "zerochocobo/DepthAnything3_ONNX"
MODEL_REVISION = "1b9497b3fe0ef102692dbcaa5e0ce5639c861b41"
MODEL_FILE = "da3_small.onnx"


def predict_v3(image, revision):
    import numpy as np
    import onnxruntime as ort
    from PIL import Image

    cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")
    model = cache / "little-screen-clip/models" / MODEL_FILE
    if revision or not model.is_file() or model.stat().st_size != 100_704_575:
        from huggingface_hub import hf_hub_download

        model = hf_hub_download(MODEL, MODEL_FILE, revision=pinned_revision(MODEL, revision or MODEL_REVISION))

    # Match the native worker: edge-pad RGB bytes and normalize only the unpadded distances.
    scale = 518 / max(image.size)
    width, height = (max(1, int(n * scale + 0.5)) for n in image.size)
    x, y = (518 - width) // 2, (518 - height) // 2
    rgb = np.asarray(image.resize((width, height), Image.Resampling.BICUBIC))
    padding = ((y, 518 - height - y), (x, 518 - width - x), (0, 0))
    batch = np.pad(rgb, padding, mode="edge")[None]
    session = ort.InferenceSession(str(model), providers=["CPUExecutionProvider"])
    result = session.run(["depth"], {"image": batch})[0]
    if result.shape != (1, 518, 518) or not np.isfinite(result).all():
        raise ValueError("Invalid depth prediction")
    field = result[0, y:y + height, x:x + width]
    near_white = (field.max() - field) / max(float(np.ptp(field)), 1e-6)
    return Image.fromarray((near_white * 255 + 0.5).astype(np.uint8))


def predict_custom(image, model, revision):
    from transformers import pipeline
    import torch

    pipe = pipeline("depth-estimation", model=model, revision=pinned_revision(model, revision),
                    device="cuda" if torch.cuda.is_available() else "cpu")
    return pipe(image)["depth"]


def main():
    parser = argparse.ArgumentParser(description="Estimate depth map from an input image.")
    parser.add_argument("input", help="Path to input image, or '-' for stdin")
    parser.add_argument("output", help="Path to output image, or '-' for stdout")
    parser.add_argument("--invert", action="store_true", help="Invert depth values (near becomes dark, far becomes light)")
    parser.add_argument("--model", default=MODEL, help="Hugging Face depth model")

    parser.add_argument("--revision", help="Hugging Face revision for the selected model")
    args = parser.parse_args()
    packages = ("onnxruntime", "numpy") if args.model == MODEL else ("transformers", "torch")
    use_worker_environment(*packages, "PIL")
    from PIL import Image, ImageOps

    t_start = time.perf_counter()
    image = load_image(args.input)
    orig_w, orig_h = image.size
    if args.model == MODEL:
        depth_img = predict_v3(image, args.revision)
    else:
        depth_img = predict_custom(image, args.model, args.revision)

    # Invert if requested
    if args.invert:
        depth_img = ImageOps.invert(depth_img)

    # Resize back to exact original resolution
    if depth_img.size != (orig_w, orig_h):
        depth_img = depth_img.resize((orig_w, orig_h), Image.Resampling.BILINEAR)

    # 4. Save output as grayscale PNG
    if args.output == "-":
        out_buf = io.BytesIO()
        depth_img.save(out_buf, format="PNG")
        sys.stdout.buffer.write(out_buf.getvalue())
        sys.stdout.buffer.flush()
    else:
        out_dir = os.path.dirname(os.path.abspath(args.output))
        if out_dir:
            os.makedirs(out_dir, exist_ok=True)
        depth_img.save(args.output, format="PNG")

    t_total = time.perf_counter() - t_start
    print(f"[depth] {args.model}: {orig_w}x{orig_h} in {t_total:.2f}s", file=sys.stderr)


if __name__ == "__main__":
    main()
