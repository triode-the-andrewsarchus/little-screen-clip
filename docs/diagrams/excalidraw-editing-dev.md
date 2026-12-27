# Excalidraw canvas and transactions

`little_clip_core::diagram::drawing::Scene` owns the immutable document
and its editable element index. The studio stores selection by object ID.
It resolves bound text to its parent for picking and expands the composition
for edits. Label updates measure text with the renderer's fonts in the same
worker transaction that validates fit. A rejected edit leaves the previous
drawing and the submitted draft intact.

## Text placement

A text draft carries the native family, size, spacing and alignment.
The edit worker remeasures an explicit Fit request after reducing the
size to the shape's inscribed area. Alignment changes use the same outline
as label validation. Preserve authored offsets on untouched axes and
emit a single transaction for content and style. A caption removal marks
the text deleted and removes its reciprocal link.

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

An arrow label sits on the middle vertex or middle segment. Use the same
anchor when stretching, bending and hitting the label. A moving arrow with
a caption has to replace the whole masked group, since its old mask would
cut the path at the wrong position. Supply the new gap to the SVG scene
in local line coordinates and place the replacement relative to the
canonical viewport. Keep the normal geometry replacement for unlabelled
paths and for frame-clipped artwork.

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

## Verification

Run `cargo test -p little-clip-core --lib diagram::drawing` and
`cargo test -p clip-studios --lib text_editor_drawing`. Rebuild Files
and run these scripts with `--appearance light` and `--appearance dark`.
Give each run a fresh `--output-dir`.

- `scripts/diagram_drawing_acceptance.py` checks shape creation, bound
  selection, bend insertion, detaching, parallel arrow creation, nudging,
  grouped duplication, ungrouping, dragging in the layer list, applying
  a different typeface and bending a connection by its caption.
- `scripts/diagram_text_resize_acceptance.py` checks text creation and
  editing, rejected label recovery, held artwork and corner resizing
  with nonzero drawing origins, embedded images and unknown properties.

Both scenarios run in a private display with owned files and require
byte-exact restoration after Undo and Save.
