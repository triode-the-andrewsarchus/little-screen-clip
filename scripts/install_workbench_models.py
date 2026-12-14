#!/usr/bin/env python3
"""Install verified CPU translation pairs or IC-Light weights without touching app config."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import tempfile
import urllib.request
import zipfile

HOME = Path.home() / ".local/share/little-screen-clip"
FILES = {"metadata.json", "README.md", "sentencepiece.model", "bpe.model", "model/model.bin",
         "model/shared_vocabulary.txt", "model/shared_vocabulary.json", "model/config.json"}


def verify(path, item):
    with path.open("rb") as data:
        if hashlib.file_digest(data, "sha256").hexdigest() != item["sha256"]:
            raise ValueError(f"Checksum mismatch for {item['url']}")


def download(item, path):
    print("Downloading", item["url"], flush=True)
    remaining = item.get("size", 400_000_000)
    with urllib.request.urlopen(item["url"], timeout=90) as response, path.open("xb") as out:
        while block := response.read(1024 * 1024):
            remaining -= len(block)
            if remaining < 0:
                raise ValueError("Download exceeded the expected size")
            out.write(block)
    verify(path, item)


def extract(archive, folder, pair):
    with zipfile.ZipFile(archive) as pack:
        meta, = [n for n in pack.namelist() if n.endswith("/metadata.json")]
        prefix = meta.removesuffix("metadata.json")
        entries = {name: pack.getinfo(prefix + name) for name in FILES
                   if prefix + name in pack.namelist()}
        if sum(v.file_size for v in entries.values()) > 512 * 1024**2:
            raise ValueError("Oversized model")
        info = json.loads(pack.read(meta))
        if pair != info["from_code"] + "_" + info["to_code"]:
            raise ValueError("Wrong language pair")
        if "model/model.bin" not in entries or not {"bpe.model", "sentencepiece.model"} & entries.keys():
            raise ValueError("No compatible translator or tokenizer")
        (folder / "model").mkdir(parents=True)
        for name, entry in entries.items():
            with pack.open(entry) as src, (folder / name).open("xb") as dst:
                shutil.copyfileobj(src, dst, 1024 * 1024)


def install_pair(root, pair, item, archives):
    dest = root / pair
    if dest.exists():
        print("Keeping existing", dest)
        return
    with tempfile.TemporaryDirectory(dir=root) as work:
        folder = Path(work)
        if archives:
            archive = archives / (pair + ".zip")
            verify(archive, item)
        else:
            archive = folder / "pack.zip"
            download(item, archive)
        extract(archive, folder / "pack", pair)
        (folder / "pack").rename(dest)
        print("Installed", dest, flush=True)


def install_weight(dest, item):
    if dest.exists():
        verify(dest, item)
        print("Verified", dest)
        return
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as work:
        path = Path(work) / "weight"
        download(item, path)
        dest.hardlink_to(path)
        print("Installed", dest, flush=True)


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("tool", choices=["translate", "relight"])
    cli.add_argument("--languages", nargs="+", help="Install both English directions for these codes")
    cli.add_argument("--archives", type=Path, help="Use local translation archives named en_es.zip, etc.")
    args = cli.parse_args()
    translating = args.tool == "translate"
    if not translating and (args.languages or args.archives):
        cli.error("Languages and archives are for translate only")
    manifest = "translation_packs.json" if translating else "relight_models.json"
    items = json.loads(Path(__file__).with_name(manifest).read_text())
    root = HOME / args.tool / "models"
    root.mkdir(parents=True, exist_ok=True)
    if args.languages:
        allowed = {k[3:] for k in items if k.startswith("en_")}
        if not set(args.languages) <= allowed:
            cli.error("Available languages: " + ", ".join(sorted(allowed)))
    for name, item in items.items():
        if translating:
            if not args.languages or set(name.split("_")).intersection(args.languages):
                install_pair(root, name, item, args.archives)
        else:
            install_weight(root / name, item)


if __name__ == "__main__":
    main()
