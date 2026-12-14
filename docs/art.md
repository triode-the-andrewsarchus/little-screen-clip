# Art tools

Press **F6** to open Art. **F7** opens Networking. Start the ruler or picker to freeze the display and open a full-screen overlay. Use the magnifier to target an edge, then release the mouse to return to the workbench. Right-click or press Escape to cancel. Arrow keys move one captured pixel at a time, or ten with Shift. Enter selects a point.

Open **Display** to see small snapshots and resolutions of the available screens. Click a preview to use that screen for both tools. Opening the selector refreshes its snapshots, including any visible workbench window. During measurement, X11 unmaps the workbench. On Niri the workbench briefly moves to an empty, inactive workspace on the same output and returns after capture. This keeps the compositor’s focus ring and shadow out of the image. Other Wayland desktops use a transparent workbench frame and may still show compositor decorations. Desktops with portal-only capture manage selection themselves and do not supply these previews.

![Screen selector with three virtual displays](assets/art-displays.png)

## Screen ruler

Choose **Measure screen** and drag in either direction. Width and height include both endpoint pixels. The diagonal measures the distance between their centers. For example, two adjacent pixels span two columns and their centers are one pixel apart. Click a measurement to copy it.

![Screen ruler with a magnified endpoint](assets/art-ruler.png)

## Color picker

Choose **Pick from screen** and click a pixel or drag a rectangle. Click a swatch to copy its hex value. The RGB button copies CSS functional notation.

- **Average** rounds each channel’s arithmetic mean to the nearest byte.
- **Most common** counts exact RGB matches and shows the winning percentage. If colors tie, the first to reach that count in top-to-bottom, left-to-right order wins.

![Average and most common colors of a two-color selection](assets/art-picker.png)

Each tool keeps its last 12 results in memory. **Clear history** removes that tool’s results. The workbench releases the captured image after measurement and leaves the clipboard alone until you copy a result.

## Palette maker

Click the canvas to add a color, drag a node to move it, and Shift-click another node or empty space to connect them. Select a connecting ramp to set the number of colors between its endpoints and choose OKLab or RGB interpolation. Moving a node changes the layout only. Editing its color updates every connected ramp.

Select a node to edit its hex value or RGB channels. Click the reference image to sample the original, or choose one of the recent screen picks. **Extract** builds a new graph from up to eight prominent image colors. **Undo** restores the previous graph.

![Palette editor with a split recoloring preview](assets/art-palette.png)

- Drop an image into **Open**, load a path, or use **Left hand** for a clipboard image. Drag the divider in **Split** to compare the original and recolored previews.
- Click a swatch to copy its hex value. **Copy HEX** copies all distinct colors, one per line.
- **Export** writes to a new absolute path. Choose a full-size recolored PNG, a one-pixel-high PNG strip, a GIMP palette (.gpl), or editable nodes and ramps (.json). Reopen the JSON with **Open**. It stores the graph separately from the image.
- Images are limited to 16,777,216 pixels and recoloring supports up to 256 distinct colors. The preview uses a reduced image up to 512 pixels per side, so dither patterns can differ at full resolution. PNG export preserves the original alpha channel.

## Desktop support

On X11 the workbench reads the active RandR monitor. On Wayland, **Automatic** tries direct wlr screencopy on a single display or on the focused display when available through Niri. Choose a named display to override detection. If automatic capture is unavailable, the workbench requests a screenshot through the desktop portal. You can also select **Desktop portal** explicitly.

The portal may ask for permission, include multiple monitors, scale the image or save a screenshot according to desktop settings. The overlay measures pixels in the image returned by the desktop. For a scaled overview, use the arrow keys for precision. Direct capture requires a compatible screen format. Images are limited to 33,554,432 pixels and the GPU’s maximum texture dimensions.
