# Build a C4 model in Mermaid

Open [Customer orders](../examples/diagrams/c4.mermaid) in **Diagram**, or
choose **C4 model** in an empty Mermaid file. The left canvas is for
editing. **Rendered** shows the Mermaid worker's layout with your chosen
colors, row counts and label placement.

## Add a database and connect it

1. Click **Order API**. The **in** selector above the canvas now says
   **Store**, so your new element will sit inside that system boundary.
2. Open **New**, choose **Database** and enter `Ledger` as the element
   name. Enter `Posts` in the **Link** field.
3. Choose **Add linked**. The database and its connection appear together.
   One **Undo** reverses both changes.
4. Select **Ledger**, enter `PostgreSQL` under **Technology** and press
   **Apply**. Double-click a card or a relationship to edit its name.
   **Alias** is the identifier used in Mermaid. **Rename** updates all
   endpoints and style directives that reference it.

## Work with a view and its boundaries

- **View** selects Context, Container, Component, Dynamic or Deployment.
  Changing it keeps the existing declarations. The **New** menu puts the
  most relevant types first and includes external counterparts.
- To start with a blank model, enter just the header in **Source**, for
  example `C4Deployment`. Choose **Add** in the canvas. The native preview
  needs a first statement to draw. A new deployment node starts with a
  service you can rename or replace.
- Select a boundary heading to build inside it. Click empty canvas to
  return to **Top level**. Edit **Type** to describe a deployment node
  or boundary. Turn on **Move** to drag a card into or out of a
  boundary. Use the inspector's **Inside** selector to move a whole subgroup.
  Turn off **Move** to draw relationships again.
- Keep a member inside each boundary. **Dissolve boundary** removes the
  enclosure and keeps its members. A boundary that has its own links or
  styling needs those references resolved first.

## Edit relationships and presentation

- Set the **Link** direction and caption, then drag from one element to
  another. You can also select an element, choose **Connect…** and click
  a destination. A boundary heading can also be an endpoint.
  **Escape** cancels. **Matrix** shows sources in rows
  and destinations in columns. Select a dot to inspect its relationship
  or an empty cell to connect two elements.
- Select a line to edit its caption, technology and description. **Reverse**
  swaps the endpoints. **Retarget** applies a new source or destination.
  Both carry the relationship's style along.
- In **Dynamic**, select a step and choose **Earlier** or **Later**.
  The sequence follows source order. Steps stay in their original scope.
  Explicit `RelIndex` values travel with the call. Keep style directives
  directly beside their step or below all the steps.
- **Layout** sets the number of elements and boundaries per row in
  **Rendered**. In the inspector, **Style** adjusts fill, line or text
  colors. To separate crowded labels, change a relationship's horizontal
  or vertical offset. Check the result in **Rendered** before saving.

Use the inspector's **Line** button to reach the original declaration.
For graphical editing, use unique aliases, double-quoted labels and one
call per line. Place styles after the elements they affect. The renderer combines repeated relationships between the
same ordered pair, so those files stay in **Source**. The canvas supports
64 elements including boundaries and 256 relationships. See the
[Mermaid editing guide](mermaid-editor-user.md) for preview and save controls.
