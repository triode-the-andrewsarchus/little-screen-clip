---
title: Native diagram previews
tags: [Pikchr, SvgBob, Mermaid, Lini, Graphviz, D2, BPMN, WireViz]
---

# From source to preview

These diagrams also have standalone source files beside this document.
See the [graphical editor catalog](../../diagrams/diagram-editors-user.md) for supported gestures.

![Mermaid flowchart in List view](strip:graphs)

[Harness overview](harness-user.md) embeds the neighboring `harness.wireviz` example:
quoted pin identities, reversed parallel wiring, striped conductors and a
single-ended cable shield.

```pikchr
box "Source"; arrow; box "Native renderer"; arrow; box "Preview"
```

```svgbob
+----------+      +-----------------+      +-----------+
| Source   +----->| Native renderer +----->| Preview   |
+----------+      +-----------------+      +-----------+
```

```mermaid
flowchart LR
    Source[Source] --> Renderer[Native renderer]
    Renderer --> Preview[Preview]
```

```lini
{ direction: row; gap: 44; padding: 16 }
|box#source| "Source" { fill: --sky-wash; stroke: --sky-ink; color: --sky-ink }
|box#renderer| "Native renderer" { fill: --teal-wash; stroke: --teal-ink; color: --teal-ink }
|box#preview| "Preview" { fill: --purple-wash; stroke: --purple-ink; color: --purple-ink }
source -> renderer
renderer -> preview
```

```graphviz
digraph Preview {
    rankdir=LR;
    node [shape=box, style="rounded,filled", fontname="Helvetica", color="#00576a", fillcolor="#d1f4fc"];
    source [label="Source"];
    renderer [label="Native renderer", color="#006a61", fillcolor="#cdf7f0"];
    preview [label="Preview", color="#573790", fillcolor="#efe7ff"];
    source -> renderer -> preview;
}
```

[Native equation examples](math-user.md) exercise inline/display math, matrices,
emphasis, lists, quotes, literal dollars and source diagnostics.

```d2
direction: right
vars: { d2-config: { pad: 24 } }
source: Source { style: { fill: "#d1f4fc"; stroke: "#00576a" } }
compiler: Compile + layout { style: { fill: "#cdf7f0"; stroke: "#006a61" } }
scene: Native scene { style: { fill: "#efe7ff"; stroke: "#573790" } }
preview: Preview { style: { fill: "#fff1d7"; stroke: "#935f0b" } }
source -> compiler -> scene -> preview
```

## A process without authored layout

```bpmn
<definitions xmlns="http://www.omg.org/spec/BPMN/20100524/MODEL" id="review_definition" targetNamespace="urn:example">
 <process id="review"><startEvent id="start"/><userTask id="task" name="Review order"/><endEvent id="end"/>
  <sequenceFlow id="first" sourceRef="start" targetRef="task"/><sequenceFlow id="last" sourceRef="task" targetRef="end"/>
 </process>
</definitions>
```

`order.bpmn` also demonstrates authored coordinates and namespace-qualified colors.

## Clipboard sources

Copy a complete raw diagram from one of these code blocks to preview it on the
little screen, then open the captured text to edit its source with a live preview.
Distinctive Mermaid/DOT/BPMN headers, quoted Pikchr shapes, Lini declarations,
D2 direction headers with edges and closed SvgBob boxes are recognized. Ambiguous
edge-only D2 stays text; use a `.d2` file or Markdown fence to select that syntax.
Incomplete or failed inferred renders stay readable text on the little screen.
Use Copy source to publish edits, or Save As to create a new file in an existing
directory. Original clipboard bytes are retained until explicitly edited.

## Graphs and charts

