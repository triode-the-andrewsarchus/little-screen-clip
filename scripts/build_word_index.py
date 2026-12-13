"""Pack the standalone WordNet and CMUdict fallback. No good-dict data is shipped."""
from pathlib import Path
import re
import sqlite3
import subprocess
import sys
import tempfile

ASSETS = Path(__file__).resolve().parents[1] / "crates/clip-workbench/assets/words"
PHONES = dict(zip(
    "AA AE AH AO AW AY B CH D DH EH ER EY F G HH IH IY JH K L M N NG OW OY P R S SH T TH UH UW V W Y Z ZH".split(),
    "ɑ æ ʌ ɔ aʊ aɪ b ʧ d ð ɛ ɝ eɪ f ɡ h ɪ iː ʤ k l m n ŋ oʊ ɔɪ p r s ʃ t θ ʊ uː v w j z ʒ".split(),
    strict=True,
))


def sounds(source):
    seen = set()
    for line in source.read_text().splitlines():
        label, *phones = line.partition("#")[0].split()
        word = label.partition("(")[0]
        if word in seen or not word[0].isalpha():
            continue
        syllables = [i for i, p in enumerate(phones) if p[-1].isdigit()]
        if not syllables:
            continue
        root = next((i for i in reversed(syllables) if phones[i][-1] != "0"), syllables[-1])
        ipa = [{"AH0": "ə", "ER0": "ɚ"}.get(p, PHONES[p.rstrip("012")]) for p in phones]
        seen.add(word)
        yield word, "".join(ipa[root:]), ipa[root], "".join(ipa[root+1:]), len(syllables), "".join(ipa)


def wordnet(db, directory, part):
    records = {}
    for line in (directory / ("data." + part)).read_text().splitlines():
        if line.startswith(" "):
            continue
        header, gloss = line.split(" | ", 1)
        fields = header.split()
        end = 4 + 2 * int(fields[3], 16)
        words = [re.sub(r"\((?:a|p|ip)\)$", "", w).replace("_", " ") for w in fields[4:end:2]]
        pointers = [fields[i:i+4] for i in range(end+1, end+1+4*int(fields[end]), 4)]
        records[fields[0]] = (words, gloss.strip(), pointers)

    ids = {}
    for offset, (words, gloss, pointers) in records.items():
        similar, opposite = [], []
        for kind, target, _, pair in pointers:
            if kind == "&":
                similar.extend(records[target][0])
            if kind == "!":
                dest = records[target][0]
                opposite.append(dest[max(0, int(pair[2:], 16)-1)])
        ids[offset] = db.execute("INSERT INTO meanings VALUES (NULL,?,?,?,?,?)",
            (part, gloss, "|".join(words), "|".join(similar), "|".join(opposite))).lastrowid
    # index.* is ordered by sense frequency, unlike the raw data files.
    for line in (directory / ("index." + part)).read_text().splitlines():
        if line.startswith(" "):
            continue
        fields = line.split()
        word = fields[0].replace("_", " ")
        db.executemany("INSERT INTO lemmas VALUES (?,?)",
                       [(word, ids[key]) for key in fields[-int(fields[2]):]])


def build(wordnet_dir, cmudict):
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "words.db"
        db = sqlite3.connect(path)
        db.executescript("""
            CREATE TABLE meanings(id INTEGER PRIMARY KEY, pos TEXT, gloss TEXT, synonyms TEXT, similar TEXT, opposites TEXT);
            CREATE TABLE lemmas(word TEXT, sense INTEGER);
            CREATE TABLE word_rimes(word TEXT PRIMARY KEY, rime TEXT, nucleus TEXT, coda TEXT, num_sylls INTEGER, ipa TEXT) WITHOUT ROWID;
        """)
        for part in ["noun", "verb", "adj", "adv"]:
            wordnet(db, wordnet_dir, part)
        db.executemany("INSERT INTO word_rimes VALUES(?,?,?,?,?,?)", sorted(sounds(cmudict)))
        db.executescript("""
            CREATE INDEX headwords ON lemmas(word);
            CREATE INDEX endings ON word_rimes(rime);
            CREATE INDEX consonants ON word_rimes(coda);
            CREATE INDEX vowels ON word_rimes(nucleus);
        """)
        db.close()
        subprocess.run(["zstd", "-15", "-f", str(path), "-o", str(ASSETS / "words.db.zst")], check=True)


if __name__ == "__main__":
    build(Path(sys.argv[1]), Path(sys.argv[2]))
