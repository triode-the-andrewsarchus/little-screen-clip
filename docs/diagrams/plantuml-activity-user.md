# Draw a PlantUML activity

Open [Review a change](../examples/diagrams/activity.puml) in Files and select **Diagram**. **Activity diagram** shows the editable flow. **Rendered** shows the actual PlantUML output with the document’s styles and swimlanes. **Source** opens the original text.

## Build a path

Click the arrow above **Checks pass?**. Type a new action name and press Enter. PlantUML supplies the connecting arrows. **Undo** removes that edit.

To choose the tool first, drag **Action**, **Decision**, **Fork** or **While** onto a highlighted plus. You can also click the tool, then click a plus. Press Escape to cancel placement or discard an open step form. **More** includes a switch, split, group, repeat loop and start or end symbols. A stop can only go at the end of a path.

When creating a block, enter the condition or name and any initial actions. For example, drag **Decision** between **Request review** and **Merge change**. Enter `Approved?`, `Publish` and `Request changes`. The two paths and both actions are a single edit. Leave either action blank to fill its path later from the plus.

## Change a decision or loop

- Double-click a step or a path label, type the replacement and press Enter. For a loop you can change its condition, repeat label and exit label together. A **While** loop tests before running its body. A **Repeat** loop tests afterward.
- Select an action and choose **Wrap…** to keep it as the first step inside a decision, loop, group or parallel block.
- Select a decision to add an **else** or **else if** path. A switch offers **Add case…**. Use **Add path…** on a fork or split. To remove an additional path, move its steps out first and select its label.
- Drag a step to a plus to move it. Dragging the decision moves its whole block. Drag one path label onto a sibling label to exchange their contents while keeping the labels in place.
- Select a step for **Duplicate** or **Remove**. Removing an entire block requires a second click. With the canvas focused, use the up and down arrows to navigate, Alt with an arrow to reorder siblings, Ctrl+D to duplicate and F2 to edit.

## Style and assign actions

Select an action to choose its shape and fill. The checkerboard clears an explicit fill. **Add swimlane** places the whole activity in its first lane. Select an action and open its lane button to assign it to a different lane or create another. **Rename lane** changes every occurrence of the lane name.

The map labels actions by lane. A step moved across a lane boundary uses the destination’s lane. Blocks that contain lane changes stay fixed. Use **Source** for lane aliases and advanced formatting.

## Navigate a larger file

Click the background or **All steps** to search the outline by name, kind or lane. Select a result to bring it into view. Drag the background to pan and scroll to zoom. Use the fit button to see the whole flow again. The rendered preview has its own zoom controls.

Choose **Line** on the selected step or path to jump to its source. Use **Source** for legacy `(*)` transitions, preprocessing directives or syntax the map cannot safely interpret. If a proposed change fails validation, the original text stays intact.

[More diagram editors](diagram-editors-user.md)
