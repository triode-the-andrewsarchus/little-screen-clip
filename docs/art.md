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

## Reviewing images

Drop an image onto the visible tool, choose **Open…**, or use one of the reference photos. In **Compare**, select A or B before dropping a replacement. Split view has a draggable divider. **Blink** shows the original while you hold Space and returns to the result on release. It works the same way in Color vision and Lighting. Space still types normally in a text field. In **Composition**, drag out a crop, Shift-drag to move it and double-click to reset. Saving the crop leaves the guides out.

## Lighting

**Shading reference** is an interactive light and material study. It works without a model. **Relight photo** uses the local GPU with [IC-Light FC](https://github.com/lllyasviel/IC-Light). Type a short lighting description such as “cool moonlight with a warm glow from the right” and press **Relight photo**. The faint examples disappear when you type. **Auto** follows the prompt. Choosing a direction adds a light source on that side.

Draft, Standard and Fine limit the longest side sent to the model to 512, 768 and 1024 pixels. **Steps** adjusts the number of sampling passes from 6 to 40. **Seed** changes the starting noise. Drag the sliders, click a number to type it or use the dice button to try a random seed. Keep the seed fixed to compare lighting changes.

The default **Preserve detail** mode applies smooth changes in color and lighting to the source. **Model render** uses generated pixels, which can change objects and fine details. Adjust **Strength** after generation without rerunning inference. **Save PNG** exports at the source dimensions with the original alpha. A low-resolution model render is upsampled for export. Changing photos clears the previous result. Neither mode overwrites the input.

### Optional setup

Use a CUDA-capable PyTorch environment. The following commands run from the repository root. Install the PyTorch build appropriate to the GPU and driver. The tested system used CUDA-enabled PyTorch 2.14.0. Machines that already provide it can reuse that environment through `LITTLE_CLIP_RELIGHT_PYTHON`.

```sh
p="$HOME/.local/share/little-screen-clip/relight"
test -x "$p/bin/python" || uv venv --python 3.12 "$p"
uv pip install --python "$p/bin/python" torch diffusers==0.36.0 transformers==4.57.6 accelerate==1.16.0 huggingface-hub==0.36.2 safetensors Pillow scipy
"$p/bin/python" -c 'import torch; print(torch.cuda.is_available())'
python3 scripts/install_workbench_models.py relight
```

The CUDA check should print `True`. The [manifest](../scripts/relight_models.json) pins the [IC-Light offset](https://huggingface.co/lllyasviel/ic-light) and the required parts of [Realistic Vision 5.1](https://huggingface.co/stablediffusionapi/realistic-vision-v51) by revision and SHA-256. These files occupy about 3.6 GiB in `~/.local/share/little-screen-clip/relight/models`, separate from Python and PyTorch. The installer verifies any existing files. Set `LITTLE_CLIP_RELIGHT_MODELS` to use a different model directory at runtime. Weights stay outside the repository.

The workbench sends a prompt and a downscaled PNG to the local helper over stdin. Model loading is offline and the helper exits after one render. Run `cargo test -p clip-workbench --lib tools::art::extra::images::relight -- --include-ignored` for a real GPU check using the bundled cat photo.

## Desktop support

On X11 the workbench reads the active RandR monitor. On Wayland, **Automatic** tries direct wlr screencopy on a single display or on the focused display when available through Niri. Choose a named display to override detection. If automatic capture is unavailable, the workbench requests a screenshot through the desktop portal. You can also select **Desktop portal** explicitly.

The portal may ask for permission, include multiple monitors, scale the image or save a screenshot according to desktop settings. The overlay measures pixels in the image returned by the desktop. For a scaled overview, use the arrow keys for precision. Direct capture requires a compatible screen format. Images are limited to 33,554,432 pixels and the GPU’s maximum texture dimensions.
