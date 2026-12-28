# Mermaid editing

The shared diagram header reader skips front matter, comments and complete
directives while keeping byte offsets in the original draft. Clipboard
recognition and ambiguous `.mmd` paths require a distinctive header.
Explicit `.mermaid` files also accept an empty draft or unfinished source.
The [editor catalog](diagram-editors-dev.md) covers dispatch, background
jobs, guarded saves, the example picker and undo.

## Flowchart geometry and edits

The editor patches the parser's original byte ranges, then reparses and
checks the semantic change before publishing a draft. This keeps comments,
styles, metadata and other unrelated content intact. It resolves picks
against the exact semantic IDs on the current outlined SVG. If masks or
filters require raster painting, the bounded outlined tree still supplies
selection geometry. A pending Fit waits for a fresh frame. A picture from
an earlier revision cannot accept edits.

## Structured diagrams

See [Git history](mermaid-history-dev.md),
[block layouts](mermaid-blocks-dev.md),
[service topologies](mermaid-topology-dev.md) and
[Sankey flows](mermaid-sankey-dev.md) for their models and gestures.
Changing a structural drawing sends the proposed revision through its
parser and a native render before installing either the draft or the
geometry. Source edits remain available for unsupported statements.

The renderer recognizes an `architecture-beta` declaration using the same
header reader. The iterative service layout needs more work than the
constrained default even on a seven-service chain, so that family has a
one-million-unit layout work limit. All other limits and deadlines still
apply. The preview records icon bounds separately from the service caption
to distinguish overlapping services from labels that extend past a tile.

Run `scripts/diagram_mermaid_acceptance.py` in both appearances to exercise
real node selection, labels, links, sequence messages, source edits and the
blank-file picker. Its save and undo checks compare complete fixture bytes.
