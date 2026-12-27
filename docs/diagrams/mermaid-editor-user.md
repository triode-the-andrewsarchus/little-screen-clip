# Edit Mermaid diagrams

Open a `.mermaid` file in **Diagram**. Choose an example in an empty draft to try a different diagram type. **Source** shows the text beside the diagram.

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


## States and transitions

Try the [recorder](../examples/diagrams/recorder.mermaid). Select a state,
enter a name, and choose **Add next** to create the state and its incoming
transition together. Use **Choice** for a decision. Enter an optional event,
then drag from one state to another. Click an arrow to edit its event,
reverse it or remove it. **Loop** returns to the same state.

**Set initial** points the starting dot at the selected state. **To finish**
adds a transition to the final ring. Use **Open group** to edit a composite
state's own transitions. Renaming a state keeps its ID. Use Source for
concurrent regions, multiple descriptions or custom arrow syntax. The same
controls work on simple [PlantUML states](../examples/diagrams/recorder.puml).

## Gantt schedules

Open the [build schedule](../examples/diagrams/build.mermaid). Drag across
**Draw a task** to set a new task’s start and length. You can type a name or
a new section first. **Add task** places the task at the end of the schedule.
Click a bar to edit the name, dates, duration or status.

- Drag a bar to move it. Drag its right edge to change its length.
- Drag the circle after a bar to a task that depends on it. Or select
  the dependent task and choose **Add predecessor**. All predecessors
  must finish before it starts.
- **Detach** removes a dependency. Removing the last one keeps the current
  start date. Remove dependencies before deleting a task they reference.
- Day gestures work with ISO dates such as `2026-08-01`. When the chart
  excludes dates, use **Days** to set the working duration. Use Source for
  custom date formats, hourly time scales and calendar rules.
