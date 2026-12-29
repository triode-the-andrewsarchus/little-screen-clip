# Diagram editor implementation

The catalog lives in [Graphical diagram editors](diagram-editors-user.md).
Files and Workbench share the same `clip-studios` text session. Each tool
produces an in-memory draft. Disk identity, conflict checks, deferred saves
and undo remain with the session.

## Workbench routing

Quick Palette discovery runs the bounded snippet detector on its worker.
File hints use the existing UTF-8 sample from the text check, so a diagram
button adds no extra file read. The clipboard selection owns the result.
Recognized diagrams take precedence over the spreadsheet heuristic.
Named Pikchr shapes need a connection statement. The clipboard detector
checks for a named Ditaa fill token inside a closed frame before testing
for a plain SvgBob drawing. Both rules leave ambiguous text alone.

For a `.diag` file, the detector checks for a named dialect first. Only
files with the shared `diagram` header or a bare body use syntax clues from
the first 32 KiB. The detector masks quoted labels and comments and leaves
a single ambiguous arrow unclassified. The `.bob` drawing check also
accepts a leading wire and several rows of drawing characters. Both
extensions keep the stricter rules for clipboard text. Structurizr workspaces
can set `!identifiers` before the first model or view.

Quick Palette offers a format choice for unrecognized text or Markdown
that passes the same snippet limits. The discovery worker excludes file
paths. The popup belongs to the current card and lists the editor formats
in the starter catalog. A selection travels through the normal text load job
and creates an unsaved session with the chosen extension. Bare HDL remains
code unless the user chooses Symbolator.

The load worker checks the actual preview with `Format::from_source_path`
before promoting it to a modal text session. This distinguishes Mermaid
from Markdown in `.mmd` files and leaves ordinary JSON in the text viewer.
The session checks a complete file snapshot against the preview before
enabling edits and preserves the original UTF-8 BOM on save. Workbench
delegates the close prompt to the modal session. Files owns its tab prompts.

## Empty files

An explicit diagram format and a whitespace-only draft enable the starter
picker in Diagram mode. The original bytes stay in the session until a
choice is made. The picker yields to an active source editor so selecting
all and retyping a document cannot cause a mode change. Cards use small
local illustrations, with the shared harness thumbnails for connectors.
The highlighted example alone uses the session's cancellable native preview.
The picker hides obsolete frames, releases the preview on narrow screens
with multiple cards and reuses the selected preview when opening a drawing.
A choice clears incompatible editor state and goes through the usual
graphical undo path. Starter tests parse the examples with their owning
adapters and check the native preview of each exact source.

## Source ownership

The design view indexes one immutable revision on the bounded background
queue. A revision change drops the task and the index together. The controls
become available after the replacement arrives. Hiding a session cancels
pending indexing. The preview uses its existing worker, debounce and stale
image handling independently. Mermaid flowcharts, D2, Graphviz, Lini, TikZ
and Pikchr use current rendered geometry for picking. A stale picture
never supplies node coordinates for an edit.

The shared builder switches to one pane at a time if the available width
is below 760 points or the height is below 344 points. Canvas, inspector,
rendered output and source share a single selection, draft and undo history.
Expanding the window restores the split while keeping an open source editor
active. Character grids and chart designers have their own controls.
Chart fields still need a visible preview as a drop target.

The shared camera draws an overview when part of the diagram falls
outside the canvas. Excalidraw and Mermaid flowcharts reuse the last
accepted preview texture. Structured boards paint the card bounds.
The camera maps the pointer through the original paper bounds in double
precision and leaves the zoom unchanged. Capturing input before painting
keeps the marker and canvas together, including on the release frame.
An automatic fit tracks the last canvas size. After a resize the camera
waits for current geometry before fitting again. Zooming, panning or
choosing 1:1 keeps the manual view until the next Fit.

