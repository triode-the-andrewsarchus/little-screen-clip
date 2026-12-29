# WaveDrom graphical editing

The [Wave editor](../../crates/clip-studios/src/text_editor/builder/wave.rs)
uses the shared drawing surface, inspector and source session. The builder
worker calls [wavejson::for_edit](../../crates/little-clip-core/src/diagram/wavejson.rs)
to index one immutable revision. It selects one of `signal`, `reg` or
`assign`. The existing diagram worker and bundled WaveDrom engine render
the final artwork. The editor owns only interaction geometry.

## Source correspondence

The ordinary bounded parser supplies semantic values. The
[syntax index](../../crates/little-clip-core/src/diagram/wavejson/syntax.rs)
uses the concrete parser from the same JSON5 dependency. It verifies an
exact round trip, accounts for BOM and trivia in byte offsets, and rejects
duplicate keys. Field values, array items and separators have separate
ranges. Proposals compare the current source with the indexed revision and
patch disjoint ranges. Splices preserve unaffected comments, line endings,
quote styles, extensions and trailing commas.

A drag produces local geometry until release. A single proposal may change
several literals. The [shared validation worker](../../crates/clip-studios/src/text_editor/builder/validation.rs)
checks a fresh index and the canonical render before committing a graphical
edit. The replacement surface restores its selection from the shared view.
Source history, cancellation, preview scheduling and guarded saves stay in
the host's existing text session.

## Signal coordinates and edits

[Timing](../../crates/little-clip-core/src/diagram/wavejson/timing.rs)
keeps a declaration path for each wave and reserves marker IDs even on
spacers and unresolved links. The [sheet](../../crates/clip-studios/src/text_editor/builder/wave/sheet.rs)
uses a pinned gutter, a common cycle ruler and per-track transforms for
drawing, hit tests and snapping. Cell `i` begins at
`i * period - phase / hscale`, relative to the displayed starting tick.
The editor includes pre-roll. The worker controls the printed crop.

Each explicit bus cell owns a data label. A paint stroke restores the
following hold if its original state would otherwise change. An interval
edit changes only the run head. Moving a boundary preserves label order.
Changes to the bus count patch the corresponding data slots, converting a
space-separated string to an array when needed for empty or multiword
labels. Rich or extra labels require Source when their association could
change. Marker motion and renaming keep link references intact. Inserting
or deleting time shifts the matching node string. A connected marker
prevents deletion.

## Register and assignment semantics

[Register editing](../../crates/little-clip-core/src/diagram/wavejson/register.rs)
uses half-open bit ranges, low field first. Display rows and flips are
invertible transforms. The [bit grid](../../crates/clip-studios/src/text_editor/builder/bit_grid.rs)
maps wrapped fragments and divider hits for both register maps and
[Mermaid packets](mermaid-packet-user.md). Moving a divider redistributes
the width of its two neighbors. Splitting retains the low field's original
object. The configured width, when present, bounds additions and individual
resizes.

[Assignment editing](../../crates/little-clip-core/src/diagram/wavejson/logic.rs)
indexes each operand by tree path. The studio reuses the common graph board.
Dropping a branch copies its source expression or refers to its output by
name. A connection cannot overwrite a formatted terminal. Renaming an
output updates its references together. A local probe memoizes one-bit
values per node and propagates unknowns through feedback and unsupported
operations. Switching an input never submits a source proposal.

## Bounds and verification

The shared WaveJSON parser accepts up to 256 KiB, 32,768 tokens, 64 nesting
levels, 256 top-level items, 256 signal lanes and 8,192 waveform characters
in total. The editor limits plain edge sets to 512, register maps to 4,096
bits and 64 rows, and logic trees to 128 nodes across all outputs.

Run the focused model and native input tests, then exercise Files with the
[private desktop script](../../scripts/diagram_timing_acceptance.py).
Use a fresh output directory for each run. The script copies repository
examples, captures the editor, checks exact saved bytes and undoes each edit.
The second run starts with an empty `.wavejson` file, chooses the example
by name and verifies that one Undo restores the empty file.

```sh
cargo test --locked -p little-clip-core --lib -- diagram::wavejson
cargo test --locked -p clip-studios --lib -- text_editor::builder::wave
cargo build --locked -p clip-file-manager --features docs
out=$(mktemp -d)
for theme in light dark
do
    for figure in timing register logic
    do
        python3 scripts/diagram_timing_acceptance.py --appearance "$theme" \
            --figure "$figure" --output-dir "$out/$figure-$theme"
        python3 scripts/diagram_timing_acceptance.py --appearance "$theme" \
            --figure "$figure" --starter --output-dir "$out/$figure-$theme-blank"
    done
done
```

See [WaveDrom editing](wavedrom-editing-user.md) for the gesture walkthroughs.
