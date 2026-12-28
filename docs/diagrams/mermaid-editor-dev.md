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

The heading control checks the original document with Merman’s bounded
front matter parser. A title there may be absent from the family model.
Display the metadata heading when available and leave edits to Source
for metadata, ambiguous declarations and inline headers. This prevents a
second title from being inserted after the declaration.

[Requirements](mermaid-requirements-user.md) share source identities across
the relationship map, coverage view and matrix. [C4](mermaid-c4-user.md)
uses the architecture canvas with a Mermaid macro index. The
[radar chart](mermaid-radar-user.md) maps each score in the plot and table
back to its authored position or named axis. The
[treemap](mermaid-treemap-user.md) uses the indentation tree to resolve
a selected rectangle to a leaf or group. A divider gesture changes both
sides in a single edit and preserves their combined value.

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