Mermaid drawing surfaces, including [Git history](mermaid-history-dev.md),
[service topology](mermaid-topology-dev.md), [block diagrams](mermaid-blocks-dev.md)
and [Sankey flows](mermaid-sankey-dev.md), check each proposed revision
through the native renderer. The same check covers all structural surfaces,
including [PlantUML activity](plantuml-activity-dev.md), PlantUML states and
architecture, Structurizr and [WaveDrom](wavedrom-editing-dev.md). UMLet
validates through the indexed XML so editing works without the renderer
companion. Character grids allow unfinished strokes. The background
validation task uses the same ten-second budget as a preview. A full queue can retry admission for
four seconds. The outer timeout covers the entire proposal, including
admission, and a late result cannot publish over a newer draft. The session
reuses the checked image when the edit succeeds. Escape cancels a held
canvas gesture or an armed connection before the host can close the file.
Surfaces with pending actions declare when they own Escape. Keyboard
canvases lock arrow keys to the focused widget while navigating cells.
Use `clip_ui::ui_ext::drag_position` for the final point of a drag. The
pointer may already have moved or clicked elsewhere in the release frame.
`drag_held` reports whether a captured drag is still active across frames.

For statement-oriented formats, the index records the trimmed token offset
and the original line range separately. Label replacement keeps the line
ending. Whole-line operations target recognized standalone statements.
Chained graph links can be inspected. The editor leaves their removal to
Source. Sequence message swaps require adjacent statements so they cannot
cross comments or control blocks. These indexes recognize subsets of each
language. They do not validate an arbitrary document or promise that every
edit is semantically compatible with its surrounding source.

The working graph in `text_editor/builder/canvas` maps semantic nodes,
rows and links into world coordinates once per source revision. Ports
identify a node and an optional row. Picks and gestures go back to the
format adapter. Reordering a sequence moves complete message statements
and retains their line endings. The [Graphviz adapter](graphviz-editor-dev.md)
shares an index across native artwork, port views and the matrix. The
editor only picks fresh artwork. If a valid document exceeds what its
editor can index, the preview remains available alongside Source.

Matrix rows and columns use the same endpoint identities as the graph.
The sparse index keeps all link indices for each pair in source order.
Undirected edges appear in both directions with one underlying identity.
Headers and cells use a common viewport transform to keep picks aligned
while scrolling. Only the visible range is painted.

The [D2 adapter](d2-editor-dev.md) reads original UTF-8 ranges through
`clip_diagrams::diagram::d2_source`. Only parsing runs during indexing.
It skips imports, wildcard rules, indexed styles and separate boards.
Key paths resolve relative to the owning map. Quoted dotted keys are
single components. A second pass turns children of classes and SQL tables
into rows and remaps both ends of existing links. Arrow operators have
separate ranges on a chain. Captions and styles have statement scope.
The inspector only offers removal for independent statements.

The [sequence timeline](sequence-editor-dev.md) indexes participant references separately from
visible events. Mermaid and PlantUML track explicit activation markers.
SeqDiag visits forward calls before nested blocks and reverse messages
on the way out. A single statement can produce several visible arrows.
Only independent lines have movement ranges. A paired return writes to
the return option while the request writes to the label option. Changing
implicit column order materializes the participant declarations in one
edit. Grouped participants retain the native column order. Notes, control
bands, messages and sticky headers share the same scroll and hit geometry.
The worker validates the resulting draft against its native renderer.

The [BlockDiag and ActDiag editors](blockdiag-editor-dev.md) bind native
artwork to a bounded index of statements, groups, lanes and node references.
The statement that establishes membership can differ from the one that sets
appearance. The structural view keeps empty lanes and headings addressable
when the engine has no matching artwork.

The [architecture editor](architecture-editor-dev.md) shares the graph
canvas and matrix across Structurizr, PlantUML and C4. Model declarations
and view membership have separate source ranges. A view key selects the
projection and its camera. Requests bind to specific model relationships,
and deployment edits retain the environment and host. The adapter declines
changes when a model ID or a statement cannot be resolved uniquely.

