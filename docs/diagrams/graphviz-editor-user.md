# Build a Graphviz diagram

Open [Order delivery](../examples/diagrams/delivery.gv) in **Diagram**.
The **Artwork** canvas shows Graphviz's own layout. Try selecting a node,
a curved arrow, or the title of a cluster. The outline beside the drawing
lets you find a node by its label, identifier or one of its ports.

For an exported DOT file with a page box and positions on every node,
the preview keeps the supplied layout unless you specify an engine.
Very wide drawings fit on the page. Zoom in to read the labels.
Instructions in comments, such as a separate map-coloring command,
are never executed.

## Try an edit

1. Click the arrow between **Basket** and **Payment**. Two links share one
   DOT statement. Choose **Split chain** to give each link its own label
   and style. Both links keep their previous options.
2. Enter `Checkout` in **Label** and press **Apply**. Try a different arrow
   shape, width or line color. **Undo** steps back one change at a time.
3. Click **Payment**, type `Receipt` in **New name** above the canvas and
   choose **Add after**. One action adds the node to the same cluster and
   connects Payment to it. Drag between two existing nodes to add a link.
4. Select **Receipt**. Use **Group** to move it to **Delivery**. You can
   also turn on **Assign** and drag a node into a cluster or out onto blank
   space. Turn **Assign** off to draw links again.

Graphviz lays out the graph after each edit. **Flow** changes the layout
direction. **Routes** lets you draw all connections as curves,
straight lines, angled paths or right angles. Try **Orthogonal** on the
delivery example, then **Undo**. Graphviz can move labels away from
right-angle lines or bypass named ports. **Spline** works well when the
attachment point matters.

Drag blank space to pan, scroll to zoom and use **Fit to view** to center
the drawing. Use **Wide canvas** for more room. Click **Outline** to get
back to the list of nodes and connections.

## Reconnect an existing arrow

1. Click the green arrow from **Orders** to **Pack**. Drag the circle
   nearest Pack onto **Review**. The line keeps its style and its **Paid**
   port at Orders. Press **Undo** to restore the original connection.
2. Select the green arrow again. Drag the other circle back onto **Orders**
   and choose **Hold** in the port menu. Dropping onto a different node
   without the previous port lets you choose **Whole node**. Press **Esc**
   during a drag or in the menu to cancel.
3. Choose **Reverse** to swap the ends of a directed link. Each port and
   compass point stays with its node. **Arrows** changes the drawn tips
   while keeping the DOT statement order. **Both** lets you choose the
   two tips separately.

Zoom in if the end circles are too close together. The outermost ends of
a chain can move independently. Choose **Split chain** before moving a
shared middle end. A link inside a cluster can also define membership,
so choose another node in that cluster.

## Work with records and ports

- In **Ports**, **Orders** has separate **Paid** and **Hold** rows. Drag
  from a row to a node or another port. To move a connection, select it
  and drag an end circle to the new row. Dropping it on a node header
  chooses the whole node. You can also select a row and use **Connect…**.
  A caption without a DOT port key can be renamed. Choose a named port
  for the connection.
- Select **Hold** and change its caption. Its DOT port key `hold` stays
  the same, so existing connections remain attached. **Add port** appends
  a named field to an editable record.
- Select a connection. The **From** and **To** menus change the nodes,
  named ports and compass points. For example, select the link from
  **Orders** to **Pack** and choose **North** on the Pack end. **Auto**
  lets Graphviz pick the side. If a port key also names a compass point
  such as `e`, choose **Auto** before reconnecting to that node.
- **Matrix** shows connections by node. Click an empty cell to connect
  the row to the column. A numbered cell contains parallel connections.
  Click it again to inspect the next one. Try the
  [undirected map](../examples/diagrams/network.gv) to see symmetric cells.

## Start a graph

A DOT document needs a graph block. Start with `digraph G {}` for arrows
or `graph G {}` for undirected links. Pick a shape in **Node**, enter a
name and choose **Add**. **Node** inherits the current defaults. Choose
**Record** to start with two named ports. To change the shape of an
ordinary node later, select it and open its shape under **Appearance**.

For a cluster, enter its name and choose **New cluster**. While it is
selected, **Add inside** creates a member and **Subcluster** nests another
group. Graphviz draws a cluster once it has a member. **Ports** also shows
the headings of named subgraphs.

## When to use Source

The **Line** button opens the corresponding statement. Use **Source** for
HTML markup, shared record definitions, moving a node pinned by a connection
inside its cluster, editing cluster ends marked with `lhead` or `ltail`,
or changing an endpoint set that expands into many links. Edits to the
shared statement affect every link in the set. In a
`strict` graph an existing pair cannot take another connection.

Custom SVG IDs or layers use **Ports** and **Matrix** for editing, with
**Rendered** for the final layout. For [a file with several graphs](../examples/diagrams/multiple.gv)
or a graph beyond the canvas limits, use **Source** and **Rendered**.
The editor checks each proposed change against the native renderer before
accepting it. Save and Undo use the same text document throughout.
