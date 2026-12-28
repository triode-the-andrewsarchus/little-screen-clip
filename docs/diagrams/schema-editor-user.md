# Edit tables, classes and networks

Open a file in Files and choose **Diagram**. Try the [DBML tables](../examples/diagrams/schema.dbml),
[Mermaid classes](../examples/diagrams/checkout-classes.mermaid) or
[Mermaid ER model](../examples/diagrams/checkout-entities.mermaid). Each card
shows a declaration and its members. The **Rendered** pane shows the
drawing produced by the file's diagram engine.

## Find and change a declaration

Click a header, row or connection. The inspector shows the editable parts
of that selection. Double-click to start typing. **Line** opens the
corresponding declaration in **Source**. **Outline** lists the cards and
connections. Press Ctrl+F to find a field, type, signature or relationship.
Enter selects the first match.

Select a header to add a row. On an existing row, use the copy button to
prepare a duplicate with a new name. Drag within a card to reorder rows.
In DBML hold Shift while dragging, because a regular drag connects
columns. The up and down buttons provide the same ordering controls.

Submit with Enter or **Apply** before changing selection. Escape cancels
the current draft or endpoint pick. Each accepted change is one **Undo**
step, including changes that update multiple declarations. **Save** writes
the file.

## Draw and inspect relationships

Drag from one card to another to connect them. For precise control, choose
**Link** and click the two ends in turn. Selecting a card first supplies the
starting end. You can also choose both ends from lists. Check the direction,
add labels or choose a relationship style, then click **Add link**.

Click a connector or select it under **Connections**. Drag an end ring
onto another card, or onto a field for a database reference. The drag
changes just that end. If you already have inspector changes, review
the new endpoint and choose **Apply** to commit them together.

Use the crosshair
beside an endpoint to choose its replacement on the drawing. Narrow
windows show **From** and **To** buttons instead. **Swap** exchanges the
two targets. **Use this style for new links** changes the default for
subsequent drags.

Choose **Matrix** to see connections by source row and destination column.
Select a filled cell to inspect a link or an empty cell to prepare one.
The arrow keys move between cells and Enter selects one.

## Work with different diagram types

### DBML tables

In the [posts example](../examples/diagrams/schema.dbml), drag
`users.id` onto the **posts** header. A proposed foreign key inherits
the referenced type. Name it `editor_id` and choose **Add foreign key**.
The new column and inline reference appear together. To connect two
existing columns, drag between their rows. They must have matching types.

Select a column to edit its type, primary key, uniqueness, required status,
auto-increment, default and note. **Text** quotes a string. **Value**
accepts a number, boolean, enum or null. **Formula** wraps an expression
such as `now()` in backticks. Changing a key's type also changes linked
columns. The inspector shows how many will change.

Inspect the [schema with sample records](../examples/diagrams/modern-schema.dbml)
to see fields inherited from partials. Use **Source** to edit a shared
definition, records and their columns, expression indexes or composite keys.

### Mermaid ER and Erd

In the [checkout model](../examples/diagrams/checkout-entities.mermaid),
click **places** to set the minimum and maximum count at each end. Turn
**Identifying** off for a dashed line. Each relationship needs a role.
Select an attribute to edit its type, comment and primary, foreign or
unique key markers. In [Erd](../examples/diagrams/people.er), the type
is the field's display label. The primary and foreign key markers appear
as `*` and `+` in the file.

### Class diagrams

Open [Mermaid](../examples/diagrams/checkout-classes.mermaid),
[PlantUML](../examples/diagrams/checkout-model.puml) or
[Nomnoml](../examples/diagrams/pipeline.nomnoml). Select **Property** or
**Method** on a class. Set visibility, type, arguments and return type.
Mermaid and PlantUML also offer instance, static and abstract members.
The type menu includes classes in the same file.

Edit the two ends of an association to give it multiplicities such as
`1` and `0..*`. Choose styles such as composition, inheritance and
dependency in the relationship inspector. Nomnoml supports labels on
both sides of an arrow. If an end contains its own class definition,
edit that class on its card.

A class can have a separate display name. For example, in PlantUML the
**Shopping cart** card uses the identifier `Cart`. Change **Display**
to update the heading. Change **Name** to update the identifier and
its recognized references.

### Nwdiag networks

In the [network example](../examples/diagrams/service.nwdiag), drag
**gateway** onto **internal** to share it. Select a network to edit
its address range or add a host. Select a host to edit that interface's
address. Renaming a shared host updates every network where it appears.
**Detach** removes one occurrence.

## Arrange the drawing and use the keyboard

**Move** lets you drag cards without changing the file. Keep a gap
between neighboring cards. These positions stay with accepted edits in
this session. **Layout** resets the arrangement or switches between
horizontal and vertical. Mermaid also offers a separate **Mermaid source**
section that writes the direction into the file.

With the drawing focused, Left and Right move between cards. Up and Down
step through a card's rows. F2 or Enter focuses a field. Insert starts a
new row on a selected card. Delete removes an eligible row or link.
Removing a whole card requires an isolated declaration and confirmation.

The design view accepts up to 64 cards, 128 rows per card and 256
connections. Use **Source** for larger files, custom notation, or a
declaration that spans several parts of the file.
