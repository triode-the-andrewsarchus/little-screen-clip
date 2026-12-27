# Draw a service topology in Mermaid

Open [Order processing](../examples/diagrams/services.mermaid) in **Diagram**.
In an empty Mermaid file, choose **Service topology** to start with that
example. To start with an empty canvas, enter `architecture-beta` on the
first line in **Source**.

## Try the example

1. Drag the circle at the bottom of **Receipts** to the circle at the top of
   **Orders**. Select the new line, enter a **Label**, choose the arrow
   direction and press **Apply**.
2. Select the **SQL** line. Choose **+ Junction** in the connection inspector
   to split the line. The outer arrows and label stay in place.
3. Click a free port on the junction and choose the server icon above the
   canvas. The new server and its connection appear together. **Undo** reverses
   the whole operation.
4. Double-click a service to edit its display name. The **ID** identifies
   it in the Mermaid text. Changing an ID also updates its connections and
   alignment references.

## Add and organize services

- Choose a server, database, disk, internet or cloud icon to add a service.
  Hover over an icon for its name. Double-clicking empty space adds a server.
  Use **Aa** in the inspector for a short text badge.
- **+ Group** creates a boundary. Select a group or one of its members
  before adding another service, group or junction inside it. The caption
  below the canvas shows the destination. Click empty space first to add
  outside any group.
- Drag a card into a group or out onto empty canvas to change membership.
  The **Inside** list also works for moving a whole subgroup. Mermaid
  calculates positions from the connections and groups.
- **+ Junction** above the canvas creates a standalone branch point.
  The same action in the connection inspector inserts one into that line.

## Choose exact connections

Hover over a card to see **L**, **T**, **R** and **B** for its left, top,
right and bottom ports. Drag between two ports or click one and then the
other. Drag a filled port to move an existing endpoint. A shared port in an
existing file is highlighted. Add a junction to give each new connection
its own port.

Select a connection to choose both endpoints and sides, change the arrows
or label, or stop the line at the group's boundary. Select a service to
jump to any attached link. Press Escape to cancel a gesture. Delete removes
a selected link or an unreferenced item.

## Check the result

**Rendered** shows the native output. Service cards on the editing canvas
include extra IDs and ports. If two icons overlap in the output, a warning
marks the affected cards. Choose the suggested port when available, change
a side in the inspector or add a junction, then check the result again.

Scroll to zoom, drag empty space to pan and use **Fit** to see the whole
diagram. Arrow keys move between nearby items after a click on the canvas.
**Line** jumps to the selected statement in **Source**.

Use **Source** for custom icon packs, configuration, multiline labels and
alignment directives. See the [Mermaid editing guide](mermaid-editor-user.md)
for other diagram types.
