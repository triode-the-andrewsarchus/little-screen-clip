# Build a Mermaid mind map

Open [Ideas](../examples/diagrams/ideas.mermaid) in **Diagram** or choose **Mind map** in an empty Mermaid document. Use the large map to work on branches. **Rendered** shows Mermaid’s own layout, colors and formatting for the full document.

## Build a branch without leaving the keyboard

1. Click **Inspect**. Press **Tab** to add a child. You can also click the **+** beside the selected topic or choose **New topic**.
2. Choose **Box** and type `Search`. Press **Shift+Enter** or choose **Add another**. The box appears under **Inspect** and the next sibling starts with the same shape.
3. Type `Filter` and press **Enter**. Press **F2** or double-click the new topic to rename it.
4. Press **Ctrl+Up** to move **Filter** before **Search**. Press **Shift+Tab** to move it up a level, just after the **Inspect** branch.

While the map has focus, **Enter** starts a sibling after the selected branch. At the center it starts a child. Inside a name field, **Enter** applies the name. **Escape** closes the current form. Each accepted change gets its own **Undo** step.

## Find your way around a larger map

Open [Field study](../examples/diagrams/field-study.mermaid). Choose **Fold branches** to see the four main subjects. Press **Ctrl+F**, type `coast` and press **Enter**. The editor finds the topic by its ID, opens the path to **Inlet (east)** and brings it into view. Press **F** or choose **Focus branch** to work on the inlet and its two children. **Whole map** or **Escape** returns to the full map.

- **Outline** follows the order of the source. Dots match branch colors. Numbers count immediate children. Click a row to go there. Search includes folded topics and topics outside the focused branch. Use Up and Down to choose a match.
- On the map, Up and Down visit visible topics in outline order. Left and Right follow the connecting lines inward or outward. **Home** fits the map at its root. **End** jumps to the last visible topic.
- Click a disclosure arrow or press **Space** to fold or reopen one branch. **Expand all** opens the branches in the current view. Folding and focusing leave the document and its rendered output unchanged.
- Drag the background to pan, scroll to zoom and choose **Fit** to frame the current view.

## Reshape and move topics

Open **Topic** to change a name or shape and inspect its ID, icon or class. **Line** opens the matching declaration in **Source**. A disabled shape would lose information such as an explicit ID. Keep a shape around names that contain parentheses or brackets.

Drag a branch onto its new parent. The map highlights a valid target and shows its name before you drop. For a distant parent, use **Parent** under **Topic**. A move takes the entire branch, including decorations and descendants.

Use **Earlier** and **Later** or **Ctrl+Up** and **Ctrl+Down** to reorder siblings. **Ctrl+Right** nests the branch under its previous sibling. **Ctrl+Left**, **Shift+Tab** or **Outdent** raises it one level. **Delete** or **Remove…** asks before removing a whole branch.

Use **Source** for Markdown, icons, classes, multiline labels, branches with comments that need placing during deletion, and maps beyond 256 topics. You can still move a branch with a supported single-line Markdown label.

[More Mermaid tools](mermaid-editor-user.md)
