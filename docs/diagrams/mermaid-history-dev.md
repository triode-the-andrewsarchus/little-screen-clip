# Mermaid Git history editor

The [Git history surface](../../crates/clip-studios/src/text_editor/builder/history.rs)
owns ephemeral selection and drags for a single source revision. It has no
Git repository access. The shared text session owns parsing jobs, undo,
preview scheduling and file operations.

## Source correspondence

[Source indexing](../../crates/clip-studios/src/text_editor/builder/history/source.rs)
calls the existing bounded `little_clip_core::diagram::mermaid::capture`
once per revision. The typed model supplies ordered lanes, commit kinds,
sequence numbers, IDs and parents. Editor facts supply field ranges in the
original bytes. The index checks that each gap contains the expected field
prefix and each line ends in whitespace or a comment. Metadata spans exclude
title and accessibility text from command indexing.

A branch inherits the current tip at declaration. The sole branch without
a declaration is the configured main branch, regardless of its name or
position. Replay checks both parents against the canonical model and also
checks the final active branch. Keep this distinction when changing
selection or deletion rules. An empty lane can still depend on a commit.

Automatic commit IDs vary between parses. A commit selection therefore uses
its source sequence number. A branch selection uses the name, since adding
a branch can change lane order. A cherry-pick's `id` refers to its source.
It never identifies the pick itself.

## Timeline geometry

The [timeline](../../crates/clip-studios/src/text_editor/builder/history/plot.rs)
uses the same column pitch and pinned label bounds for drawing and hit testing.
Fitting more commits compresses the columns before scaling the whole canvas.
Forks sharing a base fan out in the gutter. Long cherry-pick traces leave
their origin diagonally and travel between lanes. A background stroke
separates crossings where no connection exists.

## Edit boundaries

[Patch generation](../../crates/clip-studios/src/text_editor/builder/history/edit.rs)
updates named branch and commit references together. Inserting a historical
fork restores the previous checkout before replaying later commands. A pick
can give an anonymous commit and merge parent explicit IDs in the same
proposal. Moving lanes patches only the branch order fields. Existing
rank slots are reused and ties are resolved according to declaration order.
Deletion retains an inline comment on its own line. The shared
proposal worker reparses and renders the draft before publishing it.

Graphical editing accepts one command per line and requires unambiguous
source spans. Limits are 384 commits, 48 branches, 4096 symbols and 24 tags
on one commit, within the shared 256 KiB capture budget. Ambiguous inputs
stay available in Source.

## Verification

Run `cargo test -p clip-studios --lib -- builder::history builder::starters`.
The focused tests render edited samples, check parent relationships and
verify byte preservation across comments, CRLF, quoted references, custom
branch order and multiple tags.

For the native gesture checks, build Files with its `docs` feature and run
`python3 scripts/diagram_history_acceptance.py --appearance dark --output-dir /tmp/history-dark`.
Repeat with a fresh output directory and `--appearance light`. The private
desktop uses a disposable copy of
[Release branches](../examples/diagrams/changes.mermaid).
