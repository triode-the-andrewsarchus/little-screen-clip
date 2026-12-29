# Sequence timeline internals

The [sequence walkthrough](sequence-editor-user.md) covers the shared
`graph/sequence` editor for SeqDiag, Mermaid sequences and PlantUML
sequences. Native preview and proposal validation use the existing engines.
The interactive timeline derives geometry from the current source revision.

## Index and edit boundaries

`Lanes.events` contains visible message and band rows. The band variants
cover opening, branching and closing directives, notes and separators.
The two line-oriented syntaxes retain physical ranges, activation markers
and individual endpoint tokens. Independent messages can only move across
adjacent editable rows. Intervening directives, notes and comments break a
run. The label, endpoint and operator patches leave the rest of each line
in place.

SeqDiag uses the same bounded `blocks::Document`, quoted identifier and
comment checks as [the BlockDiag editor](blockdiag-editor-dev.md).
Walking a call emits its forward arrows, visits any nested scope, then
emits pending returns in reverse order. The parser links each pair as it
closes. A matching call and return can be far apart on the timeline even
though both labels are options on one statement.

An independent pair exposes its two endpoint spans in opposite order on
the return. Reconnection previews both paths and replaces one token.
The editor shares the graph canvas handles and uses a projected pair of
arrows for drag feedback. SeqDiag retains activation triggers by message
index. During a drag, they resolve against the new endpoints and reuse
the parser's stack calculation. Idle frames reuse the stored spans.
Nested headings and chained calls have no independent endpoint pair.
A paired deletion requires an independent statement free from internal
comments. It cannot consume a call body.

## Insertion and navigation

The position menu stores one of four placements. Before and after target
a whole independent source statement or a full call scope. Inside targets
the return row. For an existing scope, the insertion uses the section's
indentation and line endings. For a simple call, a brace-delimited body
replaces its terminator. End uses the owning document boundary so a new
message stays before the closing brace or PlantUML footer.

A pending sender is stored in the shared graph connection state. The
selected participant is independent. Inspecting two headers cannot write
a message. A header drag, an explicitly armed sender and the continue
control all call the same insertion function. Escape clears pending drag,
sender and timing state before release. The view remembers a typed
participant, message, band or group key for selection after validation.

Header boxes, rows, handles and the continue button share one coordinate
map with hit testing. The header stays visible while scrolling vertically.
Narrow views compact the controls and fit three short participant names.
Horizontal scrolling remains available for more columns. Keyboard focus
uses the same arrow lock as the other drawing surfaces.

## Verification

Run `cargo test -p clip-studios --lib -- builder::graph::sequence`.
The cases exercise aliases, reverse spelling, request and return pairing,
separate labels, comments, nested insertion, CRLF, activation boundaries,
keyboard selection and guarded deletion.

Run `scripts/diagram_sequence_acceptance.py` in [private Files](diagram-editors-dev.md)
with `--example orders` and `--example request`. Use both appearances with
a separate external `--output-dir` each time. The script requires actual
browser fill pixels in the rendered preview, inspects selected timeline
rows, compares saved bytes and checks one-step Undo. The shared
`scripts/diagram_builder_acceptance.py` also exercises `seq-return`,
`seq-order`, `seq-loop`, `seq-branch` and `seq-plantuml`.
