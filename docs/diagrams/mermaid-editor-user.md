# Edit Mermaid diagrams

Open a `.mermaid` file in **Diagram**. An empty draft offers **Flowchart**
and **Sequence** examples. **Source** shows the text beside the diagram.

## Flowcharts

- Click a rendered node or edge to inspect it. Change **Label** and choose
  **Apply label**. The relationship list helps select small or diagonal edges.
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

In a `sequenceDiagram`, add participants, enter a message and click two
participant headings in order. **Reply** draws a dashed message.
Click a message to relabel, reorder or remove it. The timeline focuses on
simple message statements. The preview includes the rest of the document.

Other Mermaid families use the highlighted source editor and live preview.
See the [diagram editor catalog](diagram-editors-user.md) for other formats.
