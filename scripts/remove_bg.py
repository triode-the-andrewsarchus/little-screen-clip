#!/usr/bin/env python3
"""
AI Background Removal Worker for little-screen-clip using feyninc/nobg (FeyNoBg).

Usage:
    python3 remove_bg.py <input_path> <output_path>
    python3 remove_bg.py - -    (reads PNG from stdin, writes PNG to stdout)
"""

import argparse
import io
import os
import sys
import time

from image_worker_input import load_image, pinned_revision, use_worker_environment

FEYNOBG = "feyninc/FeyNobg"
MULTIMATTE = "feyninc/multimatte"
CLIP_TOKENIZER = "openai/clip-vit-large-patch14"
CLIP_TOKENIZER_REVISION = "32bd64288804d66eefd0ccbe215aa642df71cc41"
REVISIONS = {
    FEYNOBG: "c1fd67fbefe3efeb78fe2a003270fb5350a0bb1c",
    MULTIMATTE: "748169829565838e710d21d136364ec94dd2094f",
}


def main():
    parser = argparse.ArgumentParser(description="AI Background Removal & MultiMatte Segmentation")
    parser.add_argument("input", help="Path to input image, or '-' for stdin")
    parser.add_argument("output", help="Path to output image, or '-' for stdout")
    parser.add_argument("--prompt", "-p", default=None, help="Text concept prompt for MultiMatte segmentation (e.g. 'person', 'car', 'flower')")
    parser.add_argument("--model", "-m", default=None, help="Specific model checkpoint (defaults to feyninc/multimatte if prompt given, else feyninc/FeyNobg)")

    parser.add_argument("--revision", help="Hugging Face revision for the selected model")
    args = parser.parse_args()
    use_worker_environment("nobg", "torch", "PIL", "transformers")

    input_arg = args.input
    output_arg = args.output
    prompt = args.prompt.strip() if args.prompt and args.prompt.strip() else None

    t_start = time.perf_counter()
    image = load_image(input_arg)
    import torch
    from PIL import Image
    from nobg import AutoModel, BiRefNet, Sam3

    orig_w, orig_h = image.size

    # 2. Load model (cached locally via HF)
    t_load_start = time.perf_counter()
    use_cuda = torch.cuda.is_available()
    device = "cuda" if use_cuda else "cpu"

    # Suppress verbose HF hub warnings
    os.environ.setdefault("HF_HUB_DISABLE_SYMLINKS_WARNING", "1")

    model_name = args.model or (MULTIMATTE if prompt else FEYNOBG)
    revision = pinned_revision(model_name, args.revision or REVISIONS.get(model_name))
    model_type = {FEYNOBG: BiRefNet, MULTIMATTE: Sam3}.get(model_name, AutoModel)
    model = model_type.from_pretrained(model_name, revision=revision)
    process_options = {}
    if model_name == MULTIMATTE:
        from transformers import AutoTokenizer

        try:
            tokenizer = AutoTokenizer.from_pretrained(model_name, revision=revision)
        except (OSError, ValueError):
            # Match Sam3's CLIP fallback when only the model weights are cached.
            tokenizer = AutoTokenizer.from_pretrained(CLIP_TOKENIZER, revision=CLIP_TOKENIZER_REVISION)
        process_options["tokenizer"] = tokenizer
    if use_cuda:
        model = model.to(device)
    model.eval()

    t_load = time.perf_counter() - t_load_start

    # 3. Process image with FeyNoBg or MultiMatte
    t_infer_start = time.perf_counter()
    with torch.inference_mode():
        if prompt:
            cutout = model.process(image, prompt=prompt, return_type="cutout", **process_options)
        else:
            cutout = model.process(image, **process_options)
        if use_cuda:
            torch.cuda.synchronize()

    t_infer = time.perf_counter() - t_infer_start
    t_total = time.perf_counter() - t_start

    if isinstance(cutout, list):
        cutout = cutout[0]

    # Ensure cutout matches original resolution
    if cutout.size != (orig_w, orig_h):
        cutout = cutout.resize((orig_w, orig_h), Image.Resampling.LANCZOS)

    # 4. Save output
    if output_arg == "-":
        out_buf = io.BytesIO()
        cutout.save(out_buf, format="PNG")
        sys.stdout.buffer.write(out_buf.getvalue())
        sys.stdout.buffer.flush()
    else:
        out_dir = os.path.dirname(os.path.abspath(output_arg))
        if out_dir:
            os.makedirs(out_dir, exist_ok=True)
        cutout.save(output_arg, format="PNG")

    tag = f"multimatte('{prompt}')" if prompt else "nobg"
    sys.stderr.write(
        f"[{tag}] Success: {orig_w}x{orig_h} on {device.upper()} (Load: {t_load*1000:.0f}ms, Infer: {t_infer*1000:.0f}ms, Total: {t_total*1000:.0f}ms)\n"
    )


if __name__ == "__main__":
    main()
