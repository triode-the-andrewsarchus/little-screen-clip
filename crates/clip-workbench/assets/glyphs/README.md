# Character explorer

Open Tools (F7) in the workbench. Paste a character, enter a code like U+18EE,
or search by words from the Unicode name, script or block. Select a tile to
explore its shape neighbors. Right-click a tile to copy it. Draw accepts multiple
strokes and searches on release. Browse shows the full catalog in code point order.

[Related characters](../../../../docs/character-explorer/related.png) · [Sketch search](../../../../docs/character-explorer/sketch.png)

## Data and rebuilding

The bundled atlas contains 74,718 individual characters. It was generated locally
from Unicode 16.0 names and categories supplied by Python, script and block data
from fontTools, and rendered specimens from the Noto family. No external
similarity scores, embeddings, or service are needed at runtime.

Run `python3 scripts/build_glyph_index.py` from the repository root with Pillow,
fontTools, zstd and the Arch packages noto-fonts, noto-fonts-cjk and
noto-fonts-emoji installed. The script uses Noto Sans first, then script-specific
faces, emoji and CJK fallback. Installed font versions and Unicode tables affect
the resulting coverage. See the adjacent Unicode and Apache licenses and the [Noto OFL](../../../little-clip-render/assets/fonts/NotoSansCJK-OFL.txt) for Noto sources (Google and the Noto project authors).

Each record is a tab-separated UTF-8 header (character, category, script,
block, name) terminated by LF, followed by 256 bytes of packed grayscale
coverage. Each outline is cropped to its ink bounds and fitted to 32 × 32.
The workbench derives 16 × 16 masks for ranked shape overlap and uses the
same coordinate system for sketches. The top 256 are shown. Sizes, baseline,
color, contextual shaping, emoji sequences and alternative font styles are
outside this representation. The copied character uses the destination font.

## Inspector previews

[U+2B05 at 150% display scaling](../../../../docs/character-explorer/arrow-detail.png)

The inspector rasterizes the selected character at the physical display size.
The generator writes the source contours separately to `previews.bin`, in the
same sorted order as the atlas. A little-endian u32 offset table locates
independently compressed zstd pages of 256 records. Each record starts with
its u32 byte length. Curve commands use signed 16-bit font coordinates.
Bitmap-only emoji retain their native alpha masks. The grid and similarity
search continue to use the small atlas.
