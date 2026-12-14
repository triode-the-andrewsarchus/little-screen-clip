#!/usr/bin/env python3
"""Translate stdin with a locally installed Argos pack, without network setup."""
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
        tokenizer = "bpe.model" if (folder / "bpe.model").is_file() else "sentencepiece.model"
        files = [folder / tokenizer, folder / "model/model.bin"]
        if (folder / "model").is_symlink() or not all(f.is_file() and not f.is_symlink() for f in files):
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


def tokenizer(folder):
    if (folder / "bpe.model").is_file():
        from sacremoses import MosesDetokenizer, MosesPunctNormalizer, MosesTokenizer
        from subword_nmt.apply_bpe import BPE

        meta = json.loads((folder / "metadata.json").read_text("utf-8"))
        normalizer = MosesPunctNormalizer(lang=meta["from_code"])
        words = MosesTokenizer(lang=meta["from_code"])
        join = MosesDetokenizer(lang=meta["to_code"])
        with (folder / "bpe.model").open(encoding="utf-8") as stream:
            bpe = BPE(stream)

        def encode(sentence):
            return bpe.segment_tokens(words.tokenize(normalizer.normalize(sentence)))

        def decode(pieces):
            return join.detokenize(" ".join(pieces).replace("@@ ", "").split())

        return encode, decode

    import sentencepiece

    sp = sentencepiece.SentencePieceProcessor(model_file=str(folder / "sentencepiece.model"))
    def decode(pieces):
        # Some Argos packs use distinct source and target vocabularies.
        return sp.decode(pieces).replace("▁", " ").strip()

    return lambda sentence: sp.encode(sentence, out_type=str), decode


def translate(folder, text):
    import ctranslate2

    model = ctranslate2.Translator(
        str(folder / "model"), device="cpu", inter_threads=1, intra_threads=2,
    )
    encode, decode = tokenizer(folder)
    result = []
    for line in text.split("\n"):
        if not line.strip():
            result.append("")
            continue
        sentences = re.split(r"(?<=[.!?؟۔।])\s+|(?<=[。！？])\s*(?=\S)", line.strip())
        batch = [encode(s) for s in sentences]
        if any(len(tokens) > 256 for tokens in batch):
            raise ValueError("Split long sentences into shorter lines before translating.")
        translations = model.translate_batch(
            batch, max_batch_size=8, beam_size=4, max_input_length=256,
            max_decoding_length=512, disable_unk=False,
        )
        result.append(" ".join(decode(t.hypotheses[0]) for t in translations))
    return "\n".join(result)


if __name__ == "__main__":
    if len(sys.argv) == 1:
        print(json.dumps([entry for _, entry in packs()]))
    else:
        folder = next((path for path, p in packs() if p["id"] == sys.argv[1]), None)
        if folder is None:
            sys.exit("Language pack unavailable. Refresh the pack list.")
        try:
            text = sys.stdin.read(8193)
            if len(text) > 8192:
                raise ValueError("Use up to 8,192 characters per translation.")
            print(json.dumps(translate(folder, text)))
        except Exception as exc:
            sys.exit(str(exc))
