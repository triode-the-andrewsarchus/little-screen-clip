# Hardware tools

Press **F13** or use **Ctrl+K** and type the tool name. These panels normally read physical inputs. The examples run without a keyboard device, camera or radio attached. Device discovery messages here describe the isolated session.

## Keyboard tester

Choose the layout that matches your keyboard. Press a key and find the lit position. Hold several keys together to check which presses arrive simultaneously. Use the desktop tool for physical key tests.

![Keyboard tester in the Hardware section](screen:tool-keyboard-tester)

## Webcam

Choose a detected camera and a supported capture format. Check the live preview for framing before taking a picture. If no camera appears on the desktop, check device access and the local video tools.

![Webcam in the Hardware section](screen:tool-webcam)

## HackRF

The panel is a receive-only radio. Select the input, tune the center frequency and inspect the spectrum. The waterfall preserves earlier sweeps so a sustained signal and a short burst leave different traces.

![HackRF in the Hardware section](screen:tool-hackrf)

## Pinout bench

Use **Ctrl+K** and search for **Pinout bench**. This is a visual reference and a manual test log. It does not connect to a device or measure continuity.

### Compare connector faces

Search for a connector and choose the profile that matches your equipment. Select the plug or socket, then hover a contact to locate it on both faces. Click to keep its signal, role and notes visible. Switching to the rear view reverses the pin order. Phone plugs and jacks use a side schematic. The diagrams show contact positions and are not dimensioned assembly drawings.

![Compare the mating face and rear of a connector](screen:tool-pinout-bench)

### Build a cable

Choose **Build cable with this** or open **Cable Builder** and select a preset. The default insert cable has one TRS plug and two TS plugs. A, B and C identify the ends. For example, the wire from **A·R** to **C·T** connects the ring on A to the tip on C.

- Hover a wire to highlight its two contacts. Click the wire to edit its label, color or shielding. A small circle on the line marks shielding.
- Click two contacts or drag between them to add a wire. Right-click to cancel. Use **Undo** to restore an earlier edit.
- **Auto-wire 1:1** replaces the connections between A and B using matching contact numbers. **Match signals** uses signal names. Both leave the branch and same-end jumpers in place.
- Use a new cable name before saving a variation. Saving with an existing name replaces that entry. **Copy Wiring List** exports a Markdown table.

### Record a continuity check

Open **Continuity Checklist** and follow the highlighted pair for each wire. Additional highlighted contacts share the same connection. Record **Pass**, **Open** or **Short** and add any notes. Copy the test report before changing the wiring, connector, profile or gender. These changes start a fresh checklist.

Check the actual connector documentation for your equipment. The built-in checks flag some wiring conflicts and cannot certify a cable.
