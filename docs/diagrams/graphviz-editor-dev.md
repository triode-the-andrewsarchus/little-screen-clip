# Graphviz editor internals

The [Graphviz walkthrough](graphviz-editor-user.md) exercises a record with
two named ports, a chain, two clusters and a cross-cluster connection in
[delivery.gv](../examples/diagrams/delivery.gv).

## One source index

`clip-studios::text_editor::builder::graph::dot` indexes a single graph in
the shared builder's background job. `clip_diagrams::diagram::graphviz_source`
exposes the renderer's pinned DOT lexer. A monotonic UTF-8 cursor translates
its physical line and scalar columns into exact byte positions, including
through BOMs, comments and escaped newlines. The original source remains
the document.

The index distinguishes a node's identifier, declarations, first reference,
explicit property ranges and inherited style at first reference. A subgraph
has its own node and edge defaults. Anonymous rank sets contribute members
without creating an extra cluster. Named groups and clusters get their own
headings after ordinary nodes in the shared board.

A chain or endpoint set shares one statement. Its segments keep individual
endpoints in native creation order. A nested endpoint set expands in node
sequence order. A split duplicates the original attribute lists onto each
segment and keeps endpoint spelling. Comments inside the options require a
manual split in Source. A move checks for declarations, local connections,
rank membership and compound endpoints before moving a member. Deleting an
edge can leave a bare declaration to retain its implicit endpoint.

A record caption has an independent span from its port key. The table
reader accepts bounded XML inside HTML labels for named cell ports. It
keeps rich markup opaque to text replacement. Local `headport` and
`tailport` attributes take precedence over endpoint notation, which takes
precedence over edge defaults. A reconnect that keeps the same port
replaces only the node identifier. Choosing a different field preserves
its compass point. Reversing swaps both endpoint spans and writes local
port overrides only where defaults or explicit options would otherwise
change the attachment. Arrow styles retain their roles. A named field
wins over a compass abbreviation. A collision during transfer requires
the user to choose a different compass point. A caption without a key
can never stand in for an explicit whole-node drop.

Rewiring, parsing and creation share the strict-pair check. A rewire skips
its own segment. An end with `lhead` or `ltail`, a shared middle endpoint
or an expanded endpoint set stays locked. A root connection can target
cluster members without redeclaring them. A connection inside a subgraph
must keep its new endpoint in the same scope. The Routes control changes
only the effective root `splines` token or appends a root assignment.

## Mapping native geometry

The disposable diagram worker performs native layout and keeps linked
images and shape files disabled. The preview retains SVG geometry and
bounded path traces under the `graph-0-` prefix. The model maps `nodeN`,
`edgeN` and `clustN` to one-based creation order, including a subgraph
number for each anonymous block. SVG paint order can differ considerably.
The same transform maps the fresh diagram to the camera, trace distances
and selection marks. While the worker updates an old frame it is paint-only.

Preflight selects `nop2` when every graph has a bounding box and finite
two-dimensional positions on all nodes, with no explicit layout. Partial
and mixed inputs retain normal layout. The worker requests `edgesfirst`
only if no graph specifies `outputorder`. For a single `sfdp` graph with
at least 512 nodes and `overlap=prism` or `overlap=false`, the default
`overlap_scaling=-16` starts the nodes farther apart to reduce the number
of overlap-removal passes. Specifying `overlap_scaling` or `overlap_shrink`
disables this default. A page between 12,000 and 49,152
points on its longer edge is scaled as a whole before SVG normalization.
The ordinary viewport limit then applies to the scaled page.

The DOT index supplies the same pair of editable ends in Artwork and Ports.
Artwork uses `Trace::connection_handles` with the authored first node as
the orientation hint. An end circle takes priority over its underlying
node. Dropping on a record or a node missing the previous field opens a
port chooser. Escape cancels before a pending choice can change source.
Both views submit `Gesture::Reconnect` against the same segment index.
The graph editors share the symbol palette and screen-space grip gestures.

If custom object IDs, layers or an unusable geometry map make those targets
unreliable, the editor uses the shared Ports canvas and separate preview.
Ports and Matrix retain the same node, field and edge indices. Every edit
is a candidate source revision. The shared builder requires a successful
reindex and native Graphviz check on that revision before publishing a
single undo step. It discards results superseded by a source change.

## Bounds and handoff to Source

- The index accepts 256 KiB, 16,384 tokens, 127 subgraphs and 16 nesting
  levels. A label can contain up to 16 KiB. Node and port identifiers are
  limited to 512 bytes.
- Design supports 64 nodes and 256 expanded links. The shared board takes
  up to 96 cards including headings. It supports 64 fields per record and
  512 fields across the diagram. HTML indexing stops at 4,096 XML nodes.
- Multiple graphs, reopened subgraphs, repeated strict edges, keyed edges,
  HTML node identifiers and concatenated strings use Source and Rendered.
  An unsupported document never becomes a partial, writable graph.

## Regression checks

Run `cargo test --locked -p clip-studios --lib -- builder::graph::dot`.
The native geometry case checks creation order and a real traced edge.
Build Files with its docs feature and the diagram worker first for the
private desktop checks.

```sh
python3 scripts/diagram_graphviz_acceptance.py --appearance light --output-dir /tmp/dot-light
python3 scripts/diagram_graphviz_acceptance.py --appearance dark --output-dir /tmp/dot-dark
python3 scripts/diagram_graphviz_acceptance.py --blank --appearance light --output-dir /tmp/dot-start
```

The private script checks real artwork, Escape during a held drag and
a pending port choice, chain splitting, reconnecting in both views,
reversal, routing, symbol selection, cluster assignment, a wide inspector,
guarded Save and byte-exact Undo. The shared builder script has
additional `--example graph`, `--example chain` and `--example matrix`
cases for [pipeline.gv](../examples/diagrams/pipeline.gv).
