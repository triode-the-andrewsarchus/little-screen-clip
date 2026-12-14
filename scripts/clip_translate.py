#!/usr/bin/env python3
"""Translate stdin with a locally installed SentencePiece Argos pack, without network setup."""
import json
import re
import sys
from pathlib import Path

ROOT = Path.home() / ".local/share/little-screen-clip/translate/models"


def packs():
    for meta in sorted(ROOT.glob("*/metadata.json")):
        if meta.is_symlink() or meta.parent.is_symlink():
            continue
        folder = meta.parent
        files = [folder / "sentencepiece.model", folder / "model/model.bin"]
        if not all(f.is_file() and not f.is_symlink() for f in files):
            continue
        try:
            entry = json.loads(meta.read_text("utf-8"))
            yield folder, {
                "id": folder.name,
                "source": entry["from_name"],
                "target": entry["to_name"],
                "size": sum(f.stat().st_size for f in files),
            }
        except (OSError, ValueError, TypeError, KeyError):
            continue


def translate(folder, text):
    import ctranslate2
    import sentencepiece

    model = ctranslate2.Translator(
        str(folder / "model"), device="cpu", inter_threads=1, intra_threads=2,
    )
    sp = sentencepiece.SentencePieceProcessor(model_file=str(folder / "sentencepiece.model"))
    result = []
    for line in text.split("\n"):
        if not line.strip():
            result.append("")
            continue
        sentences = re.split(r"(?<=[.!?])\s+", line.strip())
        batch = sp.encode(sentences, out_type=str)
        if any(len(tokens) > 256 for tokens in batch):
            raise ValueError("Split long sentences into shorter lines before translating.")
        translations = model.translate_batch(
            batch, max_batch_size=8, beam_size=4, max_input_length=256,
            max_decoding_length=512, disable_unk=False,
        )
        result.append(" ".join(sp.decode(t.hypotheses[0]) for t in translations))
    return "\n".join(result)


if __name__ == "__main__":
    if len(sys.argv) == 1:
        print(json.dumps([entry for _, entry in packs()]))
    else:
        folder = next((path for path, p in packs() if p["id"] == sys.argv[1]), None)
        if folder is None:
            sys.exit("Language pack unavailable. Refresh the pack list.")
        try:
            print(json.dumps(translate(folder, sys.stdin.read(8192))))
        except Exception as exc:
            sys.exit(str(exc))
