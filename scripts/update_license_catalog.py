"""Build the offline license index from a local github/choosealicense.com checkout.

Requires PyYAML for this maintenance step only. Include the official text
for offline comparisons. See clip-file-formats/src/license/NOTICE.
"""
from hashlib import sha256
import json
from pathlib import Path
import sys

import yaml


def fingerprint(text):
    return sha256(" ".join(text.lower().split()).encode()).hexdigest()


def build(checkout):
    groups = yaml.safe_load((checkout / "_data/rules.yml").read_text())
    rules = {name: {r["tag"]: r["label"] for r in values} for name, values in groups.items()}
    entries = []
    for path in sorted((checkout / "_licenses").glob("*.txt")):
        _, front, text = path.read_text().split("---", 2)
        meta = yaml.safe_load(front)
        lines = [s.strip() for s in text.splitlines() if s.strip()]
        variant = {}
        for i, line in enumerate(lines[:2]):
            if "[year]" in line:
                variant = dict(heading=" ".join(lines[:i]).lower(),
                               body=fingerprint(" ".join(lines[i + 1:])))
        entries.append(dict(
            title=meta["title"], id=meta["spdx-id"], slug=path.stem,
            text=text.lstrip("\n"), digest=fingerprint(text.lstrip().lstrip("#")), **variant,
            **{group: [rules[group][key] for key in meta.get(group) or []] for group in rules},
        ))
    if not entries or len({entry["digest"] for entry in entries}) != len(entries):
        raise ValueError("Expected distinct license templates")
    return "[\n" + ",\n".join(json.dumps(row, ensure_ascii=False) for row in entries) + "\n]\n"


if __name__ == "__main__":
    root = Path(__file__).resolve().parents[1]
    (root / "crates/clip-file-formats/src/license/catalog.json").write_text(build(Path(sys.argv[1])))
