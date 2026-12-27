# Draw and edit Sankey flows in Mermaid

Open [Energy flows](../examples/diagrams/energy.mermaid) in Files and choose
**Diagram**. Or open an empty Mermaid file and start with **Energy flows**.
The editor works with both `sankey` and `sankey-beta` diagrams.

Each colored bar represents a node. A ribbon carries a quantity from the bar
on its left to the one on its right. A ribbon twice as thick carries twice
as much. Hover over a ribbon to see its endpoints and its share of the
source's output. Click a node to list its incoming and outgoing flows.

## Change how energy is distributed

1. Select the ribbon from **Solar** to **Inverter**. Its amount is 48 kWh.
   Drag it up to increase that amount or down to decrease it. Hold Shift
   for finer steps. The diagram shows the proposed amounts as you drag.
   Press Escape to cancel, or release to apply.
2. Double-click a ribbon to enter an exact **Amount**. Press Enter.
   **From** and **To** jump to the two endpoints. Type a different name
   beside either button or pick one from the list to change that end of
   this flow, then choose **Apply**.
3. Select **Inverter**. **In** and **Out** show the two totals. A positive
   **Net** means more energy arrives than leaves. Choose **Balance outputs**
   to scale all outgoing flows to match the input total while keeping their
   proportions. A deliberate difference can also be useful. To record losses,
   choose **+ Output** and add a flow to a new destination.
4. Compare your work with **Rendered**. The final image uses the Mermaid
   layout, colors, units and other options in the file. **Save** writes the
   draft. **Undo** reverses one complete edit, including a balance operation.

## Add, connect and rename

- Choose **+ Flow** and enter two names and an amount. A new name creates a
  node when you add the flow. To start from an existing node, click its bar
  or name and choose **+ Input** or **+ Output**.
- For two existing nodes, set **Drag amount** and drag from the source bar
  to the destination. To redirect an existing flow, select the ribbon and
  drag one of its two circular handles onto another node. Flows that would
  create a cycle are rejected.
- To add a meter between **Solar** and **Inverter**, select their ribbon.
  Enter `Meter` under **New node** and choose **Insert step**. Both flows
  carry the original amount.
- Double-click a node name to rename it everywhere, including names with
  commas and double quotes. Enter the name normally. The editor supplies
  CSV quoting.
- **Remove** deletes only the selected flow. Nodes with no remaining
  connections disappear because each row defines its own endpoints.

## Navigate a large chart

Open **Find** and type a node name, an amount or a flow number such as
`#3`. Combine words to narrow the list. For example, `Panel 16` finds the
flow to **Lighting**. Press Enter to reveal the first result. Flow numbers
distinguish even parallel flows between the same pair of nodes.

Toggle **Values** to hide most amount labels. Zoom in to inspect a crowded
area, middle-drag to pan and choose **Fit** to restore the overview. The
line number in the inspector opens the selected declaration in **Source**.

After clicking the diagram, Up and Down step through nodes or flows in
source order. Left and Right follow a ribbon to its source or destination.
On a node they select its first incoming or outgoing flow. Enter focuses
the name or amount. Plus and Minus change a flow by one unit, Delete removes
it, and N opens **New flow**.

Use **Source** for Mermaid configuration, multiline CSV fields or unusual
labels. The graphical editor accepts one flow per line, with printable
ASCII names and nonnegative numbers. The [Mermaid editing guide](mermaid-editor-user.md)
covers the other diagram types.
