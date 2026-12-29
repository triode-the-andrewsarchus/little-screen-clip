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

The selection worker checks a removal against the current source. A node
with exactly one incoming and one outgoing edge can offer **Bypass step**
when the endpoints are distinct and have no direct link. The edit splices
an inline chain or moves the surviving endpoint declaration into the kept
statement. It preserves a label on either side. The discarded edge must
match the parser's model of its bare operator. The edited model must match
the original after removing the step, its memberships and that one edge
and updating the retained endpoints. A stale selection loses its proof.
The Delete key never implicitly reconnects a route.

## State machines

Mermaid and PlantUML share the editable board, adjacency matrix and
transition inspector. A transition holds byte ranges for both endpoint
IDs, its event and the entire line. Each scope binds its initial dot and
final ring separately. Reconnecting preserves the existing arrow token,
event and any state whose last implicit declaration would disappear.
Insertion replaces the destination and adds two lines in the same edit.

The worker builds a reachability index from each explicit initial vertex.
Walk keeps up to 512 edge indices in the current revision. It resolves
parallel events by edge identity, highlights departures and routes clicks
to the walk while editing controls are hidden. Source changes discard the
walk. It evaluates no event expressions.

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
If tiles coincide the worker retries with alignment hints so paths and
group bounds move with the icons. The draft and its port names stay intact.

The C4 adapter routes against visible cards and boundary headings before
placing relationship labels. Sankey columns reserve label gutters while
preserving flow weights. Treemap captions and values fit their individual
clips using bundled font measurements. The worker loads only the bundled
Iconify packs and resolves supported mind-map CSS icon classes locally.

For `json`, `json-beta`, `yaml` and `yaml-beta`, the shared core data
parser requires an object or array within the source budget. YAML allows
one bounded document. Only validated, single-line JSON goes into the
native PlantUML data renderer. Those families use Source and preview.
Other Mermaid families keep the Merman parser and their normal surfaces.

See the [schedule](mermaid-gantt-dev.md), [mind map](mermaid-mindmap-dev.md)
and [planning board](mermaid-storyboard-dev.md) guides for their source
indices, drag handling and private acceptance cases.

Run `scripts/diagram_mermaid_acceptance.py` in both appearances to exercise
real node selection, labels, links, sequence messages, source edits and the
blank-file picker. Its save and undo checks compare complete fixture bytes.
