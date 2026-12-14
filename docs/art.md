# Art tools

Press **F6** to open Art. **F7** opens Networking. Start either tool to freeze the display and open a full-screen overlay. Use the magnifier to target an edge, then release the mouse to return to the workbench. Right-click or press Escape to cancel. Arrow keys move one captured pixel at a time, or ten with Shift. Enter selects a point.

## Screen ruler

Choose **Measure screen** and drag in either direction. Width and height include both endpoint pixels. The diagonal measures the distance between their centers. For example, two adjacent pixels span two columns and their centers are one pixel apart. Click a measurement to copy it.

![Screen ruler with a magnified endpoint](assets/art-ruler.png)

## Color picker

Choose **Pick from screen** and click a pixel or drag a rectangle. Click a swatch to copy its hex value. The RGB button copies CSS functional notation.

- **Average** rounds each channel’s arithmetic mean to the nearest byte.
- **Most common** counts exact RGB matches and shows the winning percentage. If colors tie, the first to reach that count in top-to-bottom, left-to-right order wins.

![Average and most common colors of a two-color selection](assets/art-picker.png)

Each tool keeps its last 12 results in memory. **Clear history** removes that tool’s results. The workbench releases the captured image after measurement and leaves the clipboard alone until you copy a result.

## Desktop support

On X11 the workbench reads the active RandR monitor. On Wayland, **Automatic** tries direct wlr screencopy on a single display or on the focused display when available through Niri. Choose a named display to override detection. If automatic capture is unavailable, the workbench requests a screenshot through the desktop portal. You can also select **Desktop portal** explicitly.

The portal may ask for permission, include multiple monitors, scale the image or save a screenshot according to desktop settings. The overlay measures pixels in the image returned by the desktop. For a scaled overview, use the arrow keys for precision. Direct capture requires a compatible screen format. Images are limited to 33,554,432 pixels and the GPU’s maximum texture dimensions.
