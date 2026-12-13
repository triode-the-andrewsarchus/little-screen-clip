"""Extract offline single-character search terms from CLDR English annotations."""
from pathlib import Path
import sys
import xml.etree.ElementTree as ET

output = Path(__file__).resolve().parents[1] / "crates/clip-workbench/assets/glyphs/keywords.tsv"

if __name__ == "__main__":
    terms = {}
    for entry in ET.parse(sys.argv[1]).iter("annotation"):
        char = entry.attrib["cp"]
        if len(char) == 1 and entry.text:
            words = entry.text.upper().replace("|", " ").split()
            terms.setdefault(char, set()).update(words)
    with output.open("w", encoding="utf-8") as out:
        for char, words in sorted(terms.items()):
            print(char, " ".join(sorted(words)), sep="\t", file=out)
