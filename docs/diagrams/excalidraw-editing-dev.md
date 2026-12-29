# Excalidraw canvas and transactions

`little_clip_core::diagram::drawing::Scene` owns the immutable document
and its editable element index. The studio stores selection by object ID.
It resolves bound text to its parent for picking and expands the composition
for edits. Label updates measure text with the renderer's fonts in the same
worker transaction that validates fit. A rejected edit leaves the previous
drawing and the submitted draft intact.

## Text placement

The SVG preview reuses the advance of each shaped line, including fallback
fonts and bidirectional runs. If a bound label exceeds its recorded width
by more than one scene unit, scale its contours about the horizontal text
anchor and vertical center. Keep the source group, hit rectangle, font size
and free text unchanged. This covers drawings whose labels were replaced
without remeasuring the original boxes.

A text draft carries the native family, size, spacing and alignment.
After a 120 ms pause, the studio measures and renders a proposal in a
cancelable job. It uses the same edit checks as Apply. Only the canvas
artwork changes. The committed scene still owns picking, the overview,
Save and Undo. On submission, keep the preview visible until the new
source renders only if it matches the submitted draft and is fresh.
Retire it on suspension, a different edit, failure or source replacement.

The edit worker remeasures an explicit Fit request after reducing the
size to the shape's inscribed area. Alignment changes use the same outline
as label validation. Preserve authored offsets on untouched axes and
emit a single transaction for content and style. A caption removal marks
the text deleted and removes its reciprocal link.

In a shape label, `originalText` holds the typed content and `text` holds
the display lines. Preserve manual breaks and verify that imported display
lines can be obtained by inserting breaks or replacing spacing with breaks.
If they disagree about the words, keep the label in Source.

The Wrap control uses Unicode line break opportunities. The worker measures
the words and their spacing in one batch with the renderer's bundled faces
and fallback shaper. It tries the available width first, then compares
candidate line layouts against the shape's local outline. Measure the
final display lines again before committing. Fit can reduce the font size
after wrapping. All of these changes share a single undo step.

## Turning and resizing

Corner grips and the rotation handle share a single resize plan. The round
handle stays 30 screen points off the top edge in the local frame. Rotate
about the box center. A corner drag maps the pointer to the original local
axes and shifts the center by half the change to keep the opposite corner
stationary. Map the retained SVG through the inverse old orientation,
new scale and new orientation about the export-relative center.

A shape label stores a box around its own center. Convert that center to
parent coordinates to preserve the authored offset and alignment. The
native renderer uses the parent angle even when a label stores zero.
Validate the transformed label and attached routes before modifying any
element. A centered connection on a turned box uses the ray toward its
nearest bend or the opposite end. Preserve its gap, the untouched endpoint
and binding metadata. Keep the rotation and any adjusted label position
in one version update per element. Refuse ambiguous or fixed bindings.

## Editing a connection

`Route` uses world coordinates. The committed path uses the first vertex
as its origin and stores the other points relative to it. Keep hit tests,
outline clipping and label-fit checks in the same shape coordinate system.
When a new arrow joins two connected shapes, project existing connection
midpoints onto the normal between the shapes to find an open path. Only
the new connection gets an automatic bend.

The preview and commit both use `route_motion`. The retained artwork worker
regenerates just the changed linear paths. A committed edit patches the
bound endpoint records and each affected shape's reverse references in a
single revision. Preserve opaque entries, nested fields on retained
bindings, document resources and unrelated objects.

For ordinary polylines, a valid fixed point with a focus and gap, or with
a recognized snapshot mode, pins that endpoint. Keep the stored vertex and
binding intact when the user edits bends or captions. The gesture and
`route_motion` both enforce the pin. Only an explicit detach can clear it,
at the original position. The shape's reverse reference follows the normal
detachment path. Unknown modes, mixed records and fixed segments stay in
Source. Moving an attached shape can still translate the endpoint with it.

An arrow label sits on the middle vertex or middle segment. Use the same
anchor when stretching, bending and hitting the label. A moving arrow with
a caption has to replace the whole masked group, since its old mask would
cut the path at the wrong position. Supply the new gap to the SVG scene
in local line coordinates and place the replacement relative to the
canonical viewport. Keep the normal geometry replacement for unlabelled
paths and for frame-clipped artwork.

## Pencil recognition