- Reconnect the equation in the [TikZ pipeline](native-tikz.tikz) or
  resize the [circles and ellipse](gauges.tikz) using their rim handles.
  See [Draw on a TikZ figure](../../diagrams/diagram-editors-user.md#draw-on-a-tikz-figure).
- Insert a step in [Pipeline](pipeline.blockdiag) or move an activity in
  [Review](review.actdiag) with the [BlockDiag and ActDiag editors](../../diagrams/blockdiag-editor-user.md).
- Choose the members of a [workspace view](architecture.structurizr) or
  reorder [requests](requests.structurizr) in the
  [architecture editor](../../diagrams/architecture-editor-user.md).

- Try the [publishing whiteboard](publishing.excalidraw) to align a card
  between its neighbors with [Excalidraw guides](../../diagrams/excalidraw-editing-user.md).
- Drag a point in the [forecast range](weather-band.vl.json) or compare
  planned and actual [workshop hours](workshop.vega.json) with the
  [chart editor](../../diagrams/vega-editor-user.md).
- Connect named ports in the [delivery graph](delivery.gv) or change the
  [order routing flowchart](fulfillment.mermaid) by dropping a decision on
  an arrow.
- Try pages and swimlanes in the [release drawing](release.drawio) or
  adjust a route in the [dispatch process](dispatch.bpmn).
- Split, move or resize a field in the [packet header](datagram.mermaid).
- Try a directed [review loop](decision.gv) or an undirected [street
  network](network.gv). Select the same link in the graph and its matrix.
- Compare [orders and targets](orders.vl.json) across two Vega-Lite layers.
  For a scatter plot, open [routes](routes.vl.json).
- In Vega, [parcels](loads.vega.json) uses an area and a line for two
  measures on the same timeline.

## Mermaid layouts

- Navigate [Field study](field-study.mermaid) with the
  [mind map editor](../../diagrams/mermaid-mindmap-user.md). This example
  includes a named topic, a class, an icon and Markdown.
- Compare the [Mermaid recorder](recorder.mermaid) and its
  [PlantUML equivalent](recorder.puml). Select **Walk** and try the paths
  in the [state editor](../../diagrams/mermaid-editor-user.md).
- Move a task in the [shift handoff](shift-handoff.mermaid) to see the
  effect on the next few hours. The [spring release](spring-release.mermaid)
  uses milestones and skips weekends. Both open in the
  [schedule editor](../../diagrams/mermaid-gantt-user.md).

- Add a database to the [store model](c4.mermaid) in the
  [C4 editor](../../diagrams/mermaid-c4-user.md).
- Find a missing verification in the [breaker](requirements.mermaid) with
  the [requirements editor](../../diagrams/mermaid-requirements-user.md).
- Move a score in the [camera comparison](comparison.mermaid) with the
  [radar editor](../../diagrams/mermaid-radar-user.md).
- Open the [disk usage map](storage.mermaid) in the
  [treemap editor](../../diagrams/mermaid-treemap-user.md) and drag
  a divider to redistribute storage.

- Connect services by their side ports in [Service topology](services.mermaid).
  The [topology guide](../../diagrams/mermaid-topology-user.md) covers routing and groups.
- Move [blocks](blocks.mermaid) and change their spans with the
  [block grid editor](../../diagrams/mermaid-blocks-user.md).
- Trace [energy flows](energy.mermaid), edit a quantity and check the balance
  in the [Sankey editor](../../diagrams/mermaid-sankey-user.md).

## Branch history

Use [Release branches](changes.mermaid) to try a merge or a cherry-pick
in the [Mermaid Git history editor](../../diagrams/mermaid-history-user.md).

## Digital timing

Select a port in [Stream adapter](stream.symbolator.v) or switch between
the entities in [Audio interfaces](codec.symbolator.vhdl). The
[Symbolator guide](../../diagrams/symbolator-editing-user.md) covers bus
widths, names, sections and pin order.

```wavedrom
{signal:[{name:'clock',wave:'p.......'},{name:'data',wave:'x3..4..x',data:['Address','Payload']}]}
```

`spi.json5` demonstrates grouped lanes, event arrows and a heading. JSON/JSON5
files need a distinctive WaveJSON structure; ordinary JSON stays text. Explicit
`.wavejson` and `.wavedrom` files select the renderer even while source is invalid.
Register (`reg`) and logic (`assign`) figures also render.

Use the [Wave editor](../../diagrams/wavedrom-editing-user.md) to drag signal
transitions, change bus labels and link events. Try a grouped
[bus transfer](bus-handshake.wavejson), a [control register](control-register.wavejson)
or a [logic circuit](read-enable.wavejson). Each edit updates the same source
and has one Undo step.

## UML compartments

Compare the checkout model as [Mermaid classes](checkout-classes.mermaid),
[Mermaid entities](checkout-entities.mermaid) or [PlantUML](checkout-model.puml).
Select a member to inspect its type and the relationships between records.

[Nomnoml example](nomnoml-user.md) embeds `pipeline.nomnoml`. Both `.nomnoml` and
`.noml` open highlighted source with a live native preview. Classifiers,
compartments, nested diagrams and custom styles use the pinned upstream renderer
in the existing embedded interpreter. No browser or installed JavaScript runtime
is needed. Imports are refused visibly; mixed-script/custom-font layouts disclose
upstream estimated text metrics. Browser strips show the whole diagram height.

```nomnoml
#direction: right
[Source|+read()] -> [Worker|+render()]
[Worker] -> [Preview|+inspect()]
```

## Database schema

[DBML example](dbml-user.md) embeds `schema.dbml`. Tables, fields, enums, primary/index
keys and real column relationships use a native Rust parser and the existing
native Graphviz renderer. Expressions and defaults are inert text. `.dbml` files
open highlighted source/live preview; standalone strips show the whole schema.
Unsupported newer DBML constructs report errors, and metadata not drawn in the
initial diagram has visible limitations. Partials, records and optional relationship
operators remain compatibility work.

## GoAT ASCII and box drawing

[GoAT examples](goat-user.md) embed `pipeline.goat`. `unicode.goat` exercises the
separate upstream Unicode-box frontend. Both use the compiled, bundled GoAT
engine and native SVG/font/raster handling. Tabs are reported rather than
silently expanded; use spaces for the authored character grid. `.goat` files open
highlighted source/live preview with rendered list strips and hover popouts.
Building requires Go 1.25+; deployments keep the versioned companion executable.

### Bytefield

`packet.bytefield` and `bytefield-user.md` show a colored message header, related
bytes and a variable-length payload. The same source can use upstream's `.edn`
suffix; ordinary EDN maps are not classified as diagrams. Helpers, maps, loops
allowed by upstream's termination-safe preset and custom attributes remain part
of the original DSL. The source editor exposes errors and previews without
flattening helper-generated output into fabricated source calls.

### Erd

`people.er` and `erd-user.md` show primary/foreign keys, field labels, local table
colors, a graph title and explicit minimum/maximum relationship labels. `.erd`
also opens this language; Eclipse ERMaster XML with that suffix remains XML.
These previews use the original bracket/entity syntax, not Rusterd's separate DSL.

### PlantUML and C4

Open [Review a change](activity.puml) and use the [activity editor](../../diagrams/plantuml-activity-user.md)
to insert a decision, move a step to another branch or add a swimlane.

`sequence.puml` shows native sequence messages and activation; `architecture.puml`
uses the bundled C4 library, including its person sprite. `plantuml-user.md` embeds
both. The source editor also accepts bare UML bodies, while a started but
unfinished diagram reports an error. Local/network includes are not loaded;
inline shared source or use the bundled C4 library. Multiple complete diagram
blocks render together, up to the common sixteen-plane preview budget.
