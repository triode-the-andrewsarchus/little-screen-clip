# Offline language tools

The Text analysis, Unicode, Word finder and Word lookup tabs need no downloaded models. They share the existing WordNet and CMU dictionary snapshot and optional local Webster data where applicable. Readability and writing checks are English heuristics. Word finder uses unhyphenated A–Z headwords, including one-letter wildcards. Pronunciation results use the first bundled CMU reading. The rhyme suffix starts at the final stressed vowel or falls back to the last vowel for an unstressed entry. Word lookup follows lexical relationships in WordNet and groups CMU homophones separately from rhymes. Click a match in Word finder to look it up or right-click to copy it.

Scansion and translation are optional, cancellable command-line processes. Workbench sends the text over stdin. Both use isolated Python mode and have a 45-second timeout, a 4 GiB address-space limit and a 512 KiB result limit. The following installation commands require network access during setup only.

## Scansion

[Prosodic 3.10](https://github.com/quadrismegistus/prosodic) ships web and IPython commands. The separate GPL-3.0-only `scripts/clip_prosodic.py` filter calls its Python API and returns JSON. The wheel’s LICENSE.md contains GPL v3 while the package metadata lists Apache 2.0. This repository does not redistribute the package. The filter has its own license notice and uses the GPL text already in `vendor/ditaa/licenses/GPL-3.0.txt`.

Use `LITTLE_CLIP_PROSODIC_PYTHON` to select a Python interpreter with Prosodic installed, or set up the default location.

```sh
p="$HOME/.local/share/little-screen-clip/prosodic"
test -x "$p/bin/python" || uv venv --python 3.12 "$p"
uv pip install --python "$p/bin/python" prosodic==3.10.0
"$p/bin/python" -m nltk.downloader punkt_tab
```

The tested existing Python environment occupied 763 MiB, including roughly 6 MiB for Prosodic. The extracted NLTK punkt_tab data took 11 MiB. If the data lives elsewhere, set `NLTK_DATA`. The scansion worker blocks Python network connection and DNS requests and uses a temporary home for its cache. It accepts English and Finnish, up to 32 nonempty lines of at most 160 characters and 22 syllables each. The meter row uses each syllable’s position in Prosodic’s best parse. The stress row reads pronunciation stress from the syllable itself. Highlighted differences are normal in verse. Hover a syllable for its IPA and the two readings.

![Syllables with separate meter and stress markers](../../../../../docs/assets/scansion.png)

## Translation

In **Language → Translate**, pick the source and target, type or use **Left hand**, then press **Ctrl+Enter**. **Swap** exchanges the two languages. **Translate back** uses the result as input and runs the reverse model. These actions require a reverse pack. Text editing and copying use the original Unicode order, including in Arabic and Urdu.

The installer can fetch 22 [Argos](https://github.com/argosopentech/argospm-index) packs. Each connects English in one direction with Arabic, Bengali, Chinese, French, German, Hindi, Indonesian, Portuguese, Russian, Spanish or Urdu. The full set used about 2.4 GiB for extracted models and 2.6 GiB including the CPU environment here. The workbench loads the chosen model on demand. There is no network fallback.

Run these commands from the repository root. Python 3.11 or newer is required for the installer.

```sh
p="$HOME/.local/share/little-screen-clip/translate"
test -x "$p/bin/python" || uv venv --python 3.12 "$p"
uv pip install --python "$p/bin/python" ctranslate2==4.9.3 sentencepiece==0.2.3 sacremoses==0.2.0 subword-nmt==0.3.8
python3 scripts/install_workbench_models.py translate
```

To install just Spanish and French in both directions, add `--languages es fr` to the last command. The [manifest](../../../../../scripts/translation_packs.json) pins archive checksums. For a local install, use `--archives DIRECTORY` with archives named after the manifest keys, such as `en_es.zip`. Existing pair directories are preserved.

Select another interpreter with `LITTLE_CLIP_TRANSLATE_PYTHON`. Each trusted pack lives in its own directory under `~/.local/share/little-screen-clip/translate/models`. Use **Refresh packs** after installation. The helper supports SentencePiece and BPE tokenizers and preserves line breaks. Split long sentences if a segment exceeds 256 tokens. One request can contain up to 8,192 characters.

With all optional packs installed, run the English and Finnish scansion checks and all translation directions with `cargo test -p clip-workbench --lib tools::language_extra -- --include-ignored --test-threads=1`.
