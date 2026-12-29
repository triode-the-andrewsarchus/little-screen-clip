# Design an HDL interface in Ports

Open the [stream adapter](../examples/diagrams/stream.symbolator.v) in Files
and choose **Diagram** and **Ports**. The grey block contains parameters.
The colored sections below hold the pins. Each pin includes its printed
type and range, so you can click the text on either side of the outline.

## Trace a bus width

1. Click `DATA_WIDTH`. The drawing highlights both data ports and shows
   their widths in bits. Choose either port in the inspector to inspect
   its declaration.
2. Select `DATA_WIDTH` again and type `32` in **Default value**.
   Check both width badges before pressing Enter or **Apply default**.
   The HDL keeps the range expression. Escape discards the draft.
3. Drag `TAG_BITS` onto `rx_data`. Only that port takes the new width.
   A drag in the opposite direction also links a port and a parameter.
   Undo restores the previous range.
4. Try the [audio interfaces](../examples/diagrams/codec.symbolator.vhdl).
   Select `SAMPLE_BITS` on **mixer**. At its default of 16, both inputs
   have 16 bits and the mixed output has 17. Rename the generic with F2.
   The two declarations that use it change together. The generic on
   **formatter** is independent. Switch components above the sheet.

Use **Parameter** in Verilog or **Generic** in VHDL to add a positive
width. Select a pin first to propose a name and link it in the same
edit. You can choose a different pin or **No link yet** before adding.

## Arrange and change pins

- Drop a pin on another pin on the same side to exchange them. Drag across
  the symbol to change direction. A label follows the pointer with the
  proposed change. Press Escape before releasing to cancel.
- In the [packet buffer](../examples/diagrams/module.symbolator.v), select
  `bus_io`. Drag the dot beside its range outward to add bits or inward
  to remove them. For an exact width, set the number under **Bus width**
  and choose **Apply pin**. **Flip range** reverses the index order.
- Select a linked pin and choose **Use 16 bits** for a current default of
  16. **Apply pin** replaces the link with that fixed width. Editing one
  pin from a shared declaration keeps the types of the other pins.
- **Port** adds a pin after the selected declaration or at the end of a
  selected section. **Duplicate** copies one pin with its declared type.
  Rename the copy before using it.
- Enter a heading under **Section here** and choose **Start section**.
  Click a section heading to change its title or fill. Drag one named
  section onto another to exchange both groups. **Remove heading** keeps
  the pins.

## Add related signals

Choose **Bundle** to start a ready/valid stream, request/acknowledge
pair, SPI interface or clock and reset group. Set the prefix, heading
and role. For a stream, choose a fixed or parameterized data width.
Check the names and directions in the list before **Add bundle**.
For example, a receiver with prefix `rx` takes `rx_data` and `rx_valid`
as inputs and drives `rx_ready`. The resulting pins are ordinary
declarations you can edit individually.

## Navigate and check the result

Press Ctrl+F or choose **Outline** to search this interface by name,
section or type. Enter selects the first match. The arrow keys follow
the rows on the drawing. Left and Right cross to the nearest pin in
the opposite column. Double-click or press F2 to edit a name. Insert
adds a port. Delete removes an eligible port, unused width or heading.
The + and − keys step a fixed width or a selected numeric default.

**Line** opens the declaration in **Source**. Use Source for names also
used in the implementation, custom types, complex defaults and edits
involving ambiguous comments. Symbolator extracts declarations. Check
the implementation, constraints and connections with your HDL tools
before using the design.
