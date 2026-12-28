# Edit Mermaid treemaps

Open [Disk usage](../examples/diagrams/storage.mermaid) in Files and choose
**Diagram**. You can also start with **Disk usage** in a blank Mermaid file.
This example divides 100 GB between media, projects and system files.

## Read the map

Larger tiles represent larger values. Each group shows a total for its
contents. A tile's percentage uses the open group as the denominator.
For example, **Video** is 30% of the disk. Double-click **Media** and it
becomes 50% of that group's 60 GB.

- Click a tile or group heading to select it. Hover for its exact value.
- Double-click a group heading or choose **Open** to explore it. Use the
  path above the map to return to **All** or any parent group.
- Choose **Outline** to see the hierarchy, values and shares in a list.
  This includes tiny entries and zero values that have no visible area.

The editor keeps entries in source order. Check **Rendered** to see
Mermaid's final arrangement, colors and label formatting.

## Adjust values

Drag a divider to redistribute the total between the branches on its two
sides. The map previews the new sizes. Hold Shift for finer steps and press
Escape to cancel. Releasing updates the affected items together and keeps
their combined value exact.

Double-click an item to set its **Value** directly. Press Enter or choose
**Set**. To resize an entire group, select its heading, enter a **Total**
and choose **Scale**. The editor distributes the new total in proportion
to the items' old values. An all-zero group gets equal shares.

Use **Split** to divide one item into two siblings. Name the new item and
assign part of the original value to it. The new item inherits the original
item's style.

## Rearrange the hierarchy

Choose **+ Item** or **+ Group** to add entries to the open group. A new
group starts with one named item and its value. Select an entry to rename
it. If the file defines classes, the palette button lets you apply one or
restore the default style.

Drop an entry on a group heading to move it there. Drop on a sibling item
to exchange positions. **Move to…** also reaches groups outside the current
view. The up and down buttons move whole branches earlier or later in the
file. **Remove** asks before deleting a populated group.

With the map or outline focused, Up and Down follow source order. Left
visits the parent and Right visits the first child. Enter opens a group or
focuses the value field. Backspace goes up one level. F2 edits a name.
Plus and Minus adjust the value or group total.

Each operation is one **Undo** step. Click a line number to inspect its
declaration in **Source**. **Save** writes the draft.

The editor accepts `treemap` and `treemap-beta`, up to 512 entries and
24 levels. Use nonnegative values with up to six decimal places and a
combined total up to 10¹². Use **Source** for class definitions, multiline
names or groups with interleaved metadata. See the
[Mermaid editing guide](mermaid-editor-user.md) for other diagram types.