The opt-in pencil recognizer adapts the MIT
[excalidraw-rs classifier](https://github.com/Venom-a/excalidraw-rs/blob/03993c0a6417d6acc8283c7c591d23998eb74511/src/recognize.rs).
A pause requests a timed repaint. After 580 ms without a new sample, a
held stroke at least 25 screen pixels across is resampled at 64 points.
Open strokes use principal axes and deviation from a straight shaft.
Closed strokes use hull area, the distribution of turns and sample moments.
The raw stroke stays intact. Further movement or Alt drops the suggestion.
A release with no prior preview always commits the pencil samples. Either
result is one creation and one Undo step.

## Alignment and spacing

The editor adapts the nearest-axis and equal-gap calculations from
[excalidraw-rs](https://github.com/Venom-a/excalidraw-rs/blob/03993c0a6417d6acc8283c7c591d23998eb74511/src/snapping.rs).
The MIT notice ships in `--diagram-licenses`. On pointer press it builds
visible references in document coordinates, combining groups and excluding
bound labels, paths and the moving selection. The reach is eight screen
pixels. For spacing it sorts each axis once and checks at most the next
32 objects per reference. Very dense rows can therefore miss spacing
suggestions. All visible references still participate in edge alignment.

The same adjusted pointer drives held artwork and the released edit.
A press below the drag threshold, a cancelled gesture and Alt bypass
the correction. Saving uses the ordinary editor transaction. The guide
overlay and Snap preference never enter the file.

## Object order and duplication

The list shows one row per root, in reverse drawing order. A drop moves
the selected composition next to the target composition. Keep locked,
unsupported and deleted records in their existing slots. Transfer fractional
order keys with the slots when the drawing uses them. Group membership
runs from inner to outer in `groupIds`.

For duplication, isolate the selected records, drop connections to objects
outside the copy and remap element and group IDs with
`excalidraw_document::Document::remap_ids`. Image IDs still resolve to
the original file table. Only append the new records after all references
and coordinates validate. The UI selects the appended roots after the
worker accepts the transaction.

## Embedded illustrations

The worker applies the drawing renderer's sanitizer before the shared
`ImagePolicy::Drawing` resolver. Alongside the existing raster formats it
admits simple geometry, paint-only CSS class rules, local gradients, and a
single bounded mask that can use a flood and normal blend. It rejects scripts,
external references, nested images and text. The rasterizer has image
resolvers disabled. The resulting PNG shares
the per-image size limits and the per-document decoded pixel budget. This
conversion is preview-only and leaves `files` and element IDs untouched.

Only the renderer's typed `IMAGE_MISSING_FILE` and `IMAGE_DECODE_FAILED`
diagnostics can request a verified offline picture. The worker looks up
the exact asset ID in the shared registry. On a hit it retries once with
the renderer's supplemental assets and the same resource limits. The
temporary copy excludes those failed file entries because embedded files
take precedence. A failed retry keeps the original render and diagnostics.

## Verification

Run `cargo test -p little-clip-core --lib diagram::drawing` and
`cargo test -p clip-studios --lib text_editor_drawing`. Rebuild Files
and run these scripts with `--appearance light` and `--appearance dark`.
Give each run a fresh `--output-dir`.

- `scripts/diagram_guides_acceptance.py` checks spacing while a drag is
  held, the saved card and label, Alt, the Snap shortcut, Escape and Undo.
  It also compares a paused loop with quick and Alt-released pencil strokes.
- `scripts/diagram_drawing_acceptance.py` checks shape creation, bound
  selection, bend insertion, detaching, parallel arrow creation, nudging,
  grouped duplication, ungrouping, layer order, font choice and bending a
  connection by its caption. It compares the lettering before and after
  Cancel and Ctrl+Enter, saves during a preview and verifies exact undo.
  A second drawing has two pinned ends. The test attempts a drag, releases
  one end, restores it, then bends the route by dragging its caption. It
  checks the stored bindings and reverse references through save and undo.
- `scripts/diagram_vector_acceptance.py` checks that a held drag moves
  the artwork and that the original returns after Undo.
- `scripts/diagram_text_resize_acceptance.py` checks text creation and
  editing, rejected label recovery, held artwork, corner resizing and a
  turn with an attached label. Its fixture includes a nonzero drawing
  origin, embedded images and unknown properties.

These scenarios run in a private display with owned files and require
byte-exact restoration after Undo and Save.
