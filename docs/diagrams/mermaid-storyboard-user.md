# Plan work in Mermaid

Choose **Kanban**, **Journey** or **Timeline** in a blank Mermaid diagram.
If the file contains only a diagram header, name the first column or section
and press Enter. **Rendered** shows the Mermaid output. In a small window,
select a card, step or period and open **Inspect** for its details. Return
to the board with **Kanban**, **Journey** or **Timeline**. The compact
toolbar opens forms for adding items and sections.

## Kanban

Open the [sprint board](../examples/diagrams/sprint.mermaid). Choose
**+ Add card** below *In review*, type a title and press Enter. Select the
card to set its assignee, ticket and priority. Clear the assignee or ticket
and press Enter to clear that value.

Drag *Write guide* below *Preview*. The highlighted column, insertion line
and position beside the pointer show where the card will land. Release to
move it with all its details. Drag the heading to move a whole column.

## Journey

Open [Review design](../examples/diagrams/review.mermaid) and choose
**+ Step** in the *Share* heading. Name the step, choose its initial score
and select **Add step**. Click people's names in the inspector to add them
to the step or remove them. Type a new person's name and press Enter to
add someone else.

Drag the face under *Read diff* upward or click a line in its column to
rate it from 0 to 5. To change where the step occurs, drag the card above
the face. Drag a section heading to move all its steps together.

## Timeline

Open [A release](../examples/diagrams/release.mermaid). Use **+ Period** in
*Delivery* to add August. Choose **+ Add event** below August to add an
event. Drag *Order parts* below *Assemble* to move just that event to June.
Drag the May card to move May and its events together.

## Move around and edit

- Double-click a card, heading or event to rename it. Press Enter to apply.
  Escape cancels a form or a drag. **Undo** reverses one complete edit.
- Click the canvas and use the arrow keys to move through the board. The
  selection scrolls into view. Press **F2** to rename it or **Insert** to
  add to its section. On a timeline period or event, **Insert** adds an
  event to that period.
- Hover to read a long title. Hold a drag near an edge to scroll, or use
  **Move to**, **Earlier** and **Later** in the inspector.
- Click the line number to inspect the original Mermaid. Use **Source** for
  multiline Kanban labels, custom properties and special syntax. A journey
  step or timeline period cannot start with a Mermaid directive such as
  `title` or `section`. A `#` in either of those names starts a comment.

See [Mermaid diagrams](mermaid-editor-user.md) for other diagram types.
