# Draw timing diagrams, register maps and logic with WaveDrom

In Files, open a `.wavejson` or `.wavedrom` file and choose **Diagram**.
**Wave editor** also opens for small JSON or JSON5 files recognized as
WaveDrom. For a blank WaveDrom file, choose **Serial transfer**,
**Control register** or **Logic gates**.

Keep **Rendered** visible to check the final WaveDrom artwork. The editor
shows extra details for editing, including cell boundaries, signal names,
markers and probe values. **Hide preview** gives you more room. The line
number beside a selection takes you to its declaration in **Source**.

**Rendered** also displays piecewise analog traces and collections of up to
sixteen register diagrams. Use **Source** to change the analog path or the
collection. Open a single register diagram to edit its fields graphically.

## Retime a transfer

1. Open the [serial transfer](../examples/diagrams/spi.json5). Choose
   **Codes** to show the WaveJSON character in each cell.
2. With **Select**, drag the rising edge on **ready** from cycle 4 to 3.
   The pulse begins a cycle earlier and still falls at cycle 6. A transition
   stops at another transition or a gap.
3. Double-click **Payload**, change **Data** to `Read data`, and press Enter.
   The label covers the whole bus interval. Choose another bus color under
   **Interval** to keep the label, holds and gaps.
4. Choose **Link** and drag from **clock** to **ready**. The editor supplies
   any missing endpoint markers. Enter a label, pick an arrow style and choose
   **Apply**. Click an arrow or use the list in **Links** to edit it later.
5. Switch to **Select** and drag a marker to move all its connections.
   To change its ID, choose a unique letter or digit in **Links**. Remove
   connected links before clearing a marker.

Press Escape during a drag to cancel it. Each completed change takes one
**Undo**, including a link and both of its new markers. Changes stay in the
draft until you choose **Save** or **Save As**.

## Build a timing diagram

| To | Action |
| --- | --- |
| Draw a pulse | Choose **High** or **Low** and drag across a single signal in either direction. The state after the stroke is preserved. |
| Continue a state | Paint **Hold** after its first cell. **Gap** draws a break while carrying the preceding state through it. |
| Set clock polarity or a bus color | Choose **Clock**, **Bus** or **More**. More also includes edge arrows, pull states and any tools that don't fit on a narrow screen. |
| Insert or remove time on one signal | Click a cell and choose **+ Before**, **+ After** or **Delete cell**. Markers later in the lane move with their cells. Move a marker before deleting its cell. |
| Add or copy a signal | Select a lane, then use **+ Signal**, **+ Clock**, **+ Bus** or **Duplicate**. Copies leave marker IDs behind. |
| Arrange signals | Drag a name within its group. Select the first ungrouped signal, enter a group name and the number of consecutive signals, then choose **Group**. Click a member to rename or ungroup. |
| Change timing | Click a name, edit **Period** and **Phase**, then choose **Set**. Hover over a cell to read its cycle on the shared ruler. |

With the timeline focused, use the arrow keys to move by cell or lane.
Type a state such as `0`, `1`, `p`, `x`, `z`, `=`, `.` or `|`. Insert adds a cell
after the selection and Delete removes the selection. Zoom in to move close
boundaries. The [bus handshake](../examples/diagrams/bus-handshake.wavejson)
shows grouped signals, a phase offset and cross-lane links. The timeline
shows cells before cycle zero even when the rendered artwork crops them.

## Lay out a control register

Open the [control register](../examples/diagrams/control-register.wavejson).
With **Arrange**, drag the divider between **DIV** and **MODE** by one bit.
Their total width stays constant. Drag inside a field to reorder it, or
double-click its name to edit the name, attribute and color type.

To divide **DIV** in two, choose **Split**, enter a new field name and click
the middle bit boundary. The low part keeps its metadata. The high part
receives the new name. Use **Resize** to change one field's width or
**+ Field** to append at the high end. A fixed-width register needs free
bits to grow a field or add one. **Rows**, **Low bit left** and
**Low row first** change the layout while preserving declaration order.

## Wire and probe logic

Open [read enable](../examples/diagrams/read-enable.wavejson). Under
**Probe**, turn on **request**. Both **read_en** and **ack** go high. Turn
on **busy** and both go low. Now turn on **retry** to raise **ack** alone.

- Drag a branch onto an input to replace that operand, or onto a gate to add
  an operand. The original branch stays in place. Dragging an output uses
  its signal name.
- Select a gate or input. Choose **Wrap with**, provide another input if
  needed and press **Insert gate**. Use **+ Input** to extend a selected
  gate. Choose **Keep** on a branch to bypass its parent gate.
- Use **Up** and **Down** to change operand order. Renaming an output updates
  references to it. The inspector also lets you add another output.

Probe switches are local to the current draft and reset after edits.
The probe follows single-bit Boolean gates and named outputs. A **?** marks
an unknown result, including arithmetic and feedback.

Use **Source** for subcycle notation, formatted labels, custom expressions
or ambiguous marker IDs. Check **Rendered** before saving. For shared controls
and other diagram types see [Graphical diagram editors](diagram-editors-user.md).
