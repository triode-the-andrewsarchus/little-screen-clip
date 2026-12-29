# Edit Mermaid diagrams

Open a `.mermaid` file in **Diagram**. In an empty draft, hover or Tab
through the examples to preview them. Click a card to try it, or press
Ctrl+F, type part of its name and press Enter. **Source** shows the text
beside the diagram. **Edit text** gives the source the full window.

You can also open a `.mmd` file with a Mermaid header. For a data
diagram put `json` or `yaml` on its own line above an object or array.
Edit the records in **Source** to update the nested view. The preview
uses local Font Awesome Solid and Brands icons and Material Icon Theme
file symbols. It never fetches an icon pack from the network.

In charts, Gantt schedules, journeys and timelines, click the diagram
title to change it or choose **+ Title** to add one. Use Source for
titles set in front matter or embedded in a declaration.

## Models and comparisons

- In [C4 model](mermaid-c4-user.md), add a database inside a system
  boundary and connect it to a service. Switch to **Rendered** to check
  how the native layout places labels and groups.
- Use [Requirements](mermaid-requirements-user.md) to find a missing
  verification, add its evidence and follow the resulting link on the map.
- Choose [Product comparison](mermaid-radar-user.md) to drag scores along
  the spokes of a radar chart. Switch to the table for exact values.
- Open [Disk usage](mermaid-treemap-user.md) to drill into a folder,
  drag a divider to share space or move a file between branches.

## Services, blocks and flows

- Use [Service topology](mermaid-topology-user.md) for servers, stores,
  groups and junctions. Connect two side ports and check the rendered map
  for overlaps. Try [Services](../examples/diagrams/services.mermaid).
- Use [Block diagram](mermaid-blocks-user.md) to position objects on a grid.
  Change how many columns a block occupies or nest a group. Try
  [Blocks](../examples/diagrams/blocks.mermaid).
- Use [Energy flows](mermaid-sankey-user.md) to compare incoming and
  outgoing amounts. Drag a ribbon to change its width or move its endpoint
  to another node. Try [Energy](../examples/diagrams/energy.mermaid).

## Branches and commits

Open [Release branches](../examples/diagrams/changes.mermaid) or choose
**Git history** in a blank draft. Drag a branch name to another lane to
merge, or select a commit to branch from that point. The [Git history
guide](mermaid-history-user.md) also covers cherry-picks, ordering and tags.

## Packet headers

Open [Datagram](../examples/diagrams/datagram.mermaid) to move and split
fields, change the bit order or switch the width notation. The [packet
guide](mermaid-packet-user.md) explains how to work across row boundaries.

## Flowcharts

Try [Order routing](../examples/diagrams/fulfillment.mermaid). The canvas
shows the actual Mermaid drawing. Scroll to zoom, middle-drag to pan and
choose **Fit** to see the whole graph. When zoomed in, click or drag
in the lower-right overview to jump to another step. **Layout** changes
the direction of a simple flowchart. Mermaid positions the steps.

1. Select the **Yes** arrow after **In stock?**. Either the line or its
   label works. Choose a stroke sample to change the line and arrowheads.
   **Reverse** swaps the ends. To send the order straight to **Ship**,
   drag the round handle at the end of the arrow onto **Ship**. You can
   also choose **Move end** and select **Ship** in the list.
2. Enter **Inspect** under **Add step**. Drag the diamond onto the **Yes**
   arrow, or select the arrow and choose **Insert step**. The original
   label stays on the incoming link. One Undo removes the new step and
   rejoins the arrow.
3. Drop a shape on a step to add its successor, or on empty paper to add
   an unconnected node. You can also use **Add after** or **Add node**.
   Drag between two existing nodes to connect them. For a labeled link,
   enter a **Connection label** and choose **Connect to node**.
4. Press Ctrl+F with the source pane closed and type a label or ID.
   Use the arrow keys and Enter to select a match. Escape leaves the
   search or cancels a connection. Double-click a step or arrow to edit
   its label, then choose **Apply label**. Select **Line** to inspect
   the declaration in Source.

To remove a middle step, select **Pack order**. Hover over **Bypass step**
to highlight the two links and their endpoints. The button shows which
steps will connect. Click it to send the **Yes** branch directly from
**In stock?** to **Ship**. The new arrow is selected. One **Undo**
restores the step and both links.

Bypass works on a single route through a step, including steps inserted
into a chain. It keeps the label and stroke of the retained link. If the
step branches, both links have labels or a style would move to another
link, use **Source**. **Delete** still removes an independent declaration.

## Sequences

In a `sequenceDiagram`, add participants or actors. Enter the message,
then drag between headings. To use clicks, choose the sender, select
**Send from here** and click the receiver. Choose the same heading as
receiver for a self-call. **Reply** draws a dashed message. Select a
participant to rename it or add a note. See [Build a sequence](sequence-editor-user.md)
for keyboard controls and insertion points.

Click a message to relabel it, change the line style, insert a reply or
remove it. Drag a message up or down to reorder it within a block.
Activation changes, comments and grouping statements stop a move. Use
**Order** to drag participant columns instead of sending a message.

Try [the local preview sequence](../examples/diagrams/dispatch.mermaid).
Select **else invalid** to edit the branch condition, or select the note
to edit its text. On a simple message, choose **Wrap**, set the last
message and condition, then choose **Loop** or **Alt**. The outline
jumps to the selected message and the headers stay visible as you scroll.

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

