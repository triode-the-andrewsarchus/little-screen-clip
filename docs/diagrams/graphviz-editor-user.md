# Build a Graphviz diagram

Open [Order delivery](../examples/diagrams/delivery.gv) in **Diagram**.
The **Artwork** canvas shows Graphviz's own layout. Try selecting a node,
a curved arrow, or the title of a cluster. The outline beside the drawing
lets you find a node by its label, identifier or one of its ports.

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
direction. Drag blank space to pan, scroll to zoom and use **Fit to view**
to center the drawing. Use **Wide canvas** for more room. Click **Outline**
to get back to the list of nodes and connections.

## Work with records and ports

- In **Ports**, **Orders** has separate **Paid** and **Hold** rows. Drag
  from a row to a node or another port. You can also select a row and use
  **Connect…**. Press **Esc** to cancel.
- Select **Hold** and change its caption. Its DOT port key `hold` stays
  the same, so existing connections remain attached. **Add port** appends
  a named field to an editable record.
- Select a connection. The **From** and **To** menus change the nodes,
  named ports and compass points. For example, select the link from
  **Orders** to **Pack** and choose **North** on the Pack end. **Auto**
  lets Graphviz pick the side.
- **Matrix** shows connections by node. Click an empty cell to connect
  the row to the column. A numbered cell contains parallel connections.
  Click it again to inspect the next one. Try the
  [undirected map](../examples/diagrams/network.gv) to see symmetric cells.

## Start a graph

A DOT document needs a graph block. Start with `digraph G {}` for arrows
or `graph G {}` for undirected links. Pick a shape in **Node**, enter a
name and choose **Add**. Choose **Record** to start with two named ports.

For a cluster, enter its name and choose **New cluster**. While it is
selected, **Add inside** creates a member and **Subcluster** nests another
group. Graphviz draws a cluster once it has a member. **Ports** also shows
the headings of named subgraphs.

## When to use Source

The **Line** button opens the corresponding statement. Use **Source** for
HTML markup, shared record definitions, moving a node pinned by a connection
inside its cluster, or changing an endpoint set that expands into many
links. Edits to the shared statement affect all those links. In a
`strict` graph an existing pair cannot take another connection.

Custom SVG IDs or layers use **Ports** and **Matrix** for editing, with
**Rendered** for the final layout. For [a file with several graphs](../examples/diagrams/multiple.gv)
or a graph beyond the canvas limits, use **Source** and **Rendered**.
The editor checks each proposed change against the native renderer before
accepting it. Save and Undo use the same text document throughout.