The [schema editor](schema-editor-dev.md) shares a card surface across class,
entity and network diagrams. DBML parsing and column resolution live in `clip_diagrams::diagram::dbml_source`.
The DOT emitter and design index use the same ordered pairs, including inline
references, aliases and composite keys. Only the disposable renderer invokes
the drawing engine. The editor uses the existing Erd parser for token spans.
A card edit is checked on the background queue against its source revision.
The shared text session holds Save and Undo until the proposal succeeds.
Failed checks retain the last valid drawing and discard deferred actions for
the rejected change. Navigating away can cancel indexing, while an accepted
proposal remains owned by the session.

The [chart index](vega-editor-dev.md) borrows JSON values to locate exact source spans, including
escaped keys. It rejects ambiguous duplicate keys. Each supported layer
resolves its own dataset, calculated fields and inherited encodings. A
field drag carries the identity of one layer in one revision. The chart
and preview targets use the same binding rules. A Vega mark and its private
scale change in a single proposal. A Vega-Lite override copies inherited
properties locally. The background check verifies JSON and reindexes the
result. The native renderer remains responsible for chart semantics.

The [XML layout editor](layout-editor-dev.md) maps authored shapes, groups
and routes back to their source spans. The worker repacks the edited
draw.io page and verifies the new document before it can enter Undo.

The character canvas reads Unicode scalar cells. GoAT and svgbob allow
up to 256 columns or rows within a 32,768-cell budget. Ditaa keeps its
256 × 128 limit and excludes the header and footer from the grid.
A drag previews sparse replacements against the original grid. Only the
affected rows are written, retaining their own line terminators.

A box move can trace simple strokes from each wall to a terminal or the
next box. Automatic routing searches vacant cells with a bend penalty and
a shared 4096-cell budget per gesture update. Existing strokes are cleared
only in the preview until every replacement path is available. Shared
borders and ambiguous junctions require an explicit cell edit.

To offer a connection for direct editing, the index must trace it from
both boxes and find the same cells in reverse order. The selected end
can move to another independent box while its opposite port stays fixed.
The grid previews a replacement path against the vacated cells. A style
change keeps the route and its interior characters when changing tips.

The rack grows up from unit one. Mermaid packets and WaveDrom registers
share bit grid projection, hit testing and drag gestures. The Mermaid
adapter reads packet configuration from the same parse as the field ranges
and preserves comments when editing or reordering fields.

The dedicated Mermaid flowchart editor reparses and verifies each change
on its worker. Insertion, bypass, reconnection and linked steps each publish
one undo transaction. The validated model retains the same source allocation
as its revision. The renderer supplies flattened strokes for link picking.

[Excalidraw](excalidraw-editing-dev.md) measures wrapped labels on the edit
worker and computes offsets for each selected shape and its labels before
updating connected arrows.

Mermaid schedules and states use the layout-free parser exposed through
`clip_diagrams::diagram::mermaid_source`. The state index checks endpoints
and parent scopes before enabling local edits. The [Gantt schedule](mermaid-gantt-dev.md) uses resolved dates to
place bars and keeps source ranges for task flags and each comma-delimited
field. The native calendar adapter supplies a default ISO date format and
resolves groups of forward references for both the index and the SVG worker.
The saved text retains the authored order of dependency IDs.

[Mind maps](mermaid-mindmap-dev.md) use the parsed tree to link topics and their source lines.
Pie charts and quadrant charts use the same bounded semantic
capture as the flowchart tool. The worker pairs parsed entries with their
original source spans. A branch move changes indentation relative to the
new parent and rejects moves into descendants. A pie divider patches two
values together. Point drags preserve the pointer offset and invert Y
between the display and Mermaid coordinate systems. The inspector uses
source indices so that overlapping points remain individually selectable.

The XY chart index checks each bracketed payload against the typed series.
It keeps the numeric span separate from the span that includes an optional
point label. This lets a drag change a single value and a column reorder
keep labels with their values. The chart shares numeric scaling with
the Vega and pie editors. Whole-number series accept fractional values via
Shift or the inspector. The shared diagram title control updates a single
matching title after the Mermaid header and leaves front matter alone.

