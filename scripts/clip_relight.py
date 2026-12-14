#!/usr/bin/env python3
"""Local IC-Light FC inference. Read one PNG from stdin, return one PNG on stdout."""
import argparse
import os
from pathlib import Path
import sys

# Never fetch a missing checkpoint or send the prompt or photo to a service.
os.environ.update(HF_HUB_OFFLINE="1", HF_HUB_DISABLE_TELEMETRY="1", TRANSFORMERS_OFFLINE="1",
                  TOKENIZERS_PARALLELISM="false", DIFFUSERS_VERBOSITY="error")
ROOT = Path(os.environ.get("LITTLE_CLIP_RELIGHT_MODELS",
                           Path.home() / ".local/share/little-screen-clip/relight/models"))
FC = ROOT / "iclight_sd15_fc.safetensors"
NEGATIVE = "blurry, low detail, distorted, deformed, illustration, painting, text, watermark"


def encode_text(prompt):
    from transformers import CLIPTextModel, CLIPTokenizer

    tokenizer = CLIPTokenizer.from_pretrained(ROOT / "tokenizer", local_files_only=True)
    encoder = CLIPTextModel.from_pretrained(
        ROOT / "text_encoder", local_files_only=True, use_safetensors=True,
        dtype=torch.float16,
    ).eval().to("cuda")
    ids = tokenizer([NEGATIVE, prompt], padding="max_length", max_length=77,
                    truncation=True, return_tensors="pt").input_ids
    return encoder(ids.to("cuda")).last_hidden_state


def conditioned_unet():
    from diffusers import UNet2DConditionModel
    from safetensors import safe_open

    net = UNet2DConditionModel.from_pretrained(
        ROOT / "unet", local_files_only=True, use_safetensors=True, torch_dtype=torch.float16,
    ).eval()
    # The FC offset has four extra channels for the encoded photograph. Their
    # base weights are zero. The first four channels are the noisy latent.
    conv = net.conv_in
    conv.weight = torch.nn.Parameter(torch.nn.functional.pad(conv.weight, (0, 0, 0, 0, 0, 4)))
    conv.in_channels = 8
    with safe_open(FC, framework="pt", device="cpu") as offsets:
        params = net.state_dict()
        if set(offsets.keys()) != set(params):
            raise ValueError("IC-Light weights do not match the base UNet")
        for key, tensor in params.items():
            delta = offsets.get_tensor(key)
            if tensor.shape != delta.shape:
                raise ValueError(f"Incompatible IC-Light tensor {key}")
            tensor.add_(delta)
    return net.to("cuda")


def conditions(image, direction, vae):
    import numpy as np

    width, height = image.size
    # Keep the original aspect ratio. Only the padded margins are discarded.
    w, h = (max(256, (n + 63) // 64 * 64) for n in (width, height))
    x, y = (w - width) // 2, (h - height) // 2
    pixels = np.pad(np.asarray(image, dtype=np.float32) / 127.5 - 1.,
                    ((y, h - height - y), (x, w - width - x), (0, 0)), mode="edge")
    if direction == "prompt":
        guide = pixels
    else:
        horizontal = direction in ("left", "right")
        ramp = np.linspace(1., -1., w if horizontal else h, dtype=np.float32)
        if direction in ("right", "below"):
            ramp = -ramp
        ramp = ramp[None, :, None] if horizontal else ramp[:, None, None]
        guide = (0.35 * pixels + 0.65 * ramp).clip(-1, 1)
    batch = torch.from_numpy(np.stack([pixels, guide])).permute(0, 3, 1, 2)
    latents = vae.encode(batch.to("cuda", vae.dtype)).latent_dist.mode()
    source, initial = (latents * vae.config.scaling_factor).half().chunk(2)
    return source, initial, (x, y, x + width, y + height)


def denoise(source, initial, embedding, steps, seed):
    from diffusers import DPMSolverMultistepScheduler

    net = conditioned_unet()
    schedule = DPMSolverMultistepScheduler(
        num_train_timesteps=1000, beta_start=0.00085, beta_end=0.012,
        algorithm_type="sde-dpmsolver++", use_karras_sigmas=True, steps_offset=1,
    )
    total = round(steps / 0.90)
    schedule.set_timesteps(total, device="cuda")
    schedule.set_begin_index(total - steps)
    times = schedule.timesteps[-steps:]
    rng = torch.Generator(device="cuda").manual_seed(seed)
    noise = torch.randn(initial.shape, generator=rng, dtype=initial.dtype, device="cuda")
    latent = schedule.add_noise(initial, noise, times[:1])
    for time in times:
        inputs = torch.cat([schedule.scale_model_input(latent, time), source], dim=1)
        uncond, cond = net(inputs.repeat(2, 1, 1, 1), time, encoder_hidden_states=embedding).sample.chunk(2)
        prediction = uncond + 2.0 * (cond - uncond)
        latent = schedule.step(prediction, time, latent, generator=rng).prev_sample
    return latent


def render(photo, args):
    from diffusers import AutoencoderKL
    from PIL import Image

    device_type = torch.bfloat16 if torch.cuda.is_bf16_supported() else torch.float32
    vae = AutoencoderKL.from_pretrained(
        ROOT / "vae", local_files_only=True, use_safetensors=True, torch_dtype=device_type,
    ).eval().to("cuda")
    vae.enable_slicing()
    direction = "" if args.direction == "prompt" else f", key light from {args.direction}"
    embedding = encode_text(args.prompt + direction + ", photograph, fine details, natural texture")
    source, guide, crop = conditions(photo, args.direction, vae)
    latent = denoise(source, guide, embedding, args.steps, args.seed)
    output = vae.decode(latent.to(vae.dtype) / vae.config.scaling_factor).sample[0]
    if not torch.isfinite(output).all():
        raise ValueError("IC-Light returned invalid pixels")
    pixels = (output.float().permute(1, 2, 0) * 127.5 + 127.5).round().clamp(0, 255)
    return Image.fromarray(pixels.byte().cpu().numpy()).crop(crop)


def main():
    global torch
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--direction", choices=["prompt", "left", "right", "above", "below"], required=True)
    cli.add_argument("--seed", type=int, required=True)
    cli.add_argument("--steps", type=int, choices=range(6, 41), required=True)
    args = cli.parse_args()
    if not FC.is_file():
        raise ValueError("Missing IC-Light weights. Run scripts/install_workbench_models.py relight.")
    # The text line and PNG arrive over a private pipe, never in the process list.
    args.prompt = sys.stdin.buffer.readline(2049).decode("utf-8").strip()
    if not args.prompt or len(args.prompt) > 400:
        raise ValueError("Describe the lighting in 1 to 400 characters")
    from PIL import Image
    import io
    data = sys.stdin.buffer.read(5 * 1024 * 1024)
    with Image.open(io.BytesIO(data), formats=("PNG",)) as image:
        if max(image.size) > 1024:
            raise ValueError("Expected a preview of at most 1024 pixels per side")
        rgba = image.convert("RGBA")
    photo = Image.new("RGB", rgba.size, (127, 127, 127))
    photo.paste(rgba, mask=rgba.getchannel("A"))
    import torch
    if not torch.cuda.is_available():
        raise ValueError("IC-Light requires a CUDA-capable PyTorch environment")
    torch.set_num_threads(4)
    with torch.inference_mode():
        result = render(photo, args)
        result.save(sys.stdout.buffer, "PNG")


if __name__ == "__main__":
    try:
        main()
    except Exception as exc:
        print(f"{type(exc).__name__}: {exc}", file=sys.stderr)
        sys.exit(1)
