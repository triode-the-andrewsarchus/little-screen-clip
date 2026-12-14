# Art tools

Press **F6** to open Art. **F7** opens Networking. Start the ruler or picker to freeze the display and open a full-screen overlay. Use the magnifier to target an edge, then release the mouse to return to the workbench. Right-click or press Escape to cancel. Arrow keys move one captured pixel at a time, or ten with Shift. Enter selects a point.

Open **Display** to see small snapshots and resolutions of the available screens. Click a preview to use that screen for both tools. Opening the selector refreshes its snapshots, including any visible workbench window. During measurement, X11 unmaps the workbench. On Niri the workbench briefly moves to an empty, inactive workspace on the same output and returns after capture. This keeps the compositor’s focus ring and shadow out of the image. Other Wayland desktops use a transparent workbench frame and may still show compositor decorations. Desktops with portal-only capture manage selection themselves and do not supply these previews.

![Screen selector with three virtual displays](assets/art-displays.png)

## Screen ruler

Choose **Measure screen** and drag in either direction. Width and height include both endpoint pixels. The diagonal measures the distance between their centers. For example, two adjacent pixels span two columns and their centers are one pixel apart. Click a measurement to copy it.

![Screen ruler with a magnified endpoint](assets/art-ruler.png)

## Color picker

Choose **Pick from screen** and click a pixel or drag a rectangle. Click a swatch to copy its hex value. Current and previous colors each have buttons to copy the hex value or CSS `rgb()` notation.

- **Average** rounds each channel’s arithmetic mean to the nearest byte.
- **Most common** counts exact RGB matches and shows the winning percentage. If colors tie, the first to reach that count in top-to-bottom, left-to-right order wins.

![Average and most common colors of a two-color selection](assets/art-picker.png)

Each tool keeps its last 12 results in memory. **Clear history** removes that tool’s results. The workbench releases the captured image after measurement and leaves the clipboard alone until you copy a result.

## Palette maker

Click empty space to add a color. Drag from one node to another to connect them. Release on empty space to cancel. You can also use **Connect** and click empty space to add a linked node.

Hold **Shift** and drag a node to move it. Drag from empty space to box-select nodes, then Shift-drag any selected node to move the group. Press **Delete** to remove selected nodes and their links or a selected link alone. Keep at least one node in the graph.

Scroll over a connecting ramp to add or remove intermediate colors. The hover count includes both endpoints. Click a ramp to set the exact number of intermediate colors and choose OKLab or RGB interpolation. Right-click a shade on the connecting line or in the ramp preview to turn it into an editable node. Both halves keep their original colors and order. Moving a node changes the layout only. Editing its color updates every connected ramp.

Select a node and choose an HSLuv view. Switching views preserves the selected color.

- **Wheel** sets hue by angle and saturation by distance from the center. The vertical bar sets lightness.
- **Square** sets hue horizontally and lightness vertically. The vertical bar sets saturation.
- Drag the H, S and L values or click to type them. You can also enter a six-digit hex color under the graph.

**Pick from screen** applies one pixel to the selected node. Use the shared **Display** selector to choose a screen. Click or press Enter to pick, or press Escape to cancel. For area averages and most common colors, use **Color picker** and select a recent screen pick in Palette maker. Click the reference image to sample the original. **Extract** builds a new graph from up to eight colors. It starts with the image workbench’s dominant color and selects contrasting tones and accents in OKLab. Press **Ctrl+Z** to undo a graph edit and **Ctrl+Y** or **Ctrl+Shift+Z** to redo it. Text fields keep their own editing shortcuts.

![Palette editor with a split recoloring preview](assets/art-palette.png)

![HSLuv square with a saturation bar](assets/art-palette-square.png)

![Eight extracted Synth colors with the original and dithered image side by side](assets/art-palette-extracted.png)

- Choose **Synth**, **Pedals**, or **Cat** above the photo to switch between the built-in references without changing your palette.
- Drop an image or palette JSON anywhere in Palette maker, or use **Open…** above the photo to browse files with Zenity. Under **Import**, you can enter a path or choose **Left hand** for a clipboard image. Drag the divider in **Split** to compare the original and recolored previews.
- Click a swatch to copy its hex value. **Copy HEX** copies all distinct colors, one per line.
- **Save PNG…** beneath the preview saves the full recolored image with the current palette and dithering, even in Original or Split view. Choose a new filename. Without Zenity, enter the destination under **Export → Recolored PNG**.
- **Export** writes to a new absolute path. Choose a full-size recolored PNG, a one-pixel-high PNG strip, a GIMP palette (.gpl), or editable nodes and ramps (.json). Reopen the JSON with **Open…**. It stores the graph separately from the image.
- Images are limited to 16,777,216 pixels and recoloring supports up to 256 distinct colors. Ordered dithering is selected by default. The original preview uses smooth scaling with a 2,048-pixel limit on the long edge. Sampling and export use the full image. The live recolored preview uses up to 512 pixels per side, so dither patterns can differ at full resolution. PNG export preserves the original alpha channel.

## Desktop support

On X11 the workbench reads the active RandR monitor. On Wayland, **Automatic** tries direct wlr screencopy on a single display or on the focused display when available through Niri. Choose a named display to override detection. If automatic capture is unavailable, the workbench requests a screenshot through the desktop portal. You can also select **Desktop portal** explicitly.

The portal may ask for permission, include multiple monitors, scale the image or save a screenshot according to desktop settings. The overlay measures pixels in the image returned by the desktop. For a scaled overview, use the arrow keys for precision. Direct capture requires a compatible screen format. Images are limited to 33,554,432 pixels and the GPU’s maximum texture dimensions.
