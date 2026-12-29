# PlantUML activity editing

The activity surface is in `crates/clip-studios/src/text_editor/builder/activity.rs` and its child modules. It shares the diagram builder’s worker, camera, inspector, text history and validation path.

## Ownership and indexing

Dispatch checks up to 160 lines or 24 KiB for activity-specific syntax. The worker indexes a single revision of the modern, statement-oriented language. `Flow` holds steps in source order. Each step belongs to a path. Path zero is the document body. A decision owns its ordered arms, a parallel block owns its paths and a loop owns one body. A switch requires a case before any action.

A step keeps both the physical header and the full extent of the statement, including child blocks. Editable fields refer to original byte ranges. An omitted optional label has a zero-width insertion point and records how to spell its parentheses. The reader handles standalone comments, common metadata and attached notes without interpreting their contents as flow commands. Legacy transitions, unknown statements, ambiguous lanes and unmatched delimiters report a source-editing fallback.

The builder limits source to 256 KiB. The activity reader bounds the number of steps, nesting and branch fan-out. The map measures children before parents, then places columns and routes orthogonal connections. A path ending in a terminal contributes no return wire. The editable map shows control flow and lane assignments. The existing PlantUML renderer owns final typography, lane geometry and styling.

## Edits and validation

A plus represents a `Gap` with a path ID and position. Moving an action or nested block uses the shared complete-line move helper. A drop into the moving statement, before a start, or after a terminal is rejected. Exchanging sibling paths patches both bodies in the same revision while leaving their headers fixed. Lane switches inside the edited ranges prevent that operation.

The first lane declaration goes before the first instruction. Assigning a single action restores the previous lane for subsequent instructions. Lane renames update all matching name ranges. Action colors are written as trailing stereotypes such as `<<#A9D7FF>>` because the bundled worker ignores the deprecated prefix syntax.

Each gesture produces one proposed source revision. An optional focus anchor carries a byte offset and, for branches, the owner-relative arm index. The shared proposal worker reindexes and renders the draft before the session accepts it. A stale or failed proposal cannot publish a modified selection or file. No diagram-specific file writer or undo log is involved.

## Verification

Run `cargo test --locked -p clip-studios --lib -- builder::activity` for source, geometry and native-render fixtures. Build Files with `cargo build --locked -p clip-file-manager --features docs`. Run `python3 scripts/diagram_activity_acceptance.py --appearance dark --output-dir /tmp/activity-dark` and repeat with `--appearance light` and a fresh output directory. The private desktop script checks rendered pixels, native gestures, exact saved source and one-step undo. It uses its own copy of the [sample](../examples/diagrams/activity.puml).

See [the activity guide](plantuml-activity-user.md) for the gesture vocabulary.
