# Edit architecture diagrams

Open a Structurizr or PlantUML file in **Diagram**. The main canvas
shows the parts you can edit. Compare it with the native layout in
**Rendered**. Choose **Hide preview** for a larger canvas. The inspector
moves below the diagram.

## Build the model

1. Open [Preview pipeline](../examples/diagrams/architecture.structurizr)
   and select **Model**. Click the **File manager** heading.
2. Choose **Container** in the toolbar. Check that **in** says
   **File manager**, enter `Export` and choose **Add**. Enter a technology
   and description in the inspector and choose **Apply**.
3. Set **Link** to `Exports` and drag from **Browser** to **Export**.
   Selecting a card and choosing **Connect…** also starts a connection.
   Click the destination or press **Escape** to cancel.
4. Click the arrow to edit its label or technology. Drag an end ring to a
   different element, or choose both ends and click **Retarget**.
   Choose **Reverse** to swap them.
   **Matrix** lists senders down the side and destinations across the top.
   Select a dot to inspect its connection or an empty cell to add one.

**Add linked** creates a named element and its connection in a single
edit. Double-click a card to edit its display name. Select **Move** to
drag a card into a compatible group, or use **Inside** to move it from the
inspector. Turn **Move** off to draw connections again. A **Line** button
takes you to the exact declaration in **Source**.

## Choose what a Structurizr view shows

Use **Source** to change inline tags or style rules. The preview uses both
inline tags and tags declared inside the element or relationship. A style
can specify a hex color such as `background #214266` or a quoted shape.
Relationship styles can specify `dashed true`.

The rendered preview supports nested groups and local perspective styles.
It uses the light scheme for diagrams. A workspace that only defines
color schemes shows sample swatches for the light and dark rules.
Perspective URLs and component discovery settings stay in the source.
The preview draws the components declared in the file.

An animated view appears as numbered pictures. Each line of the
`animation` block reveals a group of elements. The positions stay fixed,
so you can follow a connection when its second endpoint appears. Zoom in
to compare steps. When selectors cannot be resolved or the sheet would
exceed 16 panels, the preview keeps the complete view and adds a note.

- Select **Pipeline** beside **Model**. Clear **Preview worker** under
  **Members**. The editor adds an exclusion to this view and leaves the
  model and other views intact. Check the box to bring the worker back.
  The required system in a context view stays checked.
- Edit **Title** and choose **Apply** to change the display title while
  keeping the view key. Choose a layout direction to update the native
  diagram. The work area may arrange a nested group more compactly.
- Double-click a card or choose **Edit in model** to change its declaration
  everywhere. Dragging a link between two members creates a model
  relationship. The renderer can also derive a link from other model
  relationships.
- **New view** offers choices for the current model, including system
  landscapes, contexts, containers, components and
  [custom elements](../examples/diagrams/stages.structurizr).
  The editor supplies a unique key and opens the new view.
  If several views are available, use the view list next to **Model**.

### Send a request and reply

Open [Request flow](../examples/diagrams/requests.structurizr). The
**Requests** tab shows the steps in order. Solid arrows show requests.
Dashed arrows show replies to an earlier request.

1. Type `Show details` in **Message** and drag from **File manager** to
   **Reader**. You can also choose a relationship and click **Send** or
   **Reply**. When two services use more than one protocol, select the
   right relationship in the menu before dragging. To add an interaction
   between new participants, connect them in **Model** first.
2. Double-click the new step to rename it. Drag a step onto another row or
   click **Earlier** and **Later** to change the order. Keep requests ahead
   of their replies. These changes affect the sequence in this view.
3. If the view uses explicit numbering, change the order in **Source**.

### Place a service on a host

Open [Production](../examples/diagrams/deployment.structurizr). Each
instance has its own alias. Selecting **API** on **Host A** and choosing
**Edit in model** opens the placement on that host. Use **Instance of**
to point it at another container.

In **Model**, choose **Environment** to define a new environment.
Select it and add a **Deployment node**. Select the node and choose
**Container instance** or **System instance** to deploy an existing
element, or **Infrastructure** to create a new resource.
Use **New view** to add a deployment view for the environment.

## Work with PlantUML

- In [Components](../examples/diagrams/components.puml), select **Preview
  worker**. Use the inspector's role list to change a component with an
  alias into a database, queue or another supported type. Its existing
  links keep working. **Style** changes a stereotype or fill color.
- In [Use cases](../examples/diagrams/use-cases.puml), choose **Include**
  or **Extend** under **Link** and drag between use cases. Select a
  relationship to change its type. The annotation travels with the
  dependency arrow.
- In [C4 containers](../examples/diagrams/containers.puml), the type
  picker includes external roles supported by the bundled C4 library.
  Change roles within a family, such as a container to a database
  container. The technology and description keep their original slots.
  See the [Mermaid C4 guide](mermaid-c4-user.md) for the Mermaid dialect.

The preview works offline. It includes the C4 library, ArchiMate macros
and a selection of Office infrastructure icons. A C4 include that names
one of the seven standard files on the upstream GitHub `master` branch
uses the bundled version. For portable diagrams, use a name such as
`!include <C4/C4_Container>`. The preview never downloads includes or
reads neighboring files.

A standalone `nwdiag { ... }` block inside an `@startuml` or
`@startnwdiag` section uses the network diagram renderer. Edit these
blocks, timing tracks, map fields and multiline legends in **Source**.

## Save and recover

The editor checks each change before accepting it. Choose **Undo** to
revert one gesture and **Save** to write the file. Use **Source** for
advanced expressions, parallel sequences, filtered views, repeated
aliases and declarations that share a line. For the clearest editing,
give each member a unique alias and place each declaration or interaction
on its own line. The canvas supports 64 elements and 256 relationships.
