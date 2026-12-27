# Excalidraw canvas and transactions

`little_clip_core::diagram::drawing::Scene` owns the immutable document
and its editable element index. The studio stores selection by object ID.
It resolves bound text to its parent for picking and expands the composition
for edits. Label updates measure text with the renderer's fonts in the same
worker transaction that validates fit. A rejected edit leaves the previous
drawing and the submitted draft intact.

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

## Verification

Run `cargo test -p little-clip-core --lib diagram::drawing` and
`cargo test -p clip-studios --lib text_editor_drawing`. Rebuild Files
and run these scripts with `--appearance light` and `--appearance dark`.
Give each run a fresh `--output-dir`.

- `scripts/diagram_drawing_acceptance.py` checks shape creation, bound
  selection, bend insertion, detaching and parallel arrow creation.
- `scripts/diagram_text_resize_acceptance.py` checks text creation and
  editing, rejected label recovery, held artwork and corner resizing
  with nonzero drawing origins, embedded images and unknown properties.

Both scenarios run in a private display with owned files and require
byte-exact restoration after Undo and Save.
