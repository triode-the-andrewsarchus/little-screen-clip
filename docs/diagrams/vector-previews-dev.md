# Desktop vector previews

Desktop diagram previews use the retained SVG renderer for eligible
artwork. The same path paints Markdown diagrams/equations,
standalone source previews, file-manager strips and their enlarged hover views.
Files fits the entire drawing into the row and again into the hover popup.
When the row has spare width, up to ten enlarged sections follow the
overview, with a small overlap to help track connections. The overview,
sections and popup reuse the same vector scene where possible. Each can
fall back to the corresponding region of the worker's raster texture.
The popup reserves space for the first note. The editor keeps all notes.
Small thumbnail dimensions no longer determine native artwork resolution.
Files and the editor paint D2 with its native scene raster. The single-board
editor keeps D2 SVG geometry for picking, since that geometry alone omits
rich labels and local icon substitutions.

For Files strips, the host can request [packed pixels](../../crates/clip-diagram-protocol/src/strip.rs).
The worker sends the SVG, dimensions and warnings with a single zstd frame
of premultiplied RGBA. The host bounds the reply at 8 MiB and checks the
dimensions before decompressing at most 1,536 × 1,024 pixels. D2 and older
workers still supply PNG. Editors and exports keep their original protocol.

Pikchr and svgbob previously returned text-bearing SVG. Their exports now reuse
the bundled-font outlines prepared for raster painting. Already outlined
exports keep their semantic group IDs and expandable editor planes.
Passive previews retain the original viewport crop.

The worker can inspect up to 8 MiB and 65,536 XML nodes from an engine.
The transport still admits at most 2 MiB and 16,384 nodes. The compositor
first tries outlined paths. For dense translucent meshes it can move a
single path's opacity from an anonymous wrapper onto the path itself,
keeping fill and stroke together. It preserves group IDs and clips. It
can lower coordinate precision according to the largest transform.
When those paths cost too much it serializes
normalized text from the parsed tree with the same per-plane ID prefix.
As a last resort it can rasterize an already sanitized plane at up to
2,048 pixels on its long edge. Original image restrictions still apply.

`retained::compact_labels` accepts up to 32 KiB of text in a normalized
document with spans. References, text paths and style elements disqualify
it. The background job shapes labels with bundled fonts. The scene counts
ordinary paths and glyph outlines separately and stores label bounds.
When a frame exceeds the 262,144-segment paint budget it uses the ready
PNG. Zooming in can bring visible geometry below that budget and recover
sharp labels without another worker request.

The same overview covers dense, tiny fills. FemtoVG 0.28 can make 256 new
thin-fill coverage masks per frame. Once it runs out, the edge smoothing
can turn small lettering into dark patches. For static artwork, the scene
uses the PNG if more than 256 visible filled paths have a side at most five
physical pixels long. This includes lettering exported as ordinary paths.
The check uses the current zoom and monitor scale. Live edits and cutouts
keep their own geometry. A one-pixel antialiasing margin keeps offscreen
layers outside the two-pixel scissor padding at fractional display scales.

The regression test `dense_labels_survive_the_outline_budget_as_a_bounded_preview`
checks escaped label text and raster coverage at both ends of the page.

The worker checks SVG filter inputs and regions before the native renderer
can use a layer. It recognizes three common forms of shadow.

- Mermaid and Lini use a drop shadow with a specified color and opacity.
- BlockDiag and its relatives draw separate, blurred, single-color paths.
  The blur layer also applies the path group's opacity.
- Ditaa composites the source over an offset and blurred copy. The renderer
  checks both intermediate references, the blend mode and the paint colors.

The renderer converts equal-axis blur deviations to device pixels at paint
time. It preserves the filter bounds, offsets and group opacity. At most
two nested effects can replay a subtree. Unsupported filters, including
multicolor Gaussian blurs, keep the original raster.

Raster fallback remains explicit for masks, other filter graphs, SVG patterns,
repeating gradients, exceeded geometry/image budgets or an unavailable native
host. Unsupported effects are preserved, not stripped. Photographs remain
embedded raster assets. The physical little screen still needs its final raster
framebuffer, and the bounded PNG remains available for that route and desktop
fallback. This change adds no browser engine or rendering dependency.

The existing preview jobs, source revisions, cancellation, row cache, native GL
runtime and teardown owners remain in use. Parsing, glyph outlining, resource
admission and geometry preparation stay on bounded workers. Camera/DPI changes
paint retained paths without reparsing authored source.

## Reproducing validation

- `cargo test --workspace -j4 -- --test-threads=1 --skip playback::embedded_tracks_render_subtitles_and_options_seek_at_the_requested_rate_and_loop`
- `cargo test -p clip-media-worker --test handles playback::embedded_tracks_render_subtitles_and_options_seek_at_the_requested_rate_and_loop -j4 -- --test-threads=1`
- `cargo clippy --workspace --all-targets -j4 -- -D warnings`
- `cargo build -p clip-file-manager -p clip-workbench -j4`

The workspace run passes 3,171 tests with 36 ignored. The filtered media seek case
passes in isolation; it failed with `Failed to seek` in two unfiltered workspace
runs. No media playback code or test limits were changed for this work.

`vector_context_acceptance.py --svg <outlined.svg>` exercises canonical SVG
through the real native runtime at 100% and 1600%, alongside egui controls,
window resizing and current-context teardown. It must report zero GL/renderer
errors and successful release. The normal diagram/text-resize acceptance scripts
exercise the actual application routes and source/Undo preservation.

Use a frozen native executable for GUI checks: the application's bounded workers
relaunch `current_exe`. Cargo can unlink/reinstall an ordinary build while its
GUI is open. A temporary hard link beside the built desktop binary preserves
both its inode and bundled-helper discovery without duplicating binary storage;
remove that link after every GUI/helper has exited.
