# Character explorer

Open Tools (F7) → Language → Character lookup. Paste a character, enter a code like U+FFE9,
or search by Unicode name, script, block or English emoji keywords.
For example, both “eggplant” and “aubergine” find 🍆. Select a tile to
explore related characters. Right-click a tile to copy it. Draw accepts multiple
strokes and searches on release. Browse shows the full catalog in code point order.

[Emoji](../../../../docs/character-explorer/emoji.png) · [Related characters](../../../../docs/character-explorer/related.png) · [Sketch search](../../../../docs/character-explorer/sketch.png)

## Exploring the map

The selected character sits in the outlined center cell. The eight closest
matches surround it. Sketch searches center on the strongest match. Use
**Zoom in** for larger glyphs, drag the map to pan, and choose **Recenter**
to return to the anchor. **Overview** restores the full grid. Text searches,
block browsing and the full catalog stay in code point order.

The **Visual – Language** slider controls both the ranking and the way neighbors
cluster in two dimensions. Double-click to return to the 50/50 default. Visual
compares ink masks. Language compares Unicode names and English emoji keywords,
giving distinctive words more weight and using block and category for context.
For example, the keyword “fish” connects 🦈 to 🐟. This is lexical similarity,
so relationships absent from the metadata may be missed.

Repeated matches from a single script gradually lose weight. Common and
Inherited characters are grouped by block for this purpose. No script is
excluded. In **All**, each map includes the preceding and following atlas
characters, wrapping at the ends. If missing, they replace up to two of the
lowest-ranked matches. This keeps the whole atlas reachable at every setting.

The map holds 621 glyphs. Six rings shrink outwards from the largest central
tile, with smaller columns filling the sides. Hover for a name and code point
or click to inspect a character. The worker
compares pairs of glyphs and swaps tiles to improve similarity along rows,
columns and diagonals while penalizing moves away from the original distance
ranking. Positions are deterministic for a given query, blend and category. Neither
axis has a fixed meaning.

## Data and rebuilding

The bundled atlas contains 74,718 individual characters. It was generated locally
from Unicode 16.0 names and categories supplied by Python, script and block data
from fontTools, and rendered specimens from the Noto family. No external
similarity scores, embeddings, or service are needed at runtime.

The separate `keywords.tsv` contains English short names and keywords for
single characters from [Unicode CLDR 47](https://github.com/unicode-org/cldr/blob/release-47/common/annotations/en.xml)
(© 1991–2024 Unicode, Inc., [Unicode License v3](Unicode-LICENSE)).
To refresh it, download that XML and run
`python3 scripts/build_glyph_keywords.py /path/to/en.xml`.
This does not require regenerating the fonts or changing Unicode display names.

Run `python3 scripts/build_glyph_index.py` from the repository root with Pillow,
fontTools, zstd and the Arch packages noto-fonts, noto-fonts-cjk and
noto-fonts-emoji installed. The script uses Noto Sans first, then script-specific
faces, bundled monochrome Noto Emoji, bitmap emoji and CJK fallback. Installed font versions and Unicode tables affect
the resulting coverage. See the adjacent Unicode and Apache licenses and the [Noto OFL](../../../little-clip-render/assets/fonts/NotoSansCJK-OFL.txt) for Noto sources (Google and the Noto project authors).

Each record is a tab-separated UTF-8 header (character, category, script,
block, name) terminated by LF, followed by 256 bytes of packed grayscale
coverage. Each outline is cropped to its ink bounds and fitted to 32 × 32.
The workbench compares 16 × 16 masks for both stroke coverage and solid ink.
Sketch queries use the stroke mask alone. Sizes, baseline,
color, contextual shaping, emoji sequences and alternative font styles are
outside this representation. The copied character uses the destination font.

## Inspector previews

[U+2B05 at 150% display scaling](../../../../docs/character-explorer/arrow-detail.png)

The inspector rasterizes the selected character at the physical display size.
The generator writes the source contours separately to `previews.bin`, in the
same sorted order as the atlas. A little-endian u32 offset table locates
independently compressed zstd pages of 256 records. Each record starts with
its u32 byte length. Curve commands use signed 16-bit font coordinates.
The [monochrome emoji font](../../../little-clip-render/assets/fonts/NotoEmoji-OFL.txt)
supplies outlines for faces. Seven bitmap-only characters retain their
native masks. A background worker sharpens enlarged map tiles from those
same pages. Similarity search continues to use the small atlas.
