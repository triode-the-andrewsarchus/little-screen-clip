# Mermaid storyboard editor

[The board](../../crates/clip-studios/src/text_editor/builder/storyboard.rs)
holds one immutable source index and its selection, form and drag state.
The shared drawing surface provides the inspector and preview. A proposal
goes through the text session's background index and native rendering check
before a new source revision can replace the old one. The editor never
writes a file or launches its own worker.

## Model and source

[Source indexing](../../crates/clip-studios/src/text_editor/builder/storyboard/source.rs)
matches typed Mermaid tasks and Kanban nodes to symbol spans in the original
UTF-8 bytes. A section owns a contiguous range of item indices. Match by
occurrence, including for repeated period names. Kanban IDs must be unique
and each item must belong to the current column. The index limits are
64 sections, 256 items and 3,072 symbols. The interface allows adding
events up to 64 per period.

An unnamed leading section represents tasks before the first section
declaration. Its header has no source to rename or reorder. If no groups
exist at all, an empty placeholder presents the first-section input. It
cannot accept items. The first committed section occupies index zero.

[Edits](../../crates/clip-studios/src/text_editor/builder/storyboard/edits.rs)
use the smallest proven range. Moving a whole item uses its physical lines,
including multiline events. Reordering within a period permutes only event
labels. Moving between periods patches insertion and removal together.
A hash after a period name begins a comment. Putting the first event on a
continuation line keeps that comment out of the event text. Journey actor
insertion uses the score or people delimiter as its anchor, so any trailing
comment stays outside the field.

## Interaction

[Local controls](../../crates/clip-studios/src/text_editor/builder/storyboard/plot/actions.rs)
address the same indices as the inspector. The form holds its own text
until submission. The shared Escape handler cancels the form or a held
drag. Selection follows an accepted edit through the view's group or
field focus.

A card or event drop identifies a gap before removal. The destination
badge accounts for removal from the same list when showing the final
position. Section drops instead resolve the gap to the final section
index immediately. A drop next to the original item has no marker and
creates no edit. Releasing outside the visible board cannot target an
offscreen cell.

The Journey rating axis belongs to the viewport. Its rectangle masks
underlying steps during both painting and hit testing. A press inside a
face keeps the vertical offset from the face center. On a short chart a
click on its lower edge would otherwise reduce the score by one.

## Verification

Run `cargo test --locked -p clip-studios --lib -- builder::storyboard`.
Run [the private Files checks](../../scripts/diagram_storyboard_acceptance.py)
with each of `--case kanban`, `--case journey`, `--case timeline`,
`--case blank` and `--case narrow`, once per appearance. Use separate
output directories. These checks save owned fixtures, compare the exact
bytes and reverse each operation through the normal Undo command.
