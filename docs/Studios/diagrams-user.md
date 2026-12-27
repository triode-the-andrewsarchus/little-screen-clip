# Diagram editors

The source and drawing describe the same document. Choose **Diagram** or **Preview** to inspect the result and **Edit text** to work on the source. Look for **Undo** and **Redo** in editors with direct manipulation. A saved file changes only when you save on the desktop.

## Mermaid flowcharts

Select **Source** in the drawing, inspect the connection to **Renderer**, then add a step. The layout follows the graph. Scroll to zoom and middle-drag to pan. See [flowchart editing](../diagrams/mermaid-editor-user.md) for supported changes.

![Mermaid flowcharts in Files](screen:viewer-graphs)

## Excalidraw

Select a shape and try different stroke widths, backgrounds, opacity and sloppiness. Use **Fit** to see the whole drawing or **1:1** to check detail. On the desktop, hold **Shift** to extend a selection. See [drawing text and resizing](../diagrams/excalidraw-editing-user.md).

![Excalidraw in Files](screen:viewer-editors)

## Timing diagrams

Open **Wave editor** and drag the rising edge on **ready** to change when the pulse begins. Double-click a bus label to change its text. Choose **Link** and drag between two signals to connect their events. The [WaveDrom guide](../diagrams/wavedrom-editing-user.md) also covers register fields and logic gates.

![Timing diagrams in Files](screen:viewer-timing)

## Wiring harnesses

Select a connector pin and follow the highlighted conductor to its other end. Compare the mapping with the source. Drag from a pin to a conductor to connect them, then undo the edit. Use **Fit** to bring both connectors back into view.

![Wiring harnesses in Files](screen:viewer-wiring)

## Business processes

Follow the sequence from receipt to review and approval. Compare the task labels with the source identifiers. A sequence flow links steps and the layout data determines where they appear in the drawing.

![Business processes in Files](screen:viewer-bpmn)

## Sequence diagrams

Read down the interaction from Browser to Renderer and back. Compare the call with the return arrow and the activation interval. Change a message label in the source to see where it appears.

![Sequence diagrams in Files](screen:viewer-uml)

## Database diagrams

Find a table, then follow a reference to the related field in the other table. Compare the field names and types with their source definitions. The diagram describes a schema without connecting to a database.

![Database diagrams in Files](screen:viewer-schema)

## Chart specifications

Read the data and axis encodings beside the plotted marks. Change a value in the specification and inspect the resulting preview. The rendered chart is static. Interactive bindings and tooltips in the chart specification stay inactive.

![Chart specifications in Files](screen:viewer-charts)

## Packet layouts

Start with the header, then follow field widths across the rows. The gap represents a variable payload. Compare the labeled fields with their definitions before interpreting a [recorded packet](radio-user.md#packet-captures).

![Packet layouts in Files](screen:viewer-bytefield)

## Pikchr

Follow the boxes and arrows from left to right. Double-click a box to change its label. Drag the middle box to pin the steps and keep both arrows attached. Try [placing shapes and routing links](../diagrams/diagram-editors-user.md#draw-on-a-pikchr-figure).

![Pikchr in Files](screen:viewer-drawings)

## TikZ drawings

Locate the named nodes and then the drawing commands that connect them. Compare straight paths with the curved return arrow. Check the preview after an edit. The native renderer supports a subset of the drawing language.

![TikZ drawings in Files](screen:viewer-tex)

Other text-based formats, including [BlockDiag](strip:blockdiag), share the source and preview controls. Some use additional desktop helpers.
