# Native drawing text and resizing

Apply uses the existing accepted-edit worker, shared undo/save ordering and
source identity. Unchanged text is a semantic no-op.

Text dimensions use the renderer's bundled font shaping, fallback and bidi runs,
with real glyph advances and line height. No character-count estimate, new font
stack or scene-authoring rewrite is used. Unknown neighbours, nested future
binding fields and exact numeric values remain preserved.

Focused core, renderer and studio tests and strict library Clippy pass. They
cover nonzero export origins, no-op preservation, bindings and nonzero-origin
freehand paths. The native text/resize scenario now passes actual light/dark GUI qualification
against rebuilt hosts.

## Validation follow-ups

- [x] Preserve entered text when label fit, font measurement or the edit deadline
  rejects Apply. Successful/no-op acceptance closes only its matching draft;
  newer drafts, selections and source revisions remain protected. Forty-eight
  editor tests and strict studio library Clippy pass, including rejected-draft,
  timeout, cancellation and no-op lifecycle cases.
- [x] Qualify text/resize and rejected-label recovery in both rebuilt themes.
  `/tmp/diagram-text-resize-dark-20261113-4/report.json` and
  `/tmp/diagram-text-resize-light-20261113-3/report.json` pass32 observations each,
  with actual held artwork, source/metadata preservation and exact Undo/Save.

## Fixed controls follow-up

The fixed-control follow-up passes the real light/dark text/resize scenarios in
`/tmp/drawing-sidebar-dark-20261113-final2/report.json` and
`/tmp/drawing-sidebar-light-20261113-final2/report.json` (31 observations each).
These cover exact draft input, rejected-label recovery, held artwork and exact
Undo/Save restoration. Help/errors share one bounded status scroller below the
zoom controls, so extra messages do not grow over the surrounding host content.
