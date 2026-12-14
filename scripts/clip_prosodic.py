#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
# See vendor/ditaa/licenses/GPL-3.0.txt for the license text.
"""Standalone local scansion filter. Read plain verse on stdin, emit JSON lines as an array."""
import contextlib
import json
import os
import sys
import tempfile


def scan(verse, language):
    import prosodic
    import nltk

    try:
        nltk.data.find("tokenizers/punkt_tab/english/")
    except LookupError as error:
        raise ValueError("Install the NLTK punkt_tab dataset before scanning.") from error

    text = prosodic.Text(txt=verse, lang=language)
    if any(len(line.syllables) > 22 for line in text.lines):
        raise ValueError("Split the verse into lines of 22 syllables or fewer.")
    text.parse(num_proc=1, progress=False)
    rows = []
    for line in text.lines:
        parsed = line.best_parse
        if not parsed:
            raise ValueError("Could not parse a line. Try a shorter passage.")
        rows.append({
            "line": line.txt.strip(),
            "scan": parsed.txt,
            # A metrical position can contain several syllables. Follow each slot
            # back to its position rather than zipping two compact strings.
            "syllables": [
                {
                    "text": slot.unit.txt,
                    "word": slot.unit.word_num,
                    "ipa": slot.unit.ipa or "",
                    "strong": slot.parent.meter_val == "s",
                    "stressed": bool(slot.unit.is_stressed),
                }
                for slot in parsed.slots
            ],
            "foot": parsed.foot_type or "unclassified",
            "score": float(parsed.score),
        })
    if not rows:
        raise ValueError("No verse to scan.")
    return rows


def offline(event, _args):
    if event in {"socket.connect", "socket.getaddrinfo"}:
        raise RuntimeError("Network access is disabled in the scansion worker.")


if __name__ == "__main__":
    sys.addaudithook(offline)
    lines = [s.strip() for s in sys.stdin.read(8193).splitlines() if s.strip()]
    if not 1 <= len(lines) <= 32 or max(map(len, lines)) > 160:
        sys.exit("Enter 1–32 lines with at most 160 characters each.")
    try:
        with tempfile.TemporaryDirectory() as folder, contextlib.redirect_stdout(sys.stderr):
            os.environ.setdefault("NLTK_DATA", os.path.expanduser("~/nltk_data"))
            os.environ.update(HOME=folder, XDG_CACHE_HOME=folder, XDG_DATA_HOME=folder)
            data = scan("\n".join(lines), sys.argv[1])
        print(json.dumps(data))
    except Exception as exc:
        sys.exit(str(exc))
