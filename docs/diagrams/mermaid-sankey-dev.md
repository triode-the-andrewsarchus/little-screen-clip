# Mermaid Sankey editor

The [Sankey surface](../../crates/clip-studios/src/text_editor/builder/sankey.rs)
handles both `sankey` and `sankey-beta` in the shared diagram builder. It
owns one parsed revision, inspector drafts, selection and the in-progress
gesture. The text session owns file identity, saves and undo history.
[Proposal validation](../../crates/clip-studios/src/text_editor/builder/validation.rs)
reparses a draft and requests an image from the native worker before the
session publishes the change. Rendered uses that worker's Mermaid output.

## CSV correspondence

[Source indexing](../../crates/clip-studios/src/text_editor/builder/sankey/source.rs)
uses `little_clip_core::diagram::mermaid::capture` and the Sankey graph in
its snapshot. Each graph link must correspond to one non-comment data line
and three ordered semantic spans. The index verifies the source, target and
numeric value against the graph, including escaped quotes. It records the
raw field and trimmed payload separately. An amount can then be changed
without rewriting either endpoint, the quotes around the value, front
matter, surrounding whitespace, comments or line endings.

A node is a shared name. Renaming it updates all occurrences in one patch
set. Changing a flow endpoint affects only the indexed row, including for
parallel links. The cycle check excludes that row when considering its
replacement. Inserting an intermediate step copies the original downstream
cell and amount into the new line. Balance scales all outputs by the ratio
between the input and output totals. A through node counts as balanced to
a relative tolerance of `1e-10`. Sources and sinks have no balance target.

The capture budget is 256 KiB. Graphical editing supports up to 96 nodes,
192 flows, and 768 layout slots including intermediate channels. Names use
1–180 printable ASCII characters, excluding angle brackets and `%%`.
Amounts can be zero or between `1e-12` and `1e12`. The editor leaves
multiline CSV, normalized names and ambiguous records to Source.

## Geometry and gestures

The [layout](../../crates/clip-studios/src/text_editor/builder/sankey/layout.rs)
uses topological depth and aligns sinks on the right. A long edge occupies a
channel in each column it passes through so it clears intervening nodes.
Alternating weighted ordering passes reduce crossings. Within a column, a
node reserves the larger of its input and output totals. Every column uses
the same scale, so ribbons are comparable across the chart. Tiny values have
a minimum visible outline and remain accessible through Find.

[Direct manipulation](../../crates/clip-studios/src/text_editor/builder/sankey/plot.rs)
uses the same samples as the ribbon fill for hit testing. The displayed
amount tags and the two endpoint grips also accept input. A held amount
drag repacks ribbons in the current ordering and updates totals from the
temporary values. Cancel drops that preview. Release submits one proposal.
A new revision restores the selection by row or node index and preserves
the fitted overview. Choosing a search result can zoom in to reveal it.

## Verification

Run `cargo test --locked -p clip-studios --lib -- text_editor::builder::sankey`
for CSV preservation, renderer checks, proportional layout, keyboard and
pointer interaction. Build Files with
`cargo build --locked -p clip-file-manager --features docs`. Use fresh
directories for the private desktop checks.

```sh
python3 scripts/diagram_sankey_acceptance.py --appearance dark --output-dir /tmp/sankey-dark
python3 scripts/diagram_sankey_acceptance.py --appearance light --output-dir /tmp/sankey-light
python3 scripts/diagram_sankey_acceptance.py --starter --appearance dark --output-dir /tmp/sankey-empty-dark
python3 scripts/diagram_sankey_acceptance.py --starter --appearance light --output-dir /tmp/sankey-empty-light
```

The harness uses a disposable copy of [Energy flows](../examples/diagrams/energy.mermaid)
or an empty Mermaid file. It records native screenshots and compares saved
bytes after each operation and its Undo. See the
[user guide](mermaid-sankey-user.md) for the editing workflow.
