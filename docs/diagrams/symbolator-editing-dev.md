# Maintaining the Symbolator editor

The [Ports editor](symbolator-editing-user.md) in
`crates/clip-studios/src/text_editor/builder/ports` uses the retained
Symbolator drawing. The existing diagram worker owns extraction and SVG
generation. The [engine notes](symbolator-research-dev.md) document the
pinned implementation and supported input. Neither the host nor this
surface runs HDL code.

## Source and drawing agreement

The normal builder parser produces one `Page` per module, entity or
component. The source index retains byte ranges for list delimiters,
names, types, directions, sections, parameter clauses and defaults.
String and comment masking preserves byte offsets. Explicit Symbolator
headers remain available for section edits. Limits are 256 KiB of source,
16 interfaces and 512 combined pins and parameters per interface.

Each pin or parameter has a renderer key containing page, role, side
and name. `Sheet::open` uses the current page bounds and the same camera
as the rendered image. Pointer targets come from the worker's SVG groups.
`Page::matches` requires the complete pin and parameter set, including
directions, before interaction. A stale preview can stay visible without
accepting gestures. `Ports::verify` checks every page during the shared
[proposal check](diagram-editors-dev.md#symbolator-pin-selection).

A press records the original target. Motion derives a prospective edit
and labels the pointer. Release commits one proposal inside the sheet.
Escape clears the pending gesture or restores the original form. Outline
selection and keyboard navigation use the active page's geometry.
Navigation keys only act while the drawing owns focus. The shared camera
reveals off-screen matches. A successful proposal restores the selected
page and looks up the new pin or parameter by name.

## Retain the author's HDL

- A grouped declaration shares its type and mode. A type or direction
  edit splits out the selected pin, retaining its neighbors. A rename
  alone patches one token. Duplication uses the original type and mode.
- The index distinguishes Verilog case and folds VHDL identifiers. It
  binds parameter tokens inside port ranges to their declaration on
  the current page. A shared group has one source range even when it
  produces several visible pins. Rename patches each bound token once.
  Uses outside recognized ranges conservatively lock rename and removal.
- A simple decimal default can supply a width preview. Editing that value
  updates dependent badges without mutating source. Complex expressions,
  shared defaults and unrecognized types stay under Source control.
  A computed upper bound such as `WIDTH downto 0` can display a resolved
  count while keeping its authored expression locked.
- Resizing an ordinary range preserves its lower index and direction.
  Flipping swaps both ends and changes `to` or `downto` as needed.
  Type-sensitive VHDL defaults and custom ranges block ambiguous edits.
- A bundle writes a heading and ordinary declarations. Named section
  swaps carry content with the heading and keep the final separator in
  its original list position. Unclear boundaries with inline comments
  require Source. The same list splicing handles ports and parameters.

The index is intentionally limited to declarations. It cannot verify
type compatibility with external components, synthesis constraints,
protocol timing or connectivity to the HDL implementation.

## Verification

Use `cargo test --locked -p clip-studios --lib -- text_editor::builder::ports`
for focused parser, mutation, geometry and renderer checks. The examples
include the [stream adapter](../examples/diagrams/stream.symbolator.v)
and [two-page audio package](../examples/diagrams/codec.symbolator.vhdl).

Build Files with the `docs` feature and run
`scripts/diagram_ports_acceptance.py` with `--example widths`, `stream`,
`groups` or `codec`, `--appearance dark` or `light` and a fresh
`--output-dir` outside the repository. The private Weston/Niri checks
exercise the real sheet, inspector and keyboard. Each committed proposal
is saved and compared byte for byte, then undone once and saved again.
Keep the original four Symbolator cases in
`scripts/diagram_builder_acceptance.py` for pin direction, exchange,
section fill and grouped pin splitting.
