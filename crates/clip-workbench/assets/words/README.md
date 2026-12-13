# Word lookup

Open **Tools (F7) → Language → Word lookup**. On first opening, Word lookup uses the first word from plain text or Markdown in the left hand. Otherwise the page starts empty. Enter an English word or phrase and press Enter. Click a suggestion, synonym or rhyme to follow it, or right-click to copy it. Back and Forward retrace your searches. Ctrl+F focuses the input.

![Word lookup showing definitions, related words and rhymes for happy](lookup.png)

The Rust worker reads a snapshot of the optional good-dict index at
`$XDG_DATA_HOME/good-dict/webster1913.db` (normally
`~/.local/share/good-dict/webster1913.db`). This supplies Webster 1913 / GCIDE entries, usage notes, etymologies, quotations and the Prosodic rhyme index. Use **Sources → Reload dictionaries** after updating that database. The workbench never runs the CLI or modifies the index.

The bundled dictionary and thesaurus use [WordNet 3.0](https://wordnetcode.princeton.edu/3.0/WNdb-3.0.tar.gz) ([license](WordNet-LICENSE)). Related words and synonyms span all senses of the headword. Hover over a suggestion to see its first matching WordNet sense when available. [CMUdict](https://github.com/cmusphinx/cmudict) ([license](CMUdict-LICENSE)) supplies an approximate US pronunciation using the first listed reading and provides rhymes when the local index has no match. The displayed pronunciation can differ from the reading used by Prosodic. Perfect rhymes share the stressed vowel and following sounds. Near rhymes are sorted by approximate sound similarity. Small changes such as a final t becoming d rank highly. For words sharing the same ending after a different vowel, closer vowel sounds come first. Similar syllable counts also improve the ranking.

## Rebuilding the bundled data

The checked-in index is built separately from Cargo. Extract the WordNet archive and download [cmudict.dict](https://raw.githubusercontent.com/cmusphinx/cmudict/master/cmudict.dict). With Python 3.10+ and zstd installed, run from the repository root

```sh
python3 scripts/build_word_index.py /path/to/dict /path/to/cmudict.dict
```

SHA-256 of the inputs used for this version

```text
658b1ba191f5f98c2e9bae3e25c186013158f30ef779f191d2a44e5d25046dc8  WNdb-3.0.tar.gz
81917843c7f44ce2b094ac63873c2c7a4cf802040792c455ba3ca406891c3d22  cmudict.dict
```
