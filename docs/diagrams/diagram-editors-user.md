---
title: Graphical diagram editors
tags: [Diagrams, Mermaid, Excalidraw, Vega, WireViz]
---

# Build and edit diagrams

Open a standalone diagram in Files and choose **Diagram**. The same tools
appear when Workbench opens a recognized diagram snippet. For a new project,
open an empty file with an explicit suffix such as `.mermaid`, `.gv`,
`.vl.json` or `.packetdiag` and choose a starting example. This changes the
draft. Use **Save As** to make a separate copy.

**Source** shows the highlighted draft beside the drawing. **Edit text** uses
the full editor. Switch back to the graphical tools after editing. The
renderer runs locally and can keep the previous picture visible while it
updates. Check its notices before saving.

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
  have smaller limits. For example, the character canvas fits 240 columns
  by 160 rows and the XML layout canvas fits 128 shapes on one page.

## Which tools open for my file?

The table covers the 30 entries in [Kroki's diagram catalog](https://kroki.io/).
C4 is an option inside PlantUML. The local catalog also includes draw.io.

| Format and example suffix | Graphical workflow |
| --- | --- |
| [Mermaid](mermaid-editor-user.md) `.mermaid` | Select and link rendered flowchart nodes, or compose a conversation on the sequence timeline. Other families use Source. |
| [Excalidraw](excalidraw-editing-user.md) `.excalidraw` | Draw, label, move, resize, style, align and space shapes on the whiteboard. |
| Vega `.vega.json` | Drag values in the first inline dataset, edit rows, choose mark types, fields, scale domains and solid paints. |
| Vega-Lite `.vl.json` | Edit individual observations, then choose a mark, fields, types and aggregations on existing channels. |
| GraphViz `.gv`, D2 `.d2`, Lini `.lini` | Add nodes, edit simple labels and connect nodes in a directed graph. Use a directed DOT graph for GraphViz. |
| BlockDiag `.blockdiag`, ActDiag `.actdiag` | Build connections between steps. Use Source for groups, lanes and style rules. |
| Nomnoml `.nomnoml` | Add named boxes and link them. Use single identifiers for new boxes. |
| TikZ `.tikz` | Add named nodes along a row and connect them. Edit coordinates and custom paths in Source. |
| Structurizr `.structurizr` | Add elements and relationships in a flat model block. View definitions still determine what appears. |
| C4 with PlantUML `.puml` | Add people, systems and labeled relationships in a diagram with a bundled C4 include. |
| SeqDiag `.seqdiag`, PlantUML `.puml` | Add participants and send messages in a simple sequence diagram. Use Source for activation and control blocks. |
| DBML `.dbml` | Add tables and typed fields. Click a foreign key and then the column it references. |
| Erd `.er` | Add entities and fields. Choose two table headings for a many-to-one link. |
| NwDiag `.nwdiag` | Add networks and hosts. Choose a host and click another network to share it. |
| Ditaa `.ditaa`, GoAT `.goat`, Svgbob `.svgbob` | Drag boxes, lines, arrows and eraser rectangles. Choose **Label**, type text and stamp it onto the character grid. |
| Pikchr `.pikchr` | Select shapes in a simple pipeline, change their type and label, move them earlier or later, and append steps. |
| RackDiag `.rackdiag`, PacketDiag `.packetdiag` | Enter a name and span, then click the first free unit or bit. Select an occupied region to move, rename or remove it. |
| Bytefield `.bytefield` | Build the header one box at a time. Set the span and append before the payload, or select a field to rename or remove it. |
| Symbolator `.symbolator.v`, `.symbolator.vhdl` | Add scalar or bus ports and change directions on simple inline Verilog or VHDL declarations. Check the HDL implementation separately. |
| BPMN `.bpmn` | Add tasks, gateways and sequence flows on a flat process plan. Move and resize shapes with their connected end waypoints. Use Source for bends, lanes, subprocesses and explicit incoming or outgoing references. |
| UMLet `.uxf` | Add classes, move and resize elements and edit first-line labels. Relations have their own coordinates. |
| WaveDrom `.wavedrom` | Paint timing cells and edit signal names. |
| [WireViz](../examples/diagrams/harness-user.md) `.wireviz` | Use Harness Maker for parts, wiring, manufacturing information and validation. |
| draw.io `.drawio` | Add, move, resize and connect top-level shapes on one uncompressed page. |

## Build a graph

Type a name and choose **Add node**. The row is the starting node and the
number above a column is the destination. Hover a cell to see both names.
Click an empty cell to connect them. Select a filled dot to inspect a link.
A standalone link can be removed. Use Source for a segment in a chain.
Open **Node labels** to change an editable label without renaming its ID.

For a sequence, enter the message, choose **Request** or **Reply**, then
click the sender and receiver headings. Select a message to edit or remove
it. **Earlier** and **Later** swap adjacent message lines. They stop at
comments and control statements.

## Work with data

In a chart, the small bars are individual values. The preview on the right
can aggregate several observations into one mark. Select a numeric field,
then drag a bar or click it and set an exact row value. **Duplicate row**
copies the source record and selects the copy. **Remove row** keeps at
least one observation. Choose compatible field types, marks and scales.
Changing one property leaves existing transformations and other channel
settings in place. For example, changing a field does not rewrite a custom
axis title.

The row controls read up to 128 inline records with matching scalar fields,
up to 24 fields. The chart tools target a single view. Use Source for
layered specifications and nested marks. The preview is static.
