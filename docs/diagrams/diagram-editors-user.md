---
title: Graphical diagram editors
tags: [Diagrams, Mermaid, Excalidraw, Vega, WireViz]
---

# Build and edit diagrams

Open a standalone diagram in Files and choose **Diagram**. In Workbench,
select the clipboard card for a drawing or its file path. Choose the action
named for the format, such as **Edit Mermaid** or **Edit Excalidraw**.
The action may still say **View Text / Code** when the beginning of a file
is ambiguous. Workbench checks the contents again on open.

Older `.diag` files sometimes start with `diagram` or just `{`. Files
looks for clues such as a network, a swimlane or a packet bit range.
If you see plain text for a file with only a few arrows, use the specific
extension for the drawing you want, such as `.blockdiag`, `.actdiag` or
`.seqdiag`. You can keep the original and rename a copy.

If a clipboard snippet has no named editor, choose **Diagram…** next to
the text or Markdown action. Search for a format or extension. Try **D2**
for `a -> b`, or type **VHDL** or **Verilog** to open the port editor in
Symbolator. Click a result or use the arrow keys and Enter. Escape closes
the list. This choice applies only to the selected snippet. The list is
available for plain text and Markdown up to 256 KiB.

For a snippet, **Save** asks where to put the new file. For a file path,
**Save** updates that file. **Escape** offers to save or discard a changed
draft. Choose **Keep editing** to go back without losing your changes.

For a new project, open an empty file with an explicit suffix such as `.mermaid`, `.gv`,
`.vl.json` or `.packetdiag` and choose a starting example. This changes the
draft. Use **Save As** to make a separate copy.

When several examples are available, hover a card or focus it with Tab to
preview it. On a narrow window, the cards fill the available space. Click
one to start. You can also press Ctrl+F, type part of an example name or a Mermaid
header and press Enter for the first match. One **Undo** restores the empty file and
the full set of examples. Choose **Edit text** to write your own first line.

**Source** shows the highlighted draft. **Edit text** uses the full editor.
Switch back to the graphical tools after editing. The
renderer runs locally and can keep the previous picture visible while it
updates. Hover over **Notes** to read compatibility warnings or click it
to keep them open. A rendering error opens automatically.

- In a small window, editors with a separate inspector give the canvas
  the full width. Pick an item and choose **Inspect** to change it.
  Choose **Rendered** to check the result or **Source** to edit the text.
  Select the editor name to return to the canvas. Enlarge the window to
  see the tools side by side again.
- Drag the divider to give either side more room. **Hide preview** expands
  the design surface. Scroll inside a wide grid to reach later columns.
- A gesture changes the document in memory. Use **Undo**, **Redo** or
  Ctrl+Z and Ctrl+Shift+Z. When a text field has focus, its shortcuts edit
  that field. Leave the field to undo a diagram change.
- Source-based controls show the declarations they recognize. The full
  rendering can contain other elements. Check **Source** when a link,
  style or grouped statement is absent from the controls. An ordinary text
  save can still write an invalid diagram.
- The shared design tools accept drafts up to 256 KiB. Individual tools
  have smaller limits. For example, the character canvas fits 32,768
  cells and the XML layout canvas fits 128 shapes on one page.

## Which tools open for my file?

