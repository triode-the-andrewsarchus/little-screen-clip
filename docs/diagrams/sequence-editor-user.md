# Edit a sequence diagram

Open [the nested request](../examples/diagrams/orders.seqdiag) in Files
and choose **Diagram → Sequence editor**. The timeline is editable.
**Rendered** shows how the file's own renderer lays out the same source.
Use **Hide preview** for more inspector space. The editor also works with
[Mermaid sequences](../examples/diagrams/dispatch.mermaid) and
[PlantUML sequences](../examples/diagrams/sequence.puml).

## Follow a request

Click **Open file**. Its **HTML** return has an outline and a highlighted
row number. Select **Return #4** in the inspector or press **P** to jump
there. Press **P** again to go back. Each end of a SeqDiag call has its own
caption. Changing either endpoint of a simple pair updates both arrows.

Click a participant header to inspect its name, source identifier and
messages. Clicking another header changes selection. Choose **Outline**
or press **Ctrl+F** to search by participant name, identifier, message
caption or note. Press **Enter** to jump to the first result, then use
the arrow keys to continue along the timeline. Click the line number in
an inspector to see the corresponding source.

## Send a message

1. Open [the preview request](../examples/diagrams/request.seqdiag).
   Enter a participant name and choose **Add participant**. On narrow
   screens this button reads **Add**.
2. Type the caption in **Message**. Pick **Request** or **Reply**.
   In SeqDiag, **Call + return** gives you a second field for the result.
   In a narrow window, choose the message type from the menu.
3. Drag from one participant header to another. You can also click a
   sender, choose **Send from here** and click the recipient. For a
   self-message choose that same participant as the recipient.
4. To send with the keyboard, select a participant and press **C**. Use
   the arrow keys to choose a recipient, then press **Enter**. **Esc**
   cancels the pending message.

Messages normally go **At end**. Select a row to choose **Before** or
**After** in the position menu. A blue line marks the insertion point.
For a SeqDiag call, choose **Inside** to insert immediately before the
return. The existing call and any nested messages stay together.

The **+** at the end of a selected row, or **Insert**, starts the next
message from that row's receiver. Choose a new recipient to continue.
On a call this places the new message inside the call. On its return this
continues after the pair.

## Refine the timeline

- Select a message and drag an end circle into a different participant
  column. The endpoint menus are useful when columns are close together.
  For simple SeqDiag pairs the preview moves both arrows and their
  activation bars during the drag.
- Double-click a label or press **F2** to edit. Use the inspector for
  arrow style, SeqDiag line color and side notes. **Insert reply** uses
  the caption from the message field.
- Drag a message to another row to change its order. Use **Wrap**, select
  the last message and enter a condition to create a loop or alternative.
  Movement and wrapping stay inside uninterrupted runs of statements.
- Turn on **Order** to drag participant headers without sending messages.
  Turn it off to resume drawing. Grouped participants have their own
  inspector. Select the colored group heading to change its members.
- Use **Up** and **Down** for timeline rows. From a message, **Left** goes
  to the sender and **Right** to the receiver. **Home** goes to the first
  participant and **End** to the last event. **Delete** removes an
  independent message, an eligible note or both halves of a simple call.
  **Undo** reverses the whole edit.

Activation markers, chained statements, nested calls and comments can
restrict a structural edit. Use **Source** for those changes and for
multiline or escaped captions. The graphical limits are 64 participants,
256 messages and 512 timeline rows.

See [diagram editors](diagram-editors-user.md) for preview, undo and
saving controls shared across formats.