The [storyboard index](mermaid-storyboard-dev.md) pairs original-source symbols with Kanban nodes and
with journey and timeline section occurrences. It keeps card metadata and
multiline event blocks intact when moving whole items. Never index a CRLF
file using a location computed against normalized line endings. The editor
uses the original symbol ranges, including for implicit card IDs.

The native Mermaid SVG adapter permits glyph overhang in generated HTML
label fallback viewports. Approximate text metrics can otherwise cut the
edges of the bundled glyphs after outlining. Standalone SVG crops and
explicit clip paths still apply.

## Lini selection and placement

`clip-diagrams::diagram::lini` verifies the highlighter's lossless text runs
against the original bytes. It masks comments and quoted punctuation, pairs
style and child scopes, and indexes identity bars, link operators, inline
properties and labels. Qualified paths include the enclosing groups.
The native compiler's SVG supplies matching node IDs and endpoint paths.
The index annotates unambiguous matches with numeric source offsets. Explicit
and inferred nodes, cross-scope links and fan-out share a single matrix and
canvas selection. Re-indexing and a checked render happen before accepting a
change. Unrecognized constructs keep their authored text and native output.

Lini, Pikchr and TikZ share the figure camera and stroke hit tests. Lini
uses downward-positive pixel offsets. Moving a shape translates its retained
group while the pointer is down. The compiler reroutes links on release.
The SVG backend compiles opaque rectangular luminance knockouts into disjoint
clip regions on the worker, keeping label gaps clear during vector zoom.
Other masks continue to use the renderer's raster output.

## Pikchr selection and placement

The desktop index lexes a bounded, flat revision without expanding macros.
It records class-token byte spans, literal operands and references. The
disposable native renderer maps the same spans to SVG groups in layer
order. It uses the pinned engine's per-object diagnostic boundaries and
a final invisible origin marker. The marker and all diagnostic output
are stripped before SVG parsing. Only numeric spans, sizes, centers, paint
order and the view transform reach the picker. Unmatched groups, nested
blocks and user-defined debug output retain the ordinary render path.

TikZ and Pikchr use the same plane, trace picking, camera, unit-preserving
literal edits and background validation. The proposal worker renders the
draft and prepares its display data. The session accepts it only if the
original revision still matches. The next matching view consumes that
result directly. Undo or navigation can discard the prepared frame.

Implicit chains remain automatic until placement. Pinning records the
rendered centers, allocates unused names and places the links after all
endpoints. A new indirect connection uses literal waypoints between named
ends. Tests compare the annotated and ordinary PNGs and check the saved
operands after moving, resizing, rerouting and reversing paths.

## TikZ selection and placement

Within the builder source budget Tikra emits parts. The diagram adapter
translates inclusive Unicode source locations to UTF-8 byte ranges including
any leading BOM, then tags the groups and picture origin before composition.
Only numeric ids survive into the outlined SVG. The vector worker flattens
bounded picking traces for these groups. A fresh frame, the figure origin
and the current camera determine the transformation in both directions.
Old frames can be painted during a render but cannot receive gestures.

The editor scans balanced groups and comments without evaluating TeX. It
matches only complete statements to rendered groups. Numeric operands keep
their units, and nested scales and translations are inverted before patching
a point. The inspector and rim handles use the same dimension patches for
literal circle and ellipse radii. They leave computed values, preset sizes
and conflicting keys alone. The named-node view uses the same operands.
The connection handles use the projected stroke ends, as in Mermaid.
Dropping one on a named node changes only that reference and anchor.
Routing samples candidate
curves against visible boxes and existing links between the same pair.
The render helper also supplies the existing Mathra fallback faces for
non-ASCII labels. See [the renderer adaptations](../../vendor/tikra/ADAPTATIONS.md).

## Rack, bit and byte layout

The `slots` surface shares cell geometry for picking, rulers and drag
feedback. A gesture proposes an insertion, new extent, shared boundary
or swap. The inspector and the canvas check the proposal against the same
occupancy and row rules. A completed gesture patches the source once.
Rendering must accept that revision before it enters history.

- RackDiag and PacketDiag resolve declared and automatic ranges from
  `blocks::Document`. A move that would shift a following automatic entry
  gives that entry its old address. Rack indices are one-based in source.
  Numbering direction changes the cell transform, never the addresses.
