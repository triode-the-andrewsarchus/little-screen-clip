# Arrange a Mermaid block diagram

Open the [build pipeline](../examples/diagrams/blocks.mermaid) in **Diagram** or choose **Block diagram** in a blank Mermaid file. The editor recognizes both `block` and `block-beta`. The grid shows where you can place blocks. **Rendered** shows the native Mermaid output, including the document’s styling and spacing.

## Add a step to a connection

1. Find the dashed cell between **Cache** and **Package**. Click its **+** and enter `Sign`.
2. Pick a shape and leave **Split cache → pack** checked. Click **Place**. The new block occupies the gap and the old link becomes two links. **Undo** reverses the whole operation.
3. Repeat with the checkbox cleared to fill the gap without changing the link. Check **Rendered** for overlaps. Mermaid draws direct connections, so a block placed between the endpoints can cover a line.

You can also drag **Block**, **Group** or **Gap** from the toolbar, or choose **Shapes** and then click the grid. Drop at a block’s left or right edge to insert before or after it. The plus signs along the bottom start a new row.

## Organize the grid

- Click **Grid** to set the column count. **Auto** puts the contents in one row. Each group has its own **Columns** control.
- Select a block and drag the square grip at the lower right to change how many columns it occupies. **Span** also accepts an exact count. Mermaid fills rows in declaration order. A wide block starting near the right edge can extend past that edge. Add a gap before it or move it to the next row.
- Drop one block on the center of another to swap them. Move a block into a spare cell to leave a gap at the old location. A gap can cover several cells. Click its outline to resize it or remove it.
- Select a block and choose **Group** to wrap it. Use the plus signs inside the frame to add children, then select the frame to change the nested grid. **Ungroup** keeps the children. **Remove** asks for confirmation before removing a group or a connected block.
- Double-click a block to rename it. Select it to change its shape and fill. Arrow blocks have direction controls. Labels can change independently of the IDs used by links and styles.

## Connect and navigate

Drag the round handle on the right of a block to another block, or choose **Connect** and click the endpoints in order. Select a line to add a label, change its style, reverse it or remove it. Keep labels short on links between adjacent cells. An extra gap makes room for a longer label.

Click the canvas to use the keyboard. Arrow keys select nearby siblings. Alt with an arrow moves a block. Shift with Left or Right changes its span. Press Insert to add, Enter or F2 to edit, Ctrl+D to duplicate a block, Ctrl+G to group it and Delete to remove it. For a keyboard connection, press C, select a destination with the arrow keys and press Enter. Press Escape to cancel a tool or close a form without applying its changes.

Drag the background to pan, scroll to zoom and use **Fit** to see the whole grid. Select an entry in **Outline** to bring it into view. **Line** opens the corresponding declaration in **Source**.

Use **Source** for advanced CSS, multiline labels and diagrams beyond the editing limits. When links also declare blocks, a layout change can separate the declarations and links to preserve their positions. Save and Undo work through the same text document.

[More Mermaid tools](mermaid-editor-user.md)
