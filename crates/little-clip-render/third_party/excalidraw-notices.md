# Native drawing engine and scene model

The application uses excalidraw-render 0.1.0 and its matching
excalidraw-render-fonts 0.1.0+excalidraw.0.18.1 catalog (including bundled CJK
assets), and excalidraw-document 0.2.0. SVG rendering is selected without the
renderer library's optional PNG/PDF backends. Text shaping and font decoding stay inside the native renderer. There is no browser, V8, Node,
GPUI or source-driven filesystem/network service in this integration.

Original renderer source:

- https://github.com/sagikazarmark/excalidraw-render/tree/2f4c461ea40ba6850e143f70f310a25a6a50f94d
- https://crates.io/api/v1/crates/excalidraw-render/0.1.0/download

The pristine published sources were committed before the local extension under
`vendor/excalidraw-render`. The extension exposes `SceneViewport` on
`RenderOutcome`: the exact computed source-space origin and logical size before
output scaling. It carries the existing layout values through resolution and
encoding; it does not reproduce the bounds algorithm in the application.
Translated-scene, rotation, empty-scene and output-scaling integration tests cover
that correspondence. The released source package omits upstream qualification
fixtures, so this dependency is excluded from application workspace membership;
application integration tests exercise its real public API.

A second opt-in extension, `svg-text-outlines`, emits the renderer's retained,
positioned glyph contours for text, frame names and generated labels. It avoids
reshaping those labels through a consumer's different font fallback algorithm.
The default upstream text/tspan output is unchanged when the feature is off;
the existing subset/notice accounting is retained. Native contours remain under
the existing geometry/output budgets. Placeholder diagnostic labels still use
ordinary SVG text. Tests cover mixed Latin, CJK and RTL text as actual paths.

The opt-in `svg-source-groups` extension wraps each rendered object's existing
paths, text, image and clipping in a group with a reversible source ID. It reuses
the renderer's existing source correspondence and encodes authored IDs as UTF-8
hex, preserving them through SVG namespace isolation without treating them as
markup or fragment syntax. Frame names stay with their frame. This adds no
geometry or resource loader and leaves the upstream writer unchanged when off.
It supplies object correspondence for the native vector canvas; it is not itself
a replacement for the previous raster canvas.

The same opt-in extension identifies each rough geometry group and exposes a
small `LinearPreview` adapter. It calls the existing normalizer, seeded Rough
and arrowhead generators, decoration paint helpers and SVG path writer; it does
not copy those algorithms into the application. Preparation and regeneration run
on bounded application workers. Regenerated local paths replace their original
geometry group inside the retained scene's existing transforms and clipping.
Default upstream output/API behavior remains unchanged when the feature is off.

The unmodified document-model dependency is from
https://github.com/sagikazarmark/excaliplot/tree/29392d10d9c504ec22d67f37a4dd545a63d5b371
and the locked crates.io 0.2.0 release. Its root MIT and Apache license texts are
retained exactly at that revision.

The original renderer and font license texts share
`excalidraw-render-LICENSE-BUNDLE.txt`. It covers project MIT/Apache, adapted
MIT/BSD code, OFL font assets and CC-BY placeholder artwork. The document-model
MIT and Apache license texts are retained in their own files.
Rendered artifacts' native notices must be retained when exporting incorporated
assets. The application adapter must preserve diagnostics and must not silently
replace the drawing's fonts or discard embedded images.

## Drawing tools

The drawing tools in `clip-studios` adapt
[`snapping.rs` from excalidraw-rs](https://github.com/Venom-a/excalidraw-rs/blob/03993c0a6417d6acc8283c7c591d23998eb74511/src/snapping.rs)
and its [stroke recognizer](https://github.com/Venom-a/excalidraw-rs/blob/03993c0a6417d6acc8283c7c591d23998eb74511/src/recognize.rs).
Shape recognition is opt-in and runs only on a paused pencil stroke.
The editor uses the existing scene geometry, limits neighbor comparisons
and paints guides during a gesture. The upstream desktop application
and its assets are not bundled. The MIT notice is reproduced in
`excalidraw-rs-LICENSE.txt` and in the `--diagram-licenses` output.