- Bytefield resolves literal calls and styles without evaluating the
  program. Reflow walks the sequence, including vector runs and label space
  around a gap. Numeric inputs keep their original radix. Edits override
  inherited attributes locally. Unknown drawing calls stay in Source.

## Symbolator pin selection

The [Symbolator worker](symbolator-editing-dev.md) tags rendered pages, section rectangles and pin
groups in NuCanvas. A pin key includes the compositor page number, role,
direction and hex-encoded name. The inspector uses an independent index of
declaration spans in the current revision. Both indexes must agree on the
pin and parameter sets before a new drawing can receive gestures or a
proposed edit can enter history. The camera uses the active page bounds
and hit tests map the complete SVG into the same coordinate space.

The index masks strings and comments without moving offsets. It recognizes
ANSI module headers, entities and component declarations. Edits split shared
declarations only when necessary and preserve surrounding text. Matching a
name outside its declaration locks rename and removal. This guard is
conservative across the file. Keep the extraction notice visible because
neither index resolves the implementation. See the
[engine notes](symbolator-research-dev.md) for parser limitations.

## Preview compatibility

Core checks the Mermaid header before routing a source file. A recognized
header may still produce a worker diagnostic for syntax outside the bundled
engine. Only files with a `.bob` extension get the broader circuit and
gallery check. Clipboard detection keeps its stricter signature.

The worker fits Mermaid radar and tree labels to ink, restores deep mind-map
branches when the engine emits negative stroke widths, and retries
coincident architecture services with native alignment hints. The
[Mermaid renderer](mermaid-editor-dev.md) uses local icons and separate
layout adjustments for C4, Sankey and treemaps. Pikchr HTML
entities are decoded in the generated SVG so input byte ranges stay valid.
TikZ reports empty output when unsupported commands leave no drawable marks.

ActDiag numbers unnamed lanes. RackDiag excludes trailing comments from
unquoted equipment names. Symbolator admits complete Verilog timescale,
resetall and simple default_nettype lines without running a preprocessor.
Vega runs bounded layout timers and resolves verified gallery data in the
[offline worker](vega-research-dev.md).

