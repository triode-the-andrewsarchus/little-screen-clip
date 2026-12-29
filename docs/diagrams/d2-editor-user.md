# Edit a D2 graph

Open [the file manager example](../examples/diagrams/portal.d2) in
**Diagram → Graph**. Start on **Artwork**. D2 draws the diagram and lays it
out again after each change. **Outline** lets you search by label, key,
field name or connection.

## Build and connect shapes

1. Select **Browser**. Open the **Box** menu above the drawing and choose
   **Decision**. Enter `Confirm` in **New name** and choose **Add after**.
   The decision joins the same group with an incoming arrow from Browser.
2. Select the **File manager** frame. Enter another name and choose
   **Add inside** to make a child without a link. **Add** creates an item
   at the top level. Choose **Group** in the shape menu to make a package
   that can receive children.
3. Open **New link** to choose a direction, optional caption and dash style.
   Drag from one shape to another. You can also select a starting item,
   choose **Connect…** and click the destination.
4. Select a connection. Drag an end circle onto another shape or field to
   reconnect it. The endpoint menus also work on short and overlapping
   lines. **From** and **To** follow the arrow. Unoriented and two-way
   links have **End A** and **End B**.
5. Select a shape to change its symbol, **Fill** or **Border**. Double-click
   its body to edit the display name. The underlying D2 key stays the same.

To move an item between containers, use **Assign** and drag it into a group.
Drop it on empty paper to take it out. You can also change **In** in the
inspector. The editor updates the affected paths in their original scopes.
A reference that starts with `_.` goes up one level. Turn **Assign** off
to draw links again.

In [the pipeline](../examples/diagrams/pipeline.d2), select the middle
arrow. Its direction belongs to that segment. Its caption and style apply
to all three arrows in the chain. Choose **Split chain** before changing
one caption, moving a shared endpoint or removing just one link.

## Edit a database or class

Open [Posts and Users](../examples/diagrams/tables.d2). Select
`Posts.user_id` and change **Name** to `owner`. Change **Type** and
choose **Apply**. The existing Author connection follows the renamed field.
Choose **Primary**, **Foreign**, **Unique** or **None** to set a simple
SQL constraint. Both `sql_table` and `sql-table` are recognized. The editor
keeps the spelling of an existing constraint when changing its kind.

Select the table heading and enter a new field and type. Choose **Add
field**, then drag the new row to another field. Use **Up** and **Down** to
swap neighboring declarations when they occupy separate lines. A class
displays fields before methods. Preserve a class member's visibility prefix
when renaming it.

When no engine is specified, graphs with SQL field connections use the
bundled ELK engine to attach lines to rows. An explicit engine choice
wins. Dagre may route to the table as a whole. Use **Ports** to see or
change a specific field connection in that case.

## Open a drawing with a layout directive

A leading `layout: sequence` draws lifelines. With `numbered: tinted`, the
preview places a colored number beside each simple message caption. A
leading `layout: grid` can place up
to 256 cells in a rectangular map. Use a different simple name for each
cell and `_` for an empty space. Give a column a `fit` width or assign
it a positive relative weight. Cycle layouts can arrange simple groups of
three to sixteen boxes on a ring.

Previews show up to sixteen boards on one sheet, including the root and
any layers, scenarios or steps. Use **Source** to edit their contents.
The sheet preserves board names and step order. Web images can use
[registered offline copies](diagram-editors-user.md#offline-pictures).
The preview also draws known icons from its bundled collection.
For a web image labeled as a phone,
cache or service it can show the corresponding device or service symbol.
Other images keep a placeholder and their labels. Opening a drawing never
downloads the images or opens a linked file.

Connection lines retain fractional stroke widths. Shape borders and
some decorations use whole pixels. Small ordered groups can follow their
own flow axis. Spacing and alignment can differ between native engines.

## Navigate and check changes

- Drag empty paper to pan, scroll to zoom and press **Home** to fit.
  **Wide canvas** makes room for larger drawings.
- With the artwork focused, use the arrow keys to select a nearby item.
  Press **C**, move to a destination and press **Enter** to connect.
  **Esc** cancels an unfinished connection or drag.
- **F2** or **Enter** focuses the selected label or type. **Delete** removes
  eligible standalone items. Remove dependent links first.
- **Ports** shows source relationships as cards beside a rendered preview.
  Select a connection, then drag an end circle to a field or a card.
  Shared chain endpoints stay fixed until you choose **Split chain**.
- **Matrix** shows node pairs. Select an empty cell to connect the row to
  the column or select a marked cell to inspect its connections.
- Choose **Line** in the inspector to visit the declaration in **Source**.
  Use Source for computed labels, complex constraints, patterns, layers
  and edits that involve comments or unresolved references.
- The editor checks each proposed change before applying it. **Undo**
  restores the previous text in one step. Use **Save** to write the file.
