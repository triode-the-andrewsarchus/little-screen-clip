# Edit Mermaid packets

Open [Datagram](../examples/diagrams/datagram.mermaid) in Files and choose
**Diagram**. You can also start with **Datagram** in an empty Mermaid file.
The sample describes a 16-byte sensor message.

## Find a field

Click any field to see its absolute bit positions and byte offset. Bit
positions start at zero and include both ends. **Device ID** runs from 40
through 71, so it crosses the break between two 32-bit rows. Either piece
selects the entire field. Arrows mark the continuation.

Choose **List** to find a field by name or bit number. Searching for
`67` finds **Device ID**. The **Source** column shows how the file specifies
each range. Click the line number in the inspector to see the declaration.

## Change the layout

- Drag the divider between two fields to transfer bits without moving
  anything else. The inspector shows both widths before you release.
  Press Escape to cancel.
- Drag a field onto another to move it to that position. The destination
  marker shows which side it will land on. The inspector arrows move the
  field one position at a time.
- Double-click a field to rename it. Change **Bits** to resize it, moving
  the fields that follow. Choose **Apply** or press Enter in the name box.
- Choose **Range** to store absolute positions such as `8-15`, or
  **+Width** to store a count such as `+8`. The packet can mix both.
  The editor updates affected absolute addresses and keeps fields contiguous.

Use the **Bits per row** presets to change wrapping, or click the number
to enter an exact width. **Descending** puts the lowest bit of each row
on the right. **Bit numbers** controls position labels.
These options update Mermaid's own layout settings. Zoom and **List**
only affect the editor. Check **Rendered** to see the output.

## Add and remove fields

**+ Field** appends to the end. **Insert after** adds a field after the
selection. Choose a width and enter a name, then choose **Add**. You can
also drag in unused space at the end of the last row.

**Split** divides a field in two without moving later addresses. Drag the
new boundary to choose the second field's width, give it a name and choose
**Split** again. **Join next** combines adjacent fields under the first
field's name. **Remove** deletes the selection and closes the gap.

With the map focused, Left and Right follow the fields on screen. Up and
Down follow the starting bit's column. Home and End go to the first and
last fields. Enter or F2 edits the name, Plus and Minus resize by one bit,
Insert appends and Delete removes the selection. Each applied change is
one **Undo** step. **Save** writes the file.

The editor handles `packet` and `packet-beta` with up to 512 fields,
4,096 bits and 1–128 whole bits per row. Use **Source** for larger
diagrams and for layout settings defined through complex expressions.
See [Mermaid editing](mermaid-editor-user.md) for other diagram types.
