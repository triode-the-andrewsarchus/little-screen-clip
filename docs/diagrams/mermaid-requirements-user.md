# Trace a Mermaid requirement

Open the [breaker example](../examples/diagrams/requirements.mermaid) in **Diagram**, or choose **Requirements** in a blank Mermaid file. The editor opens diagrams that start with `requirementDiagram`.

## Find a missing verification

1. Select **Coverage** and choose **No verification**. The breaker satisfies both requirements, but only **Overload trip** has a verification link.
2. In **Reset delay**, choose **+ Verification**. Select an existing element as the source, or choose **Use a new element** to add one and connect it in the same edit.
3. Check the relationship direction. **Load bench verifies Reset delay** records the test equipment that provides evidence for the requirement. Click **Link**.
4. Check the updated totals. **Undo** restores the previous document in one step.

Coverage counts requirements with at least one incoming `verifies` or `satisfies` relationship. A verification link identifies the evidence to consult. Check the linked test or report for its outcome. Risk and verification method come from the requirement itself.

## Build the map

- **+ Requirement** adds a general, functional, performance, interface or physical requirement, or a design constraint. Give it a unique name. Add an ID, the required behavior, a risk level and a verification method. Click a selected risk or method again to clear it.
- **+ Element** adds an item such as a system part, test rig or report. Enter its type and document reference.
- Drag from a card to the card it concerns. Choose the relationship type and check the sentence above the endpoints. **Swap** reverses the direction. Use **Link** to choose both endpoints from lists. With no card selected, the editor first looks for a missing verification or design link. Select a card to use it as the source.
- Double-click a card, field or relationship to edit it. Renaming a card updates references, including style and class assignments. Removing a card also removes its relationships after confirmation.
- Change direction with the **LR**, **RL**, **TB** or **BT** menu. Drag the background to pan and scroll to zoom. **Rendered** shows Mermaid’s own layout and styling.

## Follow a trace

Select a card to see its incoming and outgoing relationships. Select a relationship to inspect its direction or click the name at either end to jump to that card. Search **Outline** by name, ID or phrase. **Line** selects the corresponding declaration, field or relationship in **Source**.

**Matrix** shows all relationships, including containment, derivation, refinement, copies and general traces. Read from the row to the column. Select an empty cell to link the pair. Select a numbered cell repeatedly to visit each of its links. Use **Coverage** for the narrower question of which requirements have design and verification links.

On the map, use Up and Down to browse cards or links. From a card, Left follows an incoming link and Right follows an outgoing link. From a link, Left and Right select its source and target. Press **C**, choose a destination with Up or Down, then press Enter to start a connection.

Press Insert for a requirement or Shift+Insert for an element. Enter or F2 opens the selection for editing. Ctrl+Enter applies the open card form, including from the multiline Text field. Delete asks for confirmation. Escape discards a form or cancels a connection.

The editor checks each change against the Mermaid parser and renderer before applying it. Use **Source** to repair unresolved references or duplicate names, edit styling or work beyond 128 cards and 384 relationships.

[More Mermaid tools](mermaid-editor-user.md)
