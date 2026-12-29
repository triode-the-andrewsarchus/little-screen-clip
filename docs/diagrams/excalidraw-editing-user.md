# Draw and connect shapes in Excalidraw

Choose **Diagram** in a `.excalidraw` file. Press **V** to select, **H**
to pan, or use the middle mouse button to pan without changing tools.
Scroll to zoom. The controls below the drawing include **Fit** and **1:1**.
**Fit** keeps the whole drawing in view when you resize the window.
Pan, zoom or choose **1:1** to keep your own view through a resize.
When part of the drawing is out of view, click or drag in the lower-right
overview to center another part at the same zoom. This also works with a
drawing tool active.

In an empty file, **Blank whiteboard** starts at 100% so the first drag
uses the size you draw. Choose **Connected shapes** for an editable example.
Open **Notes** to check compatibility warnings.

If a label in an imported drawing is wider than its saved text box, the
preview shrinks the label to fit. Opening the file preserves the saved
text and font size. Free text keeps its original size.

## Place and label a shape

Drag to draw a rectangle (**R**), diamond (**D**) or ellipse (**O**).
Press **P** to draw freehand. The sidebar shows the stroke, fill, texture,
width, line pattern, finish and opacity controls for the current tool or
selection.

- Double-click a shape to add or edit its label. **T** creates standalone
  text at the next click. Type in the sidebar, pick a font, then drag the
  size value or choose a preset. Pause typing to preview the label on
  the drawing. The selection handles disappear during the preview.
  Apply or cancel the text to use them again. If the words do not fit,
  the drawing keeps the old label and shows a message below it.
- Choose **Apply text** or press **Ctrl+Enter** to accept the text and
  formatting in one undo step. **Cancel** restores the original label.
  **Save** writes only applied changes.
- Use **Left**, **Center** or **Right** to align a label. A shape label
  also has **Top**, **Middle** and **Bottom** positions. **Fit** centers
  the label and reduces its font size if needed.
- Turn on **Wrap** to let the label break across lines inside its shape.
  For example, double-click **Capture** in [Connected shapes](../examples/diagrams/drawing.excalidraw),
  type `Review comments`, check **Wrap** and choose **Fit**. Both words
  stay at 24 px on separate lines. Double-click again to edit the phrase.
  Only breaks you typed appear in the text field.
- To keep a phrase together, clear **Wrap** and use **Fit**. Enlarge the
  shape if the letters become too small. Long unbroken words can also
  need a larger shape.
- Choose **Remove label** to keep the object and its connections.
- Select a shape and drag a corner to resize it. Standalone text and images
  keep their proportions. A label belongs to its shape. Clicking either one
  selects the shape, and moving the shape carries the label with it.

## Turn an object

Select one shape, standalone text item or image. Drag the round handle above
it. Hold **Shift** to snap to 15° steps. The number beside the handle shows
the current angle. **Esc** cancels a drag.

For a precise angle, scroll to **Angle** in the inspector. Enter degrees
and press **Enter**. The two curved arrows turn the selection a quarter
turn left or right. **0°** resets its orientation.

Try turning the green oval in the [text and image drawing](../examples/diagrams/drawing-text-resize.excalidraw).
The label turns with the oval. A centered connection meets the edge facing
the next point of the arrow. Drag a corner to resize along the rotated
edges while the opposite corner stays put. **Undo** restores the object,
its label and the attached end of the arrow together.

## Sketch a shape with the pencil

Choose **Pencil** (**P**) and enable **Hold for shapes**. Draw a
rectangle, diamond, oval, line or arrow in one stroke. Pause for just
over half a second with the button down. If the sketch is recognized,
the canvas shows the shape and the sidebar names it. Release to create
an ordinary editable shape. The pencil stays active for the next stroke.

Keep drawing or hold **Alt** as you release to keep the original ink.
Small strokes and unrecognized marks stay freehand. A sketched arrow
starts unattached. Use **A** for arrows that follow other objects.

## Connect two shapes