Open the [recorder](../examples/diagrams/recorder.mermaid) or its
[PlantUML version](../examples/diagrams/recorder.puml). Select **Recording**,
enter a name and choose **Add next** to create a state and its incoming
arrow together. For a decision choose **Choice**. Drag between states to
add a transition. Type an optional event before dragging.

- Click the **Save** arrow and drag its top ring onto **Paused**.
  The arrow now takes you from **Recording** to **Paused** on Save.
  Use the endpoint lists for distant states. To cancel a drag press Escape.
- To put a step on an existing arrow, select the arrow and enter a name
  under **Insert on this transition**. Choose **Insert state** or **Choice**.
  The original event stays on the first arrow. The optional event in the
  toolbar belongs to the outgoing arrow.
- Choose **Set initial** to move the starting dot's arrow. **To finish**
  leads to the final ring. **Loop** returns to the same state. For composite
  states choose **Open group** to see the transitions inside.
- Switch to **Matrix** to work by source row and target column. A number
  means there is more than one transition. Click again to cycle through them.

### Walk through a state diagram

Click blank space and choose **Walk** to begin at the initial dot. Start
from a specific state by selecting it first. The available arrows light
up. Choose an event in the inspector, click an arrow, or click a destination
with a single matching event. The inspector shows recent steps. Use
**Step back**, **Restart** or **Exit walk**. On a focused canvas Left steps
back and Right follows the only available transition.

Walk stays within the current group. It leaves the file untouched and
treats event text as a label. With an initial dot present, the **unreachable**
menu lists states without a path from that dot. Choose one to locate it.
Use **Source** for concurrent regions, multiple descriptions or custom
arrow syntax.

## Gantt schedules

Open [Prototype build](../examples/diagrams/build.mermaid) and drag **Pin map**
by two days. Check which tasks follow the move. Drag a bar edge to trim the
start or adjust the finish. Escape cancels the preview.

Try a [shift handoff](../examples/diagrams/shift-handoff.mermaid) in hours
or choose **Calendar** to set days off in the [spring release](../examples/diagrams/spring-release.mermaid).
The [schedule guide](mermaid-gantt-user.md) covers milestones, dependencies,
task order and fixed dates.

## Mind maps

Open [Ideas](../examples/diagrams/ideas.mermaid), choose **Inspect** and
press **Tab** for a child or **Enter** for a sibling. Choose the shape
and name in the popup. **Shift+Enter** adds another sibling. Double-click
or press **F2** to rename. Use the chevron or **Space** to fold a branch.

Drag the branch onto its new parent. Press **Ctrl+F** to search or **F**
to focus on a branch. Try [Field study](../examples/diagrams/field-study.mermaid)
for a larger tree. See the [mind map guide](mermaid-mindmap-user.md)
for navigation, reordering and removing a branch.

## Pie charts

In [Build time](../examples/diagrams/build-time.mermaid), drag a divider
to change the two adjacent slices while keeping the total constant. Drag
a value bar in the inspector to change a single amount and the total.
The bars snap to integers when the amounts are whole numbers. Hold Shift
for finer control, or select a slice and enter an exact amount.

Give each new slice a unique name. Use the bars to select zero values,
**Earlier** and **Later** to change slice order, and **Show values** to
include amounts in the rendered legend.

## Quadrant charts

Open [Release priorities](../examples/diagrams/priorities.mermaid).
Enter a name and click to place a point. Double-click empty space to
create a point with a generated name. Drag points to move them or enter
exact X and Y values between 0 and 1. The origin is at the bottom left.
Hold Shift or choose **Snap 0.05** to align points to a coarser grid.

Select a point in the list to reach it when several points coincide.
The inspector also sets the point size and color. Click a quadrant
heading or an end of either axis to change its text.

## XY charts

Try [Daily reviews](../examples/diagrams/reviews.mermaid). Drag Wednesday’s
orange marker through the blue bar to change the target. The completed
count stays the same. Select a series in the legend to reach a marker
that coincides with another. Use **Prev**, **Next** and **Set** to enter
exact values. Whole-number series snap to integers unless you hold Shift.

- Use **Horizontal** to turn the chart. Drag sideways to change a value
  on a horizontal chart. Edit **Y limits** if the file sets a numeric range.
- Enter a name and choose **+ Bars** or **+ Line** to add a series. It starts
  halfway up the scale. Select a series to rename it or switch its type.
  Keep series with individual point labels as lines.
- **+ Category** appends a named column using the selected column’s values.
  Numeric X axes use **+ Column** and calculate the labels. **Earlier**,
  **Later** and **Delete** move or remove a column across all series.
  Complete uneven series in Source before using these tools.

## Kanban boards

Open the [sprint board](../examples/diagrams/sprint.mermaid). Choose
**+ Add card** in its destination column and press Enter to accept the
name. Drag a card onto the insertion line or move the whole column by
its heading. Select a card to change its assignee, ticket or priority.

## User journeys

In [Review design](../examples/diagrams/review.mermaid), choose **+ Step**
in a section heading. Give the step a name, a score and any participants.
Drag a face or click a line in its column to change the score. Drag the
card above the face to move the step itself.

## Timelines

Open [A release](../examples/diagrams/release.mermaid). Add a period to a
section with **+ Period** and add events beneath it. Drag **Order parts**
below **Assemble** in June to move that event, or drag the May card to
move its events together.

On any of these three boards, use the arrow keys to move the selection,
**F2** to rename and **Insert** to add to the current location. The
[planning guide](mermaid-storyboard-user.md) covers board, journey and
timeline gestures and keyboard shortcuts.