The 30 local formats cover [Kroki's diagram catalog](https://kroki.io/)
and draw.io. C4 models open in the PlantUML and Mermaid editors.

| Format and example suffix | Graphical workflow |
| --- | --- |
| [Mermaid](mermaid-editor-user.md) `.mermaid` | Build flowcharts, sequences, [Git histories](mermaid-history-user.md), [C4 models](mermaid-c4-user.md), [requirements](mermaid-requirements-user.md), [service maps](mermaid-topology-user.md), [block diagrams](mermaid-blocks-user.md), [Sankey flows](mermaid-sankey-user.md), state machines, [Gantt schedules](mermaid-gantt-user.md), [mind maps](mermaid-mindmap-user.md), [Kanban boards, journeys and timelines](mermaid-storyboard-user.md), pie, quadrant, [radar](mermaid-radar-user.md), [treemaps](mermaid-treemap-user.md), [packet layouts](mermaid-packet-user.md) and XY charts. Edit class members and entity relationships on cards. |
| [Excalidraw](excalidraw-editing-user.md) `.excalidraw` | Draw and label shapes. Attach arrows, edit bends, rotate shapes and align objects. |
| [Vega](vega-editor-user.md) `.vega.json` | Choose a mark, drag fields onto the preview, edit its records and set scale domains and colors. |
| [Vega-Lite](vega-editor-user.md) `.vl.json` | Build a chart from fields, swap axes, set summaries, change styles and edit individual layers. |
| [Graphviz](graphviz-editor-user.md) `.gv` | Select nodes, clusters and curved links on the rendered graph. Connect named ports, work in a matrix or change layout and styles. |
| [D2](d2-editor-user.md) `.d2` | Edit nested diagrams on the native drawing, connect table columns and split arrow chains. |
| Lini `.lini` | Move, resize and connect shapes on the rendered drawing. Arrange groups in rows, columns or a grid. |
| [BlockDiag and ActDiag](blockdiag-editor-user.md) `.blockdiag`, `.actdiag` | Insert steps on the rendered graph. Group nodes, assign lanes and reconnect links. |
| Nomnoml `.nomnoml` | Add classes, properties and methods. Select a link to change its meaning. |
| TikZ `.tikz` | Draw directly on the rendered figure. Move nodes, resize circles and ellipses, reshape curves and choose connection anchors. |
| [Structurizr](architecture-editor-user.md) `.structurizr` | Build the model, choose view members, order requests and replies, and place services on deployment hosts. |
| [C4 with PlantUML](architecture-editor-user.md) `.puml` | Work within system or container boundaries. Edit names, descriptions, technologies and relationships. |
| [SeqDiag](sequence-editor-user.md) `.seqdiag`, PlantUML `.puml` | Order participants, retarget messages, group steps and edit replies. PlantUML also has [activity](plantuml-activity-user.md), class, state, component and use-case editors. |
| DBML `.dbml` | Inspect resolved tables and partials. Drag from one field to another to define a reference. |
| Erd `.er` | Add entities, keys and attributes. Drag between entities and choose the cardinality on the link. |
| NwDiag `.nwdiag` | Set addresses on networks and individual hosts. Drag a host to another network to share it. |
| Ditaa `.ditaa`, GoAT `.goat`, Svgbob `.svgbob` | Move, copy and resize boxes on a character grid. Reroute arrows and edit labels. Ditaa also has shape and color controls. |
| Pikchr `.pikchr` | Place and resize shapes on the native drawing, reorder automatic flows and connect shapes with editable routes. |
| RackDiag `.rackdiag` | Fit equipment into one or more racks. Drag devices between them and check free units, current and weight. |
| PacketDiag `.packetdiag` | Place fields on a bit ruler, drag boundaries or split a field into two. |
| Bytefield `.bytefield` | Rearrange boxes, edit runs of bytes in hex and mark gaps in the stream. |
| [Symbolator](symbolator-editing-user.md) `.symbolator.v`, `.symbolator.vhdl` | Edit pins, buses and sections on a Verilog or VHDL symbol. Trace width dependencies and check a proposed change before applying it. |
| [BPMN](layout-editor-user.md) `.bpmn` | Build a process with lanes, events, gateways and tasks. Edit paths, participants and labels. |
| [UMLet](layout-editor-user.md) `.uxf` | Lay out classes, actors and use cases. Edit members and drag relation ends and bends. |
| [WaveDrom](wavedrom-editing-user.md) `.wavedrom` | Paint and retime signals, edit buses and connect events. Split or resize register fields, wire logic gates and probe a one-bit circuit. |
| [WireViz](../examples/diagrams/harness-user.md) `.wireviz` | Use Harness Maker for parts, wiring, manufacturing information and validation. |
| [draw.io](layout-editor-user.md) `.drawio` | Work with pages, groups and swimlanes. Place shapes, edit labels and reconnect paths. |

## Build a graph

Type a name and choose **Add node**. Select an existing node first to
use **Add after**, which adds the new node and the connection in one step.
Drag between two nodes to connect them or use **Connect** in the inspector.
Select a node, a wire or its label to see available edits. Choose the
line number to see its declaration in **Source**.

Open the [Graphviz delivery graph](../examples/diagrams/delivery.gv).
Select a department outline, a record field or a curved arrow in the
artwork. The [Graphviz guide](graphviz-editor-user.md) covers named ports,
clusters, link styles and changes to chained connections.

In [D2](d2-editor-user.md), a label or stroke change affects every link
in a chain. Changing the arrow direction affects just the selected segment.
Use **Split chain** to edit one connection independently.

Try [the D2 file manager](../examples/diagrams/portal.d2). Select the
**File manager** heading, enter a name and choose **Add inside**. Use
**New link** to choose the arrow, optional caption and dash style before
dragging. Select a node to change **Shape**, **Fill** or **Border**.

In [the D2 database](../examples/diagrams/tables.d2), drag from one column
to another to connect them. Select a row to change its name, type or
constraint. Choose **Primary**, **Foreign**, **Unique** or **None**.
Select the heading to add a field. You can also turn a new node into a
**Table** or **Class** using **Shape**. Use **Source** for imports, layers,
compound constraints and styles that use patterns.

Drag blank space to pan, scroll over a point to zoom, or use the fit button
to see the whole graph. When zoomed in, click or drag in the overview to
move across the drawing. The outline helps locate small nodes. The canvas
lays out recognized relationships. **Rendered** shows what the diagram
engine draws, including custom styles and layout rules.

For a dense graph, switch to **Matrix**. The row is the starting node and
the column is the destination. Names stay visible when scrolling. Narrow
columns use the row numbers. Hover a cell for both names and the link labels.
Select a heading to inspect its node. Select an empty cell to connect the
two nodes or a filled dot to inspect a link. A number inside the dot counts
parallel links. Select it again to cycle through them. Arrow keys move the
focus and Enter activates the focused cell. In an
[undirected graph](../examples/diagrams/network.gv), both halves of the
grid refer to the same connections.

Try the [review decision](../examples/diagrams/decision.gv) for a loop with
two outcomes, or [D2 tables](../examples/diagrams/tables.d2) to follow
connections between named columns.

### Arrange a Lini drawing

Open [the grouped example](../examples/diagrams/workbench.lini) in **Graph**.
Click a shape, group title, connector or link label to inspect it. **All
objects** returns to the outline and the diagram layout. The line button
locates the selected statement in **Source**.

- Pick a shape, enter a label and choose **Add**. **Add inside** inserts a
  child in the selected group. **Add after** creates a new node at the top
  level and connects the selection to it.
- **Move** changes the offset from the automatic layout. Drag a selected
  shape's lower-right handle to resize it. **Snap** rounds to eight pixels.
  Hold Shift to reverse snapping during a drag. Use **Reset** to remove an
  offset or **Order** to exchange two positions within one group.
- Choose **Connect**, pick an arrow and optionally enter a label. Drag between
  nodes or click each end in turn. **Matrix** works across group boundaries
  too. Use **Assign ID** for an unnamed shape or **Make explicit** to give a
  box created by a link its own shape and placement.
- Select a group or the whole drawing to change its direction, grid, gap and
  routing. Switching a grid back to a row or column replaces the column
  settings. Several arrows may share one statement. The inspector identifies
  these before editing a shared label or style.

Use **Source** for custom layout engines, calculated sizes, style rules and
links that declare their own endpoints. The local renderer checks each change
before it enters the draft.

### Build a sequence

Open [Request](../examples/diagrams/request.seqdiag) or
[Browser and renderer](../examples/diagrams/sequence.puml). Enter the
message, choose **Request** or **Reply**, then drag between participant
headings. A click inspects a participant. For a two-click connection,
select **Send from here** before clicking the recipient. Use **Order** to
move columns instead. The [sequence guide](sequence-editor-user.md) shows
how to insert messages before, after or inside a call.

Select a message to change the sender, receiver, text or arrow style.
Drag an end ring onto another participant to reconnect the message.
Use **Insert reply** for a response immediately below the selected arrow.
Drag a message vertically to move it within a continuous run, or use
**Earlier** and **Later**. Moves stop at activation changes, comments
and control statements. Select **Wrap**, choose the last message in
**Through**, type the condition and choose **Loop** or **Alt**.

In [Nested calls](../examples/diagrams/orders.seqdiag), select **Hit**
and change just the return value. **Call + return** creates another pair.
A simple pair can be removed together. Use **Source** to restructure
a nested call or chain. Select a participant for **New group**. Click the
heading above a group to rename or color it, add an ungrouped participant,
or keep its participants with **Ungroup**. Groups with custom properties
need to be ungrouped in Source.

### Assign tasks and group steps

Open [Review](../examples/diagrams/review.actdiag). Drag **Review** onto
the **Author** heading. In **Lanes**, an empty lane remains a drop target
even when the renderer omits it. Use **Assign** to drop a task anywhere
in a column. Turn it off to draw connections again.

In [Pipeline](../examples/diagrams/pipeline.blockdiag), select **Parse**
and use **Add after** to give it a successor in **Validation**. To split
a connection, click its arrow, name the new step and choose **Insert**.
See [Edit BlockDiag and ActDiag](blockdiag-editor-user.md) for grouping,
chain edits and keyboard controls.

## Architecture and use cases

Start with [a component diagram](../examples/diagrams/components.puml),
[use cases](../examples/diagrams/use-cases.puml),
[a C4 model](../examples/diagrams/containers.puml) or
[a Structurizr workspace](../examples/diagrams/architecture.structurizr).

1. Pick an element type. The **in** menu lists compatible parents. For
   example, choose **Container** in **File manager**, enter a name and
   click **Add**. Selecting a group heading helps set the destination.
2. Set the link style and label. Drag between elements, or select the
   first element and use **Add linked** to add its neighbor and the
   relationship in one step. Use **Matrix** for distant endpoints.
3. Select a shape or link to edit its fields. **Apply** commits the fields
   together. **Reverse** swaps link endpoints. For an existing element,
   choose a different parent under **Inside** and click **Move**.
4. Click a connection or child listed in the inspector to locate it.
   Click blank space for the outline. The **Line** button opens the
   original declaration.

For Structurizr, switch from **Model** to **Pipeline**. Select or clear
items under **Members** to change what the view shows. The declarations
remain in the model. Use **New view** for another perspective, or choose
**Edit in model** to change an element across all views.

The [architecture guide](architecture-editor-user.md) covers dynamic
requests, deployment views, styles and PlantUML components. Use **Source**
for nested macros, repeated local identifiers and shared statements.

PlantUML previews include C4 macros and bundled Office and ArchiMate
symbols. Recognized C4 library links work offline. Other linked files
stay closed. You can keep several complete diagrams in the same file
and scroll or zoom to inspect a single drawing.

## Classes, tables and networks

See [Edit tables, classes and networks](schema-editor-user.md) for
walkthroughs covering fields, class operations and relationships.

Choose an item in **Outline** to locate it on a large drawing. Click a
card heading to add a row. Selecting an existing row shows its available
edits. A small **Line** button takes you to its declaration.

- In a class diagram, choose a type and visibility, then tick **Method**
  for an operation. Drag between classes to add a relationship. Choose
  the relationship in the toolbar before drawing or select the connection
  afterward. The native preview shows custom class styling and compartments.
- In DBML, drag a foreign key to the compatible column it references. For
  example, dragging from `posts.author_id` to `users.id` with **Many to one**
  writes `Ref: posts.author_id > users.id`. The editor checks types and keys
  before applying it. Select an existing relationship to inspect the two
  endpoints or change the operator.
- In Erd or Mermaid ER, the relationship joins entities. Select the two
  cards with **Connect** or drag between them. A fork indicates many,
  a bar indicates one and a circle marks an optional endpoint.
- In NwDiag, drag a host onto another network. Each network can assign the
  shared host a different address. **Detach** removes a local membership.

The DBML drawing includes fields inherited from shared partials. Use Source
to change their definitions or grouped references. Tables with positional
sample records keep their columns fixed so values stay aligned.
In **Source**, add a table setting such as `[headerColor: #225577]` to
color its heading in the rendered diagram. The preview chooses light or
dark lettering for contrast. Standalone notes and named relationships appear
alongside the tables. A preview can show an authored relationship or a sample
value with a validation warning. Choose **Details** to see the full message,
then **Edit in Source** to correct the declaration. The editor requires valid
relationships before it applies a change.

## Draw on a character grid

Open [the Svgbob pipeline](../examples/diagrams/pipeline.svgbob).
Click a box in **Select**. Drag the box or use the arrow keys to move it.
Hold Shift to nudge five cells. Drag the lower right handle to resize.
The editor follows simple connections and redraws them around occupied cells.
Use **Cells only** to leave the lines where they are, including at shared
walls and complex junctions.

Click the arrow between **Source** and **Native renderer**. A pair of
rings marks its ends. Drag the right ring onto **Preview**. The grid
shows a possible route while the button is down. Press Esc to cancel
or release to replace the route in one undo step.

- Use the line samples to change the arrowheads. **R** reverses a one-way
  arrow. **Delete** removes the selected connection and leaves the boxes.
  In Ditaa, **Dashed** changes the stroke.
- Endpoint editing needs a single clear path between separate boxes.
  Shift-drag selects individual cells in a crossing or a fork.
- Drag on empty space to select a rectangle. Shift-drag starts a new
  selection even inside a box. Use **Copy on drag** or hold Alt and drag
  to keep the original. **Delete** clears the selection.
- Double-click a label to replace it, then press Enter. To put text
  elsewhere, choose **Label**, type it and click the starting cell.
- Choose **Box**, enter an optional label and drag opposite corners.
  In [Ditaa](../examples/diagrams/shapes.ditaa), pick a shape and a color.
  You can change them later by selecting the box. Click its current
  swatch again to remove the color.
- Choose **Arrow** or **Line** and drag from one box to another.
  **Auto** looks for a free route. For precise control use **Straight**,
  **Horizontal first** or **Vertical first**. In a
  [Unicode GoAT drawing](../examples/diagrams/unicode.goat), new strokes
  use matching box-drawing characters.

The grid highlights cells that would be replaced. **Overwrite** permits
replacement for the active tool. Esc cancels a gesture. Use the zoom
buttons to work on details and **Fit to view** to return to the drawing.
Each grid can cover up to 32,768 cells. GoAT and SvgBob allow up to 256
columns and 256 rows, so a drawing 128 columns wide can use all 256 rows.
Ditaa allows up to 256 columns and 128 rows. Expand tabs in Source first.

## Draw on a Pikchr figure

Open [the batch example](../examples/diagrams/batch.pikchr) in **Figure**.
Click a shape or a path on the page, or select it in **Outline**.
Double-click a label to edit it and press Enter. The line button
takes you to the corresponding source statement.

- Choose **Shape**, pick a symbol, enter a label and click the page.
  Drag a shape to move it. Drag its square handle to resize about the
  center, or enter dimensions in inches. **Snap** rounds to eighths of
  an inch. Hold Shift to invert snapping.
- Choose **Connect** and drag between shapes or click them in turn.
  **Auto route** can detour around other shapes. **Straight** draws
  a direct connection. A new link gives unnamed endpoints stable names.
  Drag a straight named connection to add a bend. Drag circular handles
  to change path points. **Line** draws between free points.
- In [an automatic flow](../examples/diagrams/pipeline.pikchr), use
  **Append**, **Earlier** or **Later** to keep automatic placement.
  **Free layout** pins each step where it is and rewrites the arrows as
  named connections. Moving a step or adding a free object does this in
  the same edit. Undo restores the original flow.

Use **Source** for macros, nested blocks and computed positions. Editing a
literal point preserves its unit. A referenced object stays protected from
removal until you remove the references.

## Draw on a TikZ figure

Open [the TikZ example](../examples/diagrams/native-tikz.tikz) in **Figure**.
Choose **Connect** and drag from *Source* to *Preview*. **Auto** tries bends
on both sides to clear the middle node. Choose a specific bend or drag the
new stroke to adjust it. Click each end in turn if that is easier.

- In **Select**, drag a node to move it. The links keep their anchors.
  For the blue curve, drag just one of its two control handles. The values in
  **Position** are local to the surrounding scope and displayed in centimetres.
  **Apply position** keeps each coordinate's original unit in the file.
- Select the gold arrow with the equation. Drag its left ring to the lower
  edge of **Native layout**. The target reads `layout · south`. Release to
  reconnect, or press **Escape** to cancel. **From** and **To** let you
  choose the node and a compass point. **Auto** follows the route to the border.
- Use **Node** to place a labeled shape. Drag between opposite corners for
  **Rectangle**. Drag out from the center for **Circle** or **Ellipse**.
  **Snap** rounds movement to a quarter centimetre. Hold Shift to invert it.
- In [Radii](../examples/diagrams/gauges.tikz), select **Profile** by
  clicking inside the orange ellipse. Drag the top handle to change its
  height or the right handle to change its width. For exact dimensions
  enter each radius in centimetres and choose **Apply position**.
  The example stores those values in millimetres.
- Select an object on the page or in **Objects**. Change its shape, fill,
  stroke, text or arrowheads. A label can include simple inline math such
  as `$x^{2}+y^{2}$`. Use the line number for more complex TeX.
- Switch to **Nodes** or **Matrix** for the named connections alone.
  **Move** in Nodes changes coordinates. Turn it off to create links.

The canvas shows the renderer’s actual macro and loop output. For instance,
the four dots under the curve come from one loop. Change its definition in
**Source**. Computed coordinates and rotated scopes also need Source for
placement. The editor never expands a macro into a set of independent edits.

## Arrange racks and packet headers

Open a [rack or packet example](../examples/diagrams/blockdiag-family-user.md).
Drag across unused units or bits, enter a name and choose **Add**. Select an
item to move it, change its fill or set its exact range. To swap positions,
drop one item on another. Check the highlighted ranges before releasing.
The editor rejects overlaps and leaves both items in place. Use **Outline**
to find a device or field in a large drawing.

- In **Rack layout**, drag equipment to a free position in the same rack
  or another rack. Drag a handle to change its height. Choose **Add rack**
  for an empty rack, then set its description, height and numbering in
  **Rack settings**. Totals include only the current and weight values
  recorded in the file.
- In **Bit layout**, drag a shared edge to give bits to the neighboring
  field. **Split** divides one field without changing the following offsets.
  Set the first width, name the second field and choose **Split field**.
  Choose **Layout** to change row width or count bits from the right.

## Edit a byte stream

Open the [message header](../examples/diagrams/bytefield-user.md) in
**Byte layout**. The boxes follow source order. Changing a span shifts
the following boxes. Drag a shared edge to keep their offsets fixed or
drop a box on another to swap them. Each individual box must fit on a row.

Choose **+ Box** and pick an insertion point. **Bytes** appends a run of
four bytes. Click a byte to edit its hex value or drag it onto another byte
in the run to exchange them. **Gap** marks a break in the stream. Offsets
after a break start again at `+00`. In **Layout**, set the row width and
choose whether to draw column headers. Use **Source** for computed values
and custom drawing functions.

## Edit a Symbolator interface

Open the [stream adapter](../examples/diagrams/stream.symbolator.v)
and choose **Ports**. Select `DATA_WIDTH` to see which port widths change
with it. Enter a new default to preview the widths. Press **Escape** to
discard the proposal or **Apply default** to keep it.

- Drag a pin across the symbol to change direction. Drop it on a pin on
  the same side to swap them.
- Drag a width parameter onto a bus, or drag the bus onto the parameter.
  To change one pin of a shared declaration, select that pin first.
- For a file with several interfaces, choose one above the drawing.
  **Ctrl+F** searches the active interface. Try the
  [audio interfaces](../examples/diagrams/codec.symbolator.vhdl).

See [Edit Symbolator interfaces](symbolator-editing-user.md) for sections,
related signals, keyboard shortcuts and width expressions.

Symbolator extracts declarations. Check the implementation and connections
in your HDL tools. Use **Source** for custom bounds, referenced names, changes
to register types and other edits that require updating the surrounding HDL.

## Lay out a diagram

The [layout guide](layout-editor-user.md) covers page, lane, shape and
connection editing. Try moving a service between swimlanes in the
[draw.io release plan](../examples/diagrams/release.drawio), changing a
gateway in the [BPMN dispatch process](../examples/diagrams/dispatch.bpmn)
or editing a class in the [UMLet model](../examples/diagrams/umlet/class-relations.uxf).
Use **Rendered** to check the file with its native preview engine.

## Work with data

Try [daily orders and targets](../examples/diagrams/orders.vl.json) to
compare a bar and line layer, [cycling routes](../examples/diagrams/routes.vl.json)
to explore a scatter plot or [packed and sent parcels](../examples/diagrams/loads.vega.json)
for two Vega marks sharing a scale.

In **Build**, choose a layer and a mark. Drag a field onto the bottom of
the preview for X, the left for Y or the middle for color. You can also
click a field and then its channel, or choose a field from a channel menu.
**#** marks a numeric column and **fx** a calculated field. Unavailable
targets indicate an incompatible type or a custom mapping.

Try **Swap axes** in the Vega-Lite latency example. The grouping moves
with its axis. Choose **Raw** in a summary menu to show observations
without aggregation. Change a field on an inherited channel to override it
for the current layer. Removing that override restores the shared mapping.
**Style** controls the title, fixed dimensions, paints and axis settings.
Custom titles stay in place when a field changes.

For Vega, changing a field also updates a dedicated scale whose domain
matches that field. For a shared scale, inspect the domains under **Style**.
Changing one there affects every mark using it.

In **Data**, each small bar represents a single observation, even if the
preview combines several rows. Drag a bar or select a table cell and enter
an exact value. Choose **Apply** or press Enter. **Duplicate row** copies
the entire record. **Add column** starts a number at zero or text with an
empty string across all rows. **Remove row** keeps at least one observation.

With two untransformed numeric axes, **Data** also lets you drag a
point to change both coordinates in its row. Use the [chart editor
guide](vega-editor-user.md) to try the forecast range and workshop examples.

The table accepts up to 512 inline records. It shows consistent scalar
columns among the first 24 fields. Use Source for nested groups, compound
encodings and custom expressions. For charts with a timer, use
[Play or Step](vega-editor-user.md#inspect-a-chart-over-time) in **Rendered**.

## Offline pictures

D2 web icons, WireViz component pictures and damaged or missing Excalidraw
attachments can use a copy you already have. Opening a drawing never
follows a link or reads a path from it.
WireViz keeps captions when the picture is missing. D2 can show a bundled
symbol or a placeholder.

1. Choose a PNG, JPEG or WebP and calculate its SHA-256 with `sha256sum`.
2. Copy the picture into `$XDG_CACHE_HOME/little-screen-clip/diagram-images/`
   using the 64 lowercase hex digits as the filename, without an extension.
   The default location is `~/.cache/little-screen-clip/diagram-images/`.
3. In that directory, add a line to `pins.sha256` containing the digest,
   two spaces and the exact D2 web address or WireViz `image.src` value.
   For Excalidraw use `excalidraw:` followed by the image's `fileId`.
   Use one line per reference. Reopen the drawing.

Keep the index private. A key applies to every drawing that uses the same
reference. Remove its line to stop using the picture. Duplicate keys,
changed files and images over 2,048 pixels on either side are skipped.
Keep the index under 64 KiB and the matched files within 16 pictures and
2 MiB in total. Large images can also exceed the drawing's pixel budget.
