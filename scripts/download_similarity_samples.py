#!/usr/bin/env python3
"""
Downloads a diverse 1,000-image ImageNet sample dataset for photo similarity
and multimodal clustering tests.

Usage:
    python3 scripts/download_similarity_samples.py [--output <path>]

Default output directory:
    ~/Pictures/similarity-samples
"""

import argparse
import hashlib
import os
import shutil
import tempfile
import time
import urllib.request
import zipfile

SAMPLE_DATASET_URL = (
    "https://codeload.github.com/EliSchwartz/imagenet-sample-images/zip/bc69043e2862758a1906c6a24a792bb28c6bb2ff"
)

SAMPLE_DATASET_BYTES = 109_070_656
SAMPLE_DATASET_SHA256 = "8f530407f304b02d355638bd10c6a03eeea591c21f68f6390bad119ec6f969c6"
DOWNLOAD_TIMEOUT_SECONDS = 120


def download_archive(output):
    checksum = hashlib.sha256()
    size = 0
    deadline = time.monotonic() + DOWNLOAD_TIMEOUT_SECONDS
    with urllib.request.urlopen(SAMPLE_DATASET_URL, timeout=15) as response:
        declared = response.headers.get("Content-Length")
        if declared is not None and int(declared) != SAMPLE_DATASET_BYTES:
            raise ValueError("Sample archive response has an unexpected size")
        while True:
            block = response.read1(256 * 1024)
            if time.monotonic() >= deadline:
                raise TimeoutError("Sample archive download timed out")
            if not block:
                break
            size += len(block)
            if size > SAMPLE_DATASET_BYTES:
                raise ValueError("Sample archive exceeds its pinned download size")
            output.write(block)
            checksum.update(block)
    if size != SAMPLE_DATASET_BYTES or checksum.hexdigest() != SAMPLE_DATASET_SHA256:
        raise ValueError("Sample archive size or SHA-256 checksum mismatch")


def download_similarity_samples(output_dir: str):
    output_path = os.path.expanduser(output_dir)
    os.makedirs(output_path, exist_ok=True)

    print("Downloading ImageNet sample images to a temporary archive...")
    with tempfile.TemporaryFile(suffix=".zip") as archive:
        download_archive(archive)
        archive.seek(0)
        print(f"Extracting images into {output_path}...")

        with zipfile.ZipFile(archive, "r") as zf:
            extracted = 0
            for member in zf.infolist():
                if member.filename.lower().endswith((".jpeg", ".jpg")):
                    filename = os.path.basename(member.filename)
                    if filename:
                        target = os.path.join(output_path, filename)
                        with zf.open(member) as source, open(target, "wb") as dest:
                            shutil.copyfileobj(source, dest)
                        extracted += 1

    print(f"Successfully extracted {extracted} sample images into {output_path}.")


def main():
    parser = argparse.ArgumentParser(
        description="Download sample image dataset for similarity clustering."
    )
    default_dir = os.environ.get(
        "SIMILARITY_SAMPLES_DIR",
        os.path.join(os.path.expanduser("~"), "Pictures", "similarity-samples"),
    )
    parser.add_argument(
        "--output",
        "-o",
        default=default_dir,
        help=f"Target output directory (default: {default_dir})",
    )
    args = parser.parse_args()

    download_similarity_samples(args.output)


if __name__ == "__main__":
    main()
