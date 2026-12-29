# Mermaid architecture editor

`clip-studios::text_editor::builder::topology` implements the shared drawing
surface for `architecture-beta`. The example and walkthrough are in
[Draw a service topology](mermaid-topology-user.md).

## Source ownership

The background index uses `little_clip_core::diagram::mermaid::capture` with
the pinned parser's `architecture` family. It requires complete semantic
facts. The typed model supplies the groups, services, junctions, edge ends
and alignment hints. The source index joins those objects to their declaration,
reference and field spans. This allows forward references, mixed indentation,
quoted letters, inline comments and CRLF.

A declaration ID and all its references are patched together. Deletion
requires a reference-free element or a single connection. Inline comments
survive removing their statement. Link edits use individual endpoint, side,
boundary and connector spans. Inserting a junction leaves the original
caption and incoming arrow on the first leg and moves the outgoing arrow
and terminal to the second. Each gesture proposes a single source revision
to the text session.

The shared capture budget is 256 KiB. The surface accepts up to 64 elements
including groups, 128 connections and 4096 source facts. It rejects ambiguous
field positions, unknown relationships and containment cycles. A refused
proposal leaves the original document available for correction in Source.

## Canvas and native output

Mermaid stores directional sockets and group membership. The editor packs
each group from the inside out, using actual descendant socket positions
to align siblings. Port constraints precede alignment hints. Detached
components pack separately. Routes retain straight port leads and compare
orthogonal elbows and channels against cards, headers and occupied runs.
Existing shared ports fan out to separate endpoints. New joins and reroutes
require an available side.

The shared diagram worker renders a proposal before it becomes editable
text. The editor also receives fresh preview geometry for an opened file.
The Merman SVG places the optional caption before each service icon.
The preview extracts the last child of `graph-0-architecture-service-*` to
keep long captions out of the icon bounds. The overlap check runs once per
immutable revision. It can offer an available opposite port, which the
user must select before a new edit is proposed. It does not predict
native caption or wire clearance.

## Verification

Run `cargo test -p clip-studios --lib -- builder::topology builder::starters architecture_geometry_tracks`.
Tests cover all sixteen side combinations, semantic renames, source
preservation, containment, renderer acceptance and overlap handling.

Build `clip-diagram-worker` and Files with the Files `docs` feature, then run
`python3 scripts/diagram_topology_acceptance.py --appearance dark --output-dir /tmp/topology-dark`.
Repeat with `--blank` to build a network from just the diagram header,
`--starter` to choose the example from a zero-byte file and
`--appearance light` for the other theme. Supply a fresh output directory
on each run. The private desktop checks saved bytes and shared Undo as well
as the service canvas, connection inspector and rendered result.
