# BlockDiag and ActDiag editing internals

[Try the editor](blockdiag-editor-user.md) with both bundled inputs. Its
**Artwork**, structural view and **Matrix** address the same source index.
The parser and the native engine run through the existing diagram workers.
The UI only plans bounded patches. Validation renders a proposed revision
before publishing the new source and selection.

## Recovering targets from the real layout

`clip-diagrams/src/diagram/blockdiag/artwork.py` wraps the bundled drawer's
commands. It enqueues transparent SVG groups for a node, an ordered edge,
its caption, a group body and its heading. The underlying engine still
performs the common line-jump pass. A lane starts at its header rectangle
and ends at the frame baseline. Repeated or coincident boxes do not guess
a source target. The other BlockDiag-family renderers use their original
drawing path.

Each key is bounded UTF-8 encoded as hexadecimal. The shared compositor adds
`graph-0-` to trusted `bd-` targets. The adapter limits its work to 64
nodes, 32 areas, 256 links, 128 bytes per identifier and 64 KiB of IDs.
An anonymous area can use a direct member's ID. The Rust reader resolves
that member through indexed ownership, never through a visible label or
substring search. Native traces and caption bounds come from the same SVG
tree and view transform as the image. A stale frame cannot receive hits.
Ambiguous pairs stay accessible through the connection list or matrix.

## Source operations

- The **Spacing** menu reads the last root assignment for `span_width`,
  `span_height` and `shadow_style`. Changes stay in the menu until Apply.
  A single patch updates the affected values in place, keeps their quotes
  and appends missing settings to the root section. The native layout
  tests check both languages honor the new settings after the last node.
- `graph/block` reads the existing `blocks::Document` ranges. The index
  distinguishes declarations, explicit group attributes, inherited lanes,
  shared statements and edges. Quoted and bare spellings of an identifier
  resolve to the same item. Original tokens remain available for patches.
- ActDiag assigns otherwise unowned tasks from earlier resolved parents in
  textual edge order. A reverse arrow changes the direction displayed by
  the inspector, while the renderer still uses the written pair for layout.
- A group move preserves an independent label or style declaration.
  Operations involving multiple owners or an entire shared declaration
  require Source. Sibling order changes exchange complete section spans,
  including child groups. The structural view keeps empty areas visible.
- Reconnecting or removing a link preserves otherwise implicit endpoints.
  Inserting a step changes only the chosen operator and adds a declaration.
  Splitting a chain copies the original option suffix for each pair,
  checks output growth and declines to relocate internal comments.
- D2 and this family share a node palette, connection defaults, inspector
  controls, keyboard navigation and assignment feedback. Their syntax and
  membership rules stay in their respective source adapters.

## Verification

Run `cargo test -p clip-diagrams --lib -- diagram::blockdiag` and
`cargo test -p clip-studios --lib -- builder::graph`. The worker tests
compare pixels with and without semantic groups, including crossing lines.
The editor tests check geometry, quoted identifiers, classes of membership,
line endings, arrow direction, nesting and all palette symbols.

Build the [private Files acceptance harness](diagram-editors-dev.md) and
run `scripts/diagram_blockdiag_acceptance.py` once for each of
`--example pipeline` and `--example review` with both `--appearance dark`
and `--appearance light`. Use a fresh external `--output-dir` for each run.
These cases inspect captured output, compare saved bytes, then verify that
one Undo and Save restores the exact original file. The shared
`scripts/diagram_builder_acceptance.py` covers lane order and structural
drops.
