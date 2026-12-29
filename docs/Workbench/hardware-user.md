# Hardware tools

Press **F13** or use **Ctrl+K** and type the tool name. These panels normally read physical inputs. The examples run without a keyboard device or camera attached. Device discovery messages here describe the isolated session.

## Keyboard tester

Choose your board and layout, then select **Start test** in the desktop app. Hold several keys together to check which presses arrive simultaneously. With **Sim layers** enabled, click layer keys on the diagram to try combinations. Click a held layer key again to release it. Transparent keys use the next active layer below.

Use **Load** or drop a configuration on the board, then choose **Edit QMK/ZMK**. To keep the complete layout, including imported geometry and tester assignments, choose **Export → Custom tester layout** and give it a new filename. Firmware exports may reject features the target format cannot represent.

For Vial, start from a `.vil` backup from your keyboard. Export preserves the device identity and settings and supports editing keys and encoder directions within the original matrix. Keep the original backup for recovery.

![Keyboard tester in the Hardware section](screen:tool-keyboard-tester)

## Webcam

Choose a detected camera and a supported capture format. Check the live preview for framing before taking a picture. If no camera appears on the desktop, check device access and the local video tools.

![Webcam in the Hardware section](screen:tool-webcam)

For the HackRF receiver, open [Radio](radio-user.md#hackrf).

## Harness Maker

Use **Ctrl+K** and search for **Harness Maker** or **pinout**. In Files, open a WireViz document in the Wiring editor and choose **Harness Maker**. **WireViz preview** switches back to the existing rendered diagram. Both views edit the same source.

![Design a microphone cable in Harness Maker](screen:tool-harness-maker)

In **WireViz preview**, hover over **Notes** to read warnings or click it
to keep them open while you check a connector. Click again to uncover the
diagram. Errors appear automatically.

The **Housing** and **Jacket** swatches identify the connector body and
outer cable. The colored strips next to pin and wire numbers refer to the
individual terminals and conductors. Set `show_equiv: true` on a cable to
see the approximate metric area or nearest gauge alongside its original
size. This display covers AWG 0 through 40 and leaves the cut list unchanged.

If a WireViz document generates parts from templates, use **WireViz
preview** to inspect the expanded connections. A notice identifies the
read-only drawing. Change the templates or connections in **Source**.
Generated instances have no separate editable definitions and do not
populate the Harness Maker parts list or manufacturing tables.

### Start a project

Try the XLR microphone, TRS insert, sensor loom or peripheral power under **New / examples**. **New terminal** starts with one terminal you can wire or remove after placing another part. **Open** reads a copy from an absolute path. To save changes in place, use Files. In Workbench use **Export** and save **project.wireviz** before closing.

1. In **Design**, choose **+ Parts**. Search by name, signal or part number and filter by family. Drag a pictured connector onto an open space to use the end shown with its default profile. Click the row to choose a different end, signal profile or manufacturer combination. Check its data sheet for the exact variant, keying and compatible contacts. Generic outlines are illustrative. They carry no electrical rating.
2. Give the component a unique ID. Choose **Place on canvas** and click a clear space, or use **Auto place** to let the editor choose. Escape cancels placement. A red outline means the part needs more room. Add a cable with individual conductors, a shield or a bundle. A splice is a single shared terminal. Use **Custom** for a numbered connector and save reusable parts under **Properties** in project favorites.
3. Drag between a pin and a conductor to terminate it. Drag between pins to add a one-core jumper. Hover over a row or wire to trace the path. Click it to keep the circuit selected and choose **Fit net** to see both ends. **Inspect** edits labels and colors and disconnects individual links. Disconnect all leads before removing a part in **Properties**.
4. Click a heading to see the component and its terminals. Drag the heading to move the part. A red outline means the new spot is too close to another part. Choose a different spot or press **Escape** to cancel. Zoom with the wheel and pan with the middle button. **Fit** frames the drawing, **Align** snaps positions to a grid and **Auto layout** clears manual positions. **Bundle** folds the cable rows for an overview. Workbench supports **Undo** and **Redo** across source and design changes.

Follow the printed wire numbers and **S** for the shield. The board arranges rows to shorten the paths to the pins. Wire IDs, the source and the termination list keep their original order. A break at a crossover means one wire passes over another. Use a splice to make a shared connection explicit.

**Fit** keeps the whole harness visible as the window changes size. Pan,
zoom or choose **Fit net** to keep a closer view. Choose **Fit** again to
follow the window size.

### Review and build

**Wiring** lists the terminations. Select a conductor, choose the starting pin and set **Count** to terminate consecutive cores in a single edit. **Connectors** shows the mating face and rear for a bound part. For an imported connector with a matching type and cavity IDs, **Example housing · unbound** shows neutral contacts. Choose **Review housing**, check the physical end and signal profile, then select **Apply properties** to use that part in the project. For other connectors select **Properties** and **Bind a different housing**. Select a pin and use **Properties** to override its electrical role, including on custom parts. Check cavity IDs, particularly when an imported ID has leading zeros.

Use **Properties** to set a branch, run length, extra allowance, AWG, strip length, part numbers, accessories and tooling notes. Choose **Apply properties**. **Assembly** lists cuts in millimetres and label text. A cut uses the run plus the allowance. A bundle needs one piece per core. **Materials** totals the selected items by description, manufacturer and part number. Check stock, unassigned contacts and any extra items in the original document before ordering.

Press **Ctrl+F** on a report to find rows by any combination of terms.
For example, in the microphone project, **J2 cold** finds the white conductor.
Click a column heading to sort ascending, click again for descending and a
third time for the original order. The header stays in view as you scroll.
**Copy CSV** always copies the full report in its original order. Select a
row in Assembly, Materials or Checks to open the part and its properties.

**Checks** links findings back to the design. It uses assigned profiles for electrical checks. It cannot infer the intended pinout from arbitrary signal labels or certify a build. **Test** is a manual record. On a disconnected, unpowered assembly, follow each pair for continuity within a network and isolation between networks. Above 64 networks, isolation samples adjacent networks only. A changed circuit makes old results stale. Export the old run before logging a new one.

Select a test row to see the two probe positions on confirmed connector
faces. **Pass** and **Fail** record the selected pair, then advance to the
next pending pair. **Clear result** reopens the selected check. **Next
pending** skips recorded pairs. You can sort by **Result** to review
failures. The progress count includes both passed and failed tests.

**Export** in Workbench offers the project, plain WireViz, SVG and PDF assembly drawings, a printable label sheet and CSV tables. **Source** shows the YAML. Keep the first `# clip-harness-v1` comment to retain workshop details including locations, part bindings, favorites and test records. Plain WireViz omits that comment. Some advanced YAML constructs can only be edited in Source.

### Compare connector faces

In **Pinout reference**, search for a connector and choose the profile that matches your equipment. Select the plug or socket, then hover a contact to locate it on both faces. Click to keep its signal, role and notes visible. Switching to the rear view reverses the pin order. Phone plugs and jacks use a side schematic. The diagrams show contact positions and are not dimensioned assembly drawings.

Use **Open in Harness** from **Quick cable** to bring the endpoints and wires into a new project. Check any shield flags and specify the actual shield terminations. The existing saved cable and quick test remain available.

### Build a cable

Choose **Build cable with this** or open **Quick cable** and select a preset. The default insert cable has one TRS plug and two TS plugs. A, B and C identify the ends. For example, the wire from **A·R** to **C·T** connects the ring on A to the tip on C.

- Hover a wire to highlight its two contacts. Click the wire to edit its label, color or shielding. A small circle on the line marks shielding.
- Click two contacts or drag between them to add a wire. Right-click to cancel. Use **Undo** to restore an earlier edit.
- **Auto-wire 1:1** replaces the connections between A and B using matching contact numbers. **Match signals** uses signal names. Both leave the branch and same-end jumpers in place.
- Use a new cable name before saving a variation. Saving with an existing name replaces that entry. **Copy Wiring List** exports a Markdown table.

### Record a continuity check

Open **Quick test** and follow the highlighted pair for each wire. Additional highlighted contacts share the same connection. Record **Pass**, **Open** or **Short** and add any notes. Copy the test report before changing the wiring, connector, profile or gender. These changes start a fresh checklist.

Check the actual connector documentation for your equipment. The built-in checks flag some wiring conflicts and cannot certify a cable.
