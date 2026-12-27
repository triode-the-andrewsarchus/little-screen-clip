# Edit Mermaid diagrams

Open a `.mermaid` file in **Diagram**. An empty draft offers **Flowchart**, **Sequence**, **Classes** and **Entities** examples. **Source** shows the text beside the diagram.

## Flowcharts

- Click a rendered node or edge to inspect it. Change **Label** and choose
  **Apply label**. Double-click an object to focus its label. The relationship
  list helps select small or diagonal edges.
- Choose a new **Shape** or fill color on a selected node. Select a link
  to change its stroke and arrowheads or add a label. **Line** selects
  the corresponding text in the source pane.
- Drag from one node to another to connect them. Press Escape to cancel.
  You can also select the first node, fill in **Connection label**, choose
  **Connect to node** and click the destination.
- Enter a step name, choose a shape and click **Add node**. With a node
  selected, **Add after** creates the new step and its incoming connection
  together. One Undo removes both.
- Choose a layout direction to change a simple flowchart header. Mermaid
  positions nodes automatically. Scroll to zoom, middle-drag to pan and
  choose **Fit** to frame the drawing.

Deletion is available when a new parse confirms that other content survives.
Connected nodes, compound declarations, ambiguous links and styled labels
can require source editing.

## Sequences

In a `sequenceDiagram`, add participants or actors. Enter the message,
then drag from sender to receiver or click the two headings in order.
Click the same heading twice for a self-call. **Reply** draws a dashed
message. Select a participant to rename it or add a note.

Click a message to relabel it, change the line style, insert a reply or
remove it. Drag a message up or down to reorder it within a block.
Activation changes, comments and grouping statements stop a move. Inspect
the rendered preview for notes, loops and the rest of the document.

## Classes and entities

In `classDiagram`, select a class to add a typed property or a method.
Click a simple member to rename it without changing parameters or visibility.
In `erDiagram`, select an entity to add a typed field or mark a new primary
key. Entities introduced by a relationship can acquire fields later.

Use the relationship menu to choose a connection type. Drag between cards,
then click the line to edit the relationship label or change the symbol.
Use Source for namespaces, custom declarations and complex member syntax.
See the [diagram editor catalog](diagram-editors-user.md) for other formats.
