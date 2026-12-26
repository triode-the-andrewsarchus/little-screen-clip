# Native drawing text and resizing

The Text tool creates standalone text at the clicked canvas position. The
docked Text section edits existing standalone text and reciprocal rectangular
labels; Add label creates both binding directions on a selected empty rectangle.

Corner handles resize admitted unrotated shapes, images, standalone text and
unbound nondegenerate paths/freehand. Live previews transform actual retained
artwork; image crop/flip/assets and path pressures remain intact. Rectangular
labels retain alignment, and simple bound arrows use the existing endpoint and
label updater. Export-origin offsets are accounted for in the live affine.

Rotated/group/frame, elbow/fixed-segment, wrapped-label and unsupported binding
cases refuse with source-edit guidance. Labels must fit; full text reflow and
perfect editor parity are not claimed. Effect fallback hides resize handles
rather than pretending to transform unsupported raster artwork.

The tools occupy one centered icon row with keyboard shortcuts: H pans, V
selects, R/D/O draw shapes, A/L draw connections, P draws freehand and T creates
text. Stroke/background swatches, line widths, sloppiness and opacity live in a
fixed left sidebar. Text drafts use that same sidebar, retaining the existing
Apply/rejection/undo semantics; no detached inspector window is created.

Zoom, actual size and Fit controls sit below the canvas. The host keeps its
existing Save and Undo/Redo owners. Properties scroll inside their own bounds
when the host is short; the artwork never moves behind the sidebar.

## Arrange a selection

Press **V** and drag a box around two or more independent shapes or text
items. Shift-click to add or remove individual items. In **Arrange**,
choose **Middle** to line up centers in a row or **Center** to line them up
in a column. **Space X** and **Space Y** distribute
three or more items with equal gaps between edges. Leave enough room for
the shapes first. Bound labels and ordinary arrow endpoints follow the
shapes. Leave connectors out of the selection. Groups, rotated shapes,
frames and locked items can prevent the operation.