Press **A** and drag from one shape to another. Highlighted shapes accept
the arrow. Its ends stop at their outlines and follow them when they move.
A second arrow between the same shapes can take a separate path. Hold
**Alt** or clear **Attach to shapes** to draw a free arrow. Use **L** for
a plain line.

Double-click an arrow to add a caption, or select it and choose **Add
label**. Drag the caption to bend the arrow. It stays on the middle of
the route as the endpoints move.

Select a connection and use the handles on its path.

- Drag an end to a shape to attach it, or onto empty space to release it.
  A filled handle marks an attachment. **Detach start** and **Detach end**
  release the indicated end without moving it.
- A square handle marks a pinned attachment on an imported arrow. You can
  bend the arrow and edit its caption while the end stays pinned. To move
  that end, detach it first. **Undo** restores its original attachment.
- Drag a small **+** between two points to insert a bend. Drag a bend to
  reposition it. Choose **Remove bend** or press **Delete** while that bend
  is selected. **Straighten** removes all bends.
- Pick the **Start** and **End** symbols independently. The first sample
  in each row removes the tip.

Use **Source** for fixed segments, elbowed routes, custom bindings, rotated
paths and wrapped text outside shapes. Ungroup objects before turning
them. Some effects use a raster preview and
disable corner resizing. Changes share the editor's **Undo** and **Redo**.
**Save** writes the updated drawing.

Embedded SVG illustrations made of simple shapes and paths can appear as a
single image in the preview, including icons with simple color styles.
The editor keeps the original attachment when saving. Check preview
warnings for missing artwork, such as illustrations with external links
or further embedded images. A dense drawing can use a raster preview and
look softer at high zoom.

If an attachment is missing or damaged, you can supply a
[registered picture](diagram-editors-user.md#offline-pictures) using the
`fileId` shown in **Source**. **Notes** reports when the preview uses a
registered copy. Saving keeps the original attachment. A working embedded
image always takes priority.

## Line up objects

Try the [publishing board](../examples/diagrams/publishing.excalidraw).
Drag **Review** between **Draft** and **Publish**. A dashed guide marks
the shared edge and matching numbers show equal gaps in drawing units.
Release to move the card and its label together. **Ctrl+Z** undoes the move.

**Snap** is on when you open the editor. Near another shape, the moving
selection aligns to its edges or center. Dragging the end of a line, a new
shape or an unlocked corner also picks up alignment guides. Freehand marks,
attached arrows and proportional image resizing keep their own behavior.
Hold **Alt** during a drag for free placement. Click **Snap** or press
**S** while the drawing has focus to toggle guides. **Escape** cancels a
drag without moving the objects.

## Arrange a selection

Press **V** and drag a box around two or more independent shapes or text
items. Shift-click to add or remove individual items. In **Arrange**,
choose **Middle** to line up centers in a row or **Center** to line them up
in a column. **Space X** and **Space Y** distribute
three or more items with equal gaps between edges. Leave enough room for
the shapes first. Bound labels and ordinary arrow endpoints follow the
shapes. Arrows can be inside the selection. Groups, rotated shapes,
frames and locked items can prevent the operation.

## Manage overlapping objects

Choose **Layers** below the canvas. The top row is the frontmost object.
Search for a label, type or ID to find a shape hidden behind another one.
Click its row to select it or double-click to center it. Drag the row above
or below another row to change the drawing order. Choose **Properties** to
return to styling.

The selection actions appear below the drawing. In smaller windows use
**Actions**. These shortcuts work while the canvas has focus.

| Action | Keys |
| --- | --- |
| Select all available objects | Ctrl+A |
| Move by one unit or by ten units | Arrow key or Shift+arrow key |
| Duplicate the selection and select the copy | Ctrl+D |
| Group the selection | Ctrl+G |
| Ungroup the outermost group | Ctrl+Shift+G |
| Bring to front or send to back | Ctrl+] or Ctrl+[ |

To reuse a connected pair of shapes, draw a selection box around **both
shapes and the arrow**, then choose **Duplicate**. The copy has its own
labels and connections. If you copy just an arrow, its ends are free.
