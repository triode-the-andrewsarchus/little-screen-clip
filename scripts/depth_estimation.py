#!/usr/bin/env python3
"""
AI Depth Estimation Worker for little-screen-clip.
Extracts high-resolution depth maps from images using Depth-Anything / MiDaS via transformers.

Writes a grayscale PNG. Run python3 depth_estimation.py --help for options.
"""

import argparse
import io
import os
import sys
import time

from image_worker_input import load_image, pinned_revision, use_worker_environment

MODEL = "depth-anything/Depth-Anything-V2-Small-hf"
MODEL_REVISION = "5426e4f0f36572d16453bbda7a8389317b1bef99"


def main():
    parser = argparse.ArgumentParser(description="Estimate depth map from an input image.")
    parser.add_argument("input", help="Path to input image, or '-' for stdin")
    parser.add_argument("output", help="Path to output image, or '-' for stdout")
    parser.add_argument("--invert", action="store_true", help="Invert depth values (near becomes dark, far becomes light)")
    parser.add_argument("--model", default=MODEL, help="Hugging Face depth model")

    parser.add_argument("--revision", help="Hugging Face revision for the selected model")
    args = parser.parse_args()
    use_worker_environment("transformers", "torch", "PIL")

    t_start = time.perf_counter()

    image = load_image(args.input)
    import torch
    from PIL import Image, ImageOps
    from transformers import pipeline

    orig_w, orig_h = image.size

    # 2. Setup model & device
    use_cuda = torch.cuda.is_available()
    device = "cuda" if use_cuda else "cpu"

    os.environ.setdefault("HF_HUB_DISABLE_SYMLINKS_WARNING", "1")

    t_load_start = time.perf_counter()
    revision = pinned_revision(args.model, args.revision or (MODEL_REVISION if args.model == MODEL else None))
    pipe = pipeline(
        task="depth-estimation",
        model=args.model,
        revision=revision,
        device=device,
    )
    t_load = time.perf_counter() - t_load_start

    # 3. Perform depth inference
    t_infer_start = time.perf_counter()
    result = pipe(image)
    if use_cuda:
        torch.cuda.synchronize()
    t_infer = time.perf_counter() - t_infer_start

    depth_img = result["depth"]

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
    sys.stderr.write(
        f"[depth] Success: {orig_w}x{orig_h} on {device.upper()} (Load: {t_load*1000:.0f}ms, Infer: {t_infer*1000:.0f}ms, Total: {t_total*1000:.0f}ms)\n"
    )


if __name__ == "__main__":
    main()
