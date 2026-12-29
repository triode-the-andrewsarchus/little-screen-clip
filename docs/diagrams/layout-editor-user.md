# Lay out draw.io, BPMN and UMLet diagrams

Open a diagram in **Diagram → Layout canvas**. The large drawing is editable.
**Rendered** shows the result from the format's own preview engine. Check it
for typography, custom shapes, arrowheads and other styling details.

In a small window, select a shape and open **Inspect** to edit its label,
size or style. Choose **Layout canvas** to resume drawing. When the shape
palette shows icons alone, hover a shape to see its name.

On diagrams with many labels, **Rendered** may use a fixed-resolution
image. Open **Notes** to check. If text looks soft when you zoom in,
read it on the layout canvas or select the shape in the outline.

## Build a release drawing in draw.io

Open [the release and rollback example](../examples/diagrams/release.drawio).

1. Select **Systems** to see swimlanes, groups, clouds, components, packages
   and other shapes. **Flowchart** has symbols for documents, delays and
   processing steps. Drag a tile to the drawing, or click the tile and then
   the destination.
2. Move **Repository** into the **Deploy** swimlane. A highlighted frame
   shows which container will take the shape. Drop the entire shape inside
   the body, clear of the title. To take a shape out, drop it on the page.
   Drag a frame by its title or border to move its contents together.
3. Double-click the label to rename it. With a shape selected, use its square
   handle to resize, or enter precise **X**, **Y**, **W** and **H** values and
   choose **Set bounds**. Use **Shape**, **Fill** and **Stroke** for styling.
4. Choose **Rollback** above the palette. Click empty paper to show the page
   controls. Choose **Duplicate**, type a name and press Enter. **+ Page**
   creates an empty drawing. Use the arrows beside the page name in the
   inspector to reorder pages. **Rendered** shows the whole document.

In a layered drawing, the layers menu selects the layer for new objects.
Check a layer to show it. Changing visibility edits the file. Relative ports
travel with their parents. Compressed pages stay compressed on save.

### Read and build a circuit

Choose **Circuit** for zigzag and IEC resistors, a single cell, AND and OR
gates, and inversion bubbles. Place a symbol and double-click it to add a
value. The label sits below the component. In an imported drawing the
connection points follow the rotation and flips of the symbol.

Check the **Rendered** view for the finished lettering. For example, a
draw.io label with placeholders enabled can show a document property such
as `%revision%`. The source retains that reference. Names without a matching
property stay visible.

Supported floor plan, process, arrow, and map symbols appear on the canvas
and in **Rendered**. The map uses simplified Natural Earth outlines. Some
network equipment and cloud container symbols use generic artwork.
Supported embedded icons appear in previews. Linked images require a copy
embedded in the drawing to display.

## Route a connection

Select a shape and drag its round handle to another shape, or use **Connect**
and click the destination. Then select the line.

- Drag a segment to add a bend. Drag a bend to move it. Select a bend and
  press Delete or choose **Remove bend** to clear it. Automatic corners in
  draw.io have no handles unless the file contains a waypoint there.
- Drag either round endpoint to a new shape, or choose the two ends in the
  inspector. **Reverse** swaps them when the resulting connection is valid.
- **Auto route** replaces bends with a route that tries to avoid shapes and
  occupied paths. **Straight** removes bends. Rerouting can change where the
  line meets a shape. Use Undo to recover a hand-routed path.
- In draw.io, choose **Start** and **End** arrowheads separately. Toggle
  **Dashed** or pick a stroke color.
- Some imported wires stop at a free point. You can adjust their bends.
  Reconnecting or reversing a wire requires two attached shapes. In UML
  sequences, select a lifeline by its heading or its vertical line.

## Organize work in BPMN

Try [the dispatch process](../examples/diagrams/dispatch.bpmn). Drag a
**Script** task from **Tasks** into the open space in **Shipping**. The
green outline identifies the lane. Red means the shape will not fit or
cannot move there. Moving an activity between lanes of the same pool
updates its assignment. The **Type** menu converts simple tasks and
gateways when their properties can be kept.

A connection inside one process creates a sequence flow. Connecting
compatible activities in different pools creates a dashed message flow.
A flow keeps its type when you reconnect it. A start event cannot receive
a sequence flow and an end event cannot send one.

Open [the order example](../examples/diagrams/order.bpmn) and choose
**Wrap in pool** to enclose its process. Select the pool title and choose
**+ Lane** to make its first lane. Additional rows need room below the pool.
Move neighboring pools first if necessary. Resizing a pool with aligned
horizontal lanes adjusts their widths and the bottom row. **+ Pool** adds
another participant and process. With several diagram planes, pick the one
to edit above the palette.

BPMN previews show authored colors, boundary-event captions and data
inputs and outputs where the file provides layout geometry.

## Edit a UMLet class

In [the class example](../examples/diagrams/umlet/class-relations.uxf),
double-click a field or method to change that line. To add a member,
select the class, choose **Field** or **Method**, type the signature and
press Enter. Use the arrows alongside a member to reorder it within its
compartment. The trash button removes that line. Notes have editable lines
too.

Select a relation to choose its line style and the multiplicity at each end.
Hover over the samples for their names. A UMLet relation follows a shape
when the endpoint touches its border. Drag an endpoint onto a shape to
attach it, or into open space to detach it.

Older UMLet files can use built-in legacy elements without conversion.
The preview reports custom elements that require Java or JavaScript.

## Navigate and check your work

Click empty paper or choose **Outline**. Larger diagrams have a search
field for names, types, object IDs and connections. Press Enter for the
first match. The inspector also links to containing objects and adjacent
connections. **Line** jumps to the XML when it exists as plain text.

Drag empty paper to pan. Use the zoom controls to fit the page. **Snap**
uses a ten-unit grid or the grid saved in the UMLet file. After clicking
the canvas, these shortcuts are available.

| Key | Action |
| --- | --- |
| Page Up / Page Down | Select the previous or next shape or line |
| F2 or Enter | Edit the selection's label |
| Arrow keys | Move a selected shape or bend |
| Shift + arrow | Switch between the grid step and one unit |
| C, then arrows, then Enter | Choose and connect a compatible destination |
| Delete | Remove a selected bend or confirm removal of an object |
| Home | Fit the drawing |
| Esc | Cancel a gesture, placement or edit |

Use **Undo** to reverse a change and **Save** to write it. **Source**
remains available for mixed-format labels, custom stencils, nested process
logic and specialized properties. The layout editor supports up to 16
pages or planes, 128 shapes and 256 connections per drawing. A referenced
object can require removing its connections first.
