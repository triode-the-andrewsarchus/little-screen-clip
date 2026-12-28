# Hardware tools

Press **F13** or use **Ctrl+K** and type the tool name. These panels normally read physical inputs. The examples run without a keyboard device, camera or radio attached. Device discovery messages here describe the isolated session.

## Keyboard tester

Choose your board and layout, then select **Start test** in the desktop app. Hold several keys together to check which presses arrive simultaneously. With **Sim layers** enabled, click layer keys on the diagram to try combinations. Click a held layer key again to release it. Transparent keys use the next active layer below.

Use **Load** or drop a configuration on the board, then choose **Edit QMK/ZMK**. To keep the complete layout, including imported geometry and tester assignments, choose **Export → Custom tester layout** and give it a new filename. Firmware exports may reject features the target format cannot represent.

For Vial, start from a `.vil` backup from your keyboard. Export preserves the device identity and settings and supports editing keys and encoder directions within the original matrix. Keep the original backup for recovery.

![Keyboard tester in the Hardware section](screen:tool-keyboard-tester)

## Webcam

Choose a detected camera and a supported capture format. Check the live preview for framing before taking a picture. If no camera appears on the desktop, check device access and the local video tools.

![Webcam in the Hardware section](screen:tool-webcam)

## HackRF

The panel is a receive-only radio. Select the input, tune the center frequency and inspect the spectrum. The waterfall preserves earlier sweeps so a sustained signal and a short burst leave different traces.

![HackRF in the Hardware section](screen:tool-hackrf)
