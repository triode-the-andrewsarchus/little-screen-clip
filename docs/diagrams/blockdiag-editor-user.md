# Edit BlockDiag and ActDiag

Open [the pipeline](../examples/diagrams/pipeline.blockdiag) or
[the review process](../examples/diagrams/review.actdiag) in Files, then
choose **Diagram → Graph**. **Artwork** uses the file's diagram engine.
Its page and authored colors stay the same in both app themes. The engine
lays out nodes and routes links again after each accepted edit.

## Give labels and arrows room

In **Artwork**, open **Spacing**. Pick **Roomy** to separate a group
heading from a link caption, or **Wide** for long horizontal labels.
Drag the **Columns** or **Rows** number to fine-tune the gap in pixels.
You can also click a number and type a new value. Choose **None** under
**Shadows** for a flat drawing.

**Apply layout** changes the whole diagram in one edit. Click outside the
menu to cancel. **Undo** restores the previous gaps and shadows together.
Zoom only changes how much of the diagram you see.

## Build a process

1. In the pipeline, select **Parse**. Open the **Box** menu and choose
   **Decision**. Type `Approved?` into **New name** and choose **Add after**.
   The new node joins Parse's group with a connection from Parse.
2. To place a step between existing nodes, select the wire or its caption.
   Name your new step and choose **Insert**. Both new segments keep the
   original direction, label and style. Use **Split chain** to edit each
   segment separately. For a fan-out, split before inserting.
3. Open **New link** to set the arrow, an optional caption and dashed style.
   Drag between two nodes to connect them. A click selects an existing
   connection. Drag either end circle to reconnect it, or pick endpoints
   in the inspector. **From** and **To** follow the arrow.
4. Select a node to change its shape, **Fill** and **Border**. Double-click
   to edit the display name. This leaves the source identifier in place.
   Click the line number to inspect the declaration in **Source**.

**Matrix** is useful when several links follow the same route. Select a
filled cell to inspect a connection or an empty one to create it. A numbered
cell cycles through the matching links. Use **Outline** to find nodes by
name or identifier and connections by endpoint or caption.

## Organize groups and lanes

Select **Validation** in the pipeline. **Add here** puts a new node in
that group. **Add subgroup** makes a nested group. Change the group's color
and choose **Filled** or **Outline**. Click blank space before adding a new
top-level group.

In the review process, select the **Editor** heading. Use **Earlier** or
**Later** to reorder lanes. Enter a new name and choose **Add lane**.
The editor opens **Lanes** because empty lanes have no position on the
rendered page. **Structure** serves the same purpose for BlockDiag groups.
In either view you can select a connection and drag an end circle to a
new task. Split a shared chain first to edit one segment independently.

To change ownership, drag a node to a heading or turn on **Assign** and
drag into a group or lane. The badge names the destination. Drop outside
all areas with **Assign** on to return to **Ungrouped** or **Automatic**.
ActDiag chooses automatic placement from incoming statements and lane
order. The inspector's **Group** or **Lane** menu also works. Turn
**Assign** off to draw connections again.

## Keyboard and recovery

With **Artwork** focused, use the arrow keys to move between items.
Press **C**, move to the destination, and press **Enter** to connect.
The canvas keeps your zoom level while you choose a destination. It pans
to bring an offscreen target into view.
**Esc** cancels. **F2** edits a label, **Home** fits the page and
**Delete** removes an eligible item. Drag blank paper to pan. Scroll to
zoom. **Undo** reverses one operation, including a whole chain split.

Shared declarations and comments can make a rewrite ambiguous. Use
**Source** in those cases and for labels with double quotes or backslashes.
When the renderer cannot identify shapes reliably, use **Structure** or
**Lanes** and **Matrix**. The graphical editor supports up to 64 nodes,
32 groups or lanes and 256 connections. The underlying source remains
available for larger drawings.

See also [diagram editors](diagram-editors-user.md).
