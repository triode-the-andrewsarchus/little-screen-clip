# Application preview adaptations

The pristine 1.9.2 crate was committed separately before these changes. Source
identity, archive/file hashes and upstream licenses remain in `PROVENANCE.md`.
Only the following boundaries differ from upstream:

- `engine/pgfplots/table.rs::read_bytes` and `find_file` always reject external
  resources before metadata, file reads, search-path or environment discovery.
  These are the engine's sole filesystem entry points. Inline table parsing is
  unchanged. `graphics.rs::find_image` rejects before extension probing and
  preserves the same explicit refusal for names without extensions.
- `RESOURCE_ACCESS_DENIED` names that diagnostic at the library root. The host
  adapter promotes upstream recovery warnings carrying it to a preview error,
  so unavailable data/images cannot become a plausible partial chart.
- TeX `write` returns that error instead of silently consuming its argument.
  The native engine never implemented file/shell execution. Undefined resource
  commands (`input`, `include`, `openin`, `openout`, `read`, `readline`, `directlua`,
  `special`, `immediate`, `includegraphics`, `pgfimage`) now give an explicit refusal even in preambles. Other unknown
  preamble commands produce warnings instead of being silently dropped. These
  diagnostics supplement the disabled real resolver; they are not a text-based
  security boundary or an implementation of full TeX primitives.
- A default-enabled `raster` feature gates the previously unconditional resvg
  dependency, PNG API and pen-plotter module. `motion` includes it. Default users
  keep those existing APIs; the application's `default-features = false` SVG
  dependency uses the existing shared composer/rasterizer exclusively.
- Mathra is pinned to the application's existing exact 1.12.0 version, with its
  optional chemistry defaults off and Latin Modern enabled for TikZ text/math.
  Font data remains Mathra-owned. The distinct Latin Modern GUST Font License is
  retained verbatim in `third_party/` alongside the upstream font README; this
  font is not labeled OFL.
- The optional label fallbacks reuse the application's bundled CJK and emoji
  faces. Each slide sets the list alongside the existing kerning setting.
  SVG definitions retain the face of each glyph. Computer Modern metrics and
  Times substitutions apply only to the primary face.
- The bundled `tkz-graph` subset lowers named vertices, relative placement,
  and styled edges to native TikZ nodes and paths. Node labels can include
  bounded inline TikZ pictures and keep the font sizes of individual lines.
  Signed angle anchors also work with numeric node names. Default curved-edge
  labels can move a short distance along the same curve to avoid other nodes.
  For text-only annotations the collision check uses the visible text box
  and keeps the label on the same side of its curve. The plain `\tt` switch
  and `\ttfamily` retain fixed-pitch spacing in colored runs and inline pictures.

No command runner, network client, source include resolver, file cache, external
TeX fallback or parallel raster path was added. The preview uses the native
engine for locally supported commands and the existing disposable worker for
memory, CPU, output and cancellation limits.
