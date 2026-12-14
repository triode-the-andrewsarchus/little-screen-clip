# Offline language tools

The text analysis, Unicode, sound, word finder and word explorer tabs need no downloaded models. They share the existing WordNet and CMU dictionary snapshot and optional local Webster data where applicable. Readability and writing checks are English heuristics. Word finder uses unhyphenated A–Z headwords, including one-letter wildcards. Pronunciation results use the first bundled CMU reading. The rhyme suffix starts at the final stressed vowel or falls back to the last vowel for an unstressed entry. Word explorer follows lexical relationships in WordNet.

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

The tested existing Python environment occupied 763 MiB, including roughly 6 MiB for Prosodic. The extracted NLTK punkt_tab data took 11 MiB. If the data lives elsewhere, set `NLTK_DATA`. The scansion worker blocks Python network connection and DNS requests and uses a temporary home for its cache. It accepts English and Finnish, up to 32 nonempty lines of at most 160 characters and 22 syllables each.

## Translation

This tool reads trusted local [Argos translation packs](https://github.com/argosopentech/argospm-index) with a CTranslate2 model and SentencePiece vocabulary. Local setup for one English-to-Spanish package follows.

```sh
p="$HOME/.local/share/little-screen-clip/translate"
test -x "$p/bin/python" || uv venv --python 3.12 "$p"
uv pip install --python "$p/bin/python" ctranslate2==4.9.3 sentencepiece==0.2.3
mkdir -p "$p/models"
curl --fail --location https://argos-net.com/v1/translate-en_es-1_0.argosmodel -o en_es.argosmodel
unzip -n en_es.argosmodel 'en_es/model/*' 'en_es/sentencepiece.model' 'en_es/metadata.json' 'en_es/README.md' -d "$p/models"
```

Select another interpreter with `LITTLE_CLIP_TRANSLATE_PYTHON`. Each trusted pack lives in its own folder under `~/.local/share/little-screen-clip/translate/models`. Refresh packs after installation. Each pair is directional. Translate back requires the reverse pair. The tested CPU environment occupied 146 MiB and the pack 91 MiB extracted, about 237 MiB total. The example download is about 83.5 MiB. No model data is bundled. The helper uses simple sentence boundaries and reports inputs that exceed 256 tokens per segment.

Run the optional local integration checks using `cargo test -p clip-workbench --lib tools::language_extra::workers -- --ignored`.