The D2, WireViz and Excalidraw workers share an optional
[picture registry](diagram-editors-user.md#offline-pictures).
`pinned_images` reads a private, bounded index with `DocumentResources`.
Exact source keys select digest filenames. A matching SHA-256 must be
verified before decoding. PNG, JPEG and WebP share the existing image
limits and are re-encoded as PNG. The registry does no network access
and accepts no document-provided filesystem paths.

PlantUML splits complete diagrams before rendering, including a standalone
NWDiag body handled by the existing network renderer. Its bundled resolver
supplies C4, Office and ArchiMate symbols. The canonical C4 repository's
raw master URLs serve only as exact aliases for bundled macros. Other files
and URLs remain inaccessible. The native renderer draws table cells and
sprites in legends, timing messages, state notes and map ports before the
common compositor fits the page. Each block's `skinparam monochrome true`
maps vector paints, gradient stops, text and backgrounds to gray at export
while preserving opacity. Embedded bitmap pixels retain their own colors.

## Verification

Run `cargo test -p clip-studios --lib text_editor` for fixture edits and
native render checks. Run `cargo test -p little-clip-core --lib diagram`
for the semantic model tests. The acceptance scripts below take
`--appearance dark` or `--appearance light` and an unused `--output-dir`.
They launch Files in the private Weston/Niri harness and check saved bytes
and Undo on owned fixture copies.

- `scripts/diagram_strip_acceptance.py` checks WaveDrom and Mermaid rows
  and the fallback for invalid input. `scripts/diagram_schema_acceptance.py`
  checks the enlarged preview against its original strip, then opens the
  diagram and its Markdown example. To isolate a family, pass an option
  such as `--family tikz`.
- `scripts/diagram_wireviz_acceptance.py` checks the harness strip, pin
  names, shield references, conductor colors, zoom and the Markdown view.
- `scripts/diagram_mermaid_acceptance.py` exercises flowchart labels,
  node creation, connections by click and drag, and sequence editing across
  source and timeline views. It also starts a diagram by keyboard, saves
  it, then restores the exact empty file.
- `scripts/diagram_flowchart_acceptance.py` exercises search, link picking,
  stroke changes, reversal, a handle drag, insertion of a decision and
  previewing a bypass before joining two links.
  `--starter` checks the Order routing example in an empty file.
- `scripts/diagram_packet_acceptance.py` checks wrapped Mermaid packet
  fields, keyboard sizing and configuration edits.
- `scripts/diagram_graphviz_acceptance.py` and
  `scripts/diagram_layout_acceptance.py` cover DOT artwork and XML layouts.
- `scripts/diagram_c4_acceptance.py` checks Mermaid C4 boundaries,
  relationships, layout and styles.
- `scripts/diagram_requirements_acceptance.py` follows the same relationship
  through the requirement map, coverage, matrix and source.
- `scripts/diagram_radar_acceptance.py` checks score edits, reordering,
  series changes and keyboard navigation.
- `scripts/diagram_treemap_acceptance.py` checks dividers, proportional
  changes, nesting, branch moves and exact undo.
- `scripts/diagram_topology_acceptance.py` checks ports, junctions,
  boundaries and resolving collisions on the native service drawing.
- `scripts/diagram_block_grid_acceptance.py` covers moving blocks,
  wrapping groups, editing spans and splitting a connection.
- `scripts/diagram_sankey_acceptance.py` checks flow thickness, balances,
  rewiring, search and cancellation.
- `scripts/diagram_history_acceptance.py` checks branch gestures, merge parents
  and the jump to the original statement.
- `scripts/diagram_activity_acceptance.py` checks nested paths, decisions,
  swimlanes and reordering with the pointer and keyboard.
- `scripts/diagram_timing_acceptance.py` checks timing gestures, register maps
  and logic connections.
- `scripts/diagram_harness_acceptance.py` checks conductor selection, clear
  routes, blocked moves and project metadata.
- `scripts/diagram_state_acceptance.py` checks state transitions, insertion,
  read-only navigation and Undo for Mermaid and PlantUML.
- `scripts/diagram_gantt_acceptance.py` checks task placement, dependency
  forecasts and the working week.
- `scripts/diagram_mindmap_acceptance.py` checks branch focus, keyboard
  entry and annotated topics.
- `scripts/diagram_storyboard_acceptance.py` checks board creation, timeline
  event placement and journey scores at full and compact sizes.
- `scripts/diagram_sequence_acceptance.py` checks participant selection,
  message placement, paired calls and keyboard navigation.
- `scripts/diagram_ports_acceptance.py` checks port width gestures, name
  changes, section edits and the scope of shared declarations.
- `scripts/diagram_figure_acceptance.py` checks exact TikZ source and Undo
  for `anchors`, `compass`, `radii` and `numeric` with `--example`.
- `scripts/diagram_blockdiag_acceptance.py` checks steps, groups and lane
  assignment on native artwork.
- `scripts/diagram_architecture_acceptance.py` covers views, deployments,
  dynamic interactions, PlantUML components, use cases and C4.
- `scripts/diagram_character_acceptance.py` checks direction, endpoint
  drags, cancellation and stroke patterns on the grid and rendered output.
  Use `--example svgbob`, `--example goat` or `--example ditaa`.
- `scripts/diagram_schema_editor_acceptance.py` covers declarations,
  members, cross-table keys, endpoint picking and relationship editing.
- `scripts/diagram_builder_acceptance.py --help` lists the cases available
  with `--example`. For Symbolator use `symbolator`, `symbolator-swap`,
  `symbolator-split` and `symbolator-section` to check both kinds of drag,
  one pin of a shared declaration and a section fill.
- Use the same builder script with `rack`, `rack-height`, `rack-move`,
  `packet`, `packet-field`, `packet-split`, `bytefield`, `byte-swap`
  and `byte-hex` for cell, group and boundary edits.
