# Electronics and measurements

Start with the file type and units. Artwork uses physical coordinates, recordings use time, and a frequency sweep has its own horizontal axis. For multiple files, select compatible entries together on the desktop and choose the comparison or analysis action.

## Gerber layers

Use **Fit view** to see the full board layer. Check the decoded units, coordinate format and polarity before zooming in. Drag to pan and double-click to fit. This example contains a single trace, so the extent is the bounds of that artwork.

![Gerber layers in Files](screen:viewer-gerber)

Files also recognizes Gerber photoplots saved as `.pho`. A photoplot depicts one fabrication layer. To check changes, compare it against the corresponding layer in another revision.

## PADS boards

Select **Top** or **Bottom** to follow traces on one side. Through pads, drills and vias stay visible on both. Turn off **Pours** and **References** to see where a trace meets a pad, or right-click a layer to isolate it. **Show all** restores the layers. When parts sit well outside the board, **Fit board** frames the outline and **Fit view** includes the surrounding workspace.

![A two-sided PADS layout with separate copper layers](screen:viewer-pads)

Native layouts show the saved copper. Empty pour boundaries can mean the design has no saved fill. Files lists net names in **Details** but does not assign a net to each trace or verify clearances. For an exported ASCII board, Files uses the KiCad importer when available.

## KiCad layouts

Compare the board outline with the copper geometry. Use layer controls to isolate the trace and inspect the net and footprint counts. A board can contain an outline and routing even when it has no placed footprints. See [EDA previews](../eda_previews-user.md) for companion files.

![KiCad layouts in Files](screen:viewer-kicad)

## Plotter paths

Choose a pen and toggle **Show pen-up travel moves**. The extra segments describe how the pen gets to its next starting point. Only the pen-down parts mark the drawing.

![Plotter paths in Files](screen:viewer-plot)

## Compare artwork

Switch between **A**, **B**, **Overlay** and **Changes only**. The bend moved in the revised file. Check which name is assigned to each side before interpreting added and removed areas. Adjust **Edge tolerance** to see how small offsets affect the result. Use **Decoded fields** or **Sources** for a different comparison.

![Compare artwork in Files](screen:viewer-compare)

## Oscilloscope traces

Drag across part of the waveform to measure it. Scroll to zoom and middle-drag to pan. **Fit** shows the full interval. Select **Spectrum** to compare frequency content. Use **Add equation** for a derived trace and check the input channel units. The sample includes both volts and amperes.

![Oscilloscope traces in Files](screen:viewer-scope)

## Logic captures

Compare the clock and data lanes. Find a transition, zoom in and read the time between edges. **Transitions** lists changes. **Add decoder** lets you interpret assigned lanes as a protocol. Check the lane mapping before reading decoded values.

![Logic captures in Files](screen:viewer-logic)

## Power recordings

Use **Show** and **Hide** to compare current, voltage and range channels. Watch the visible interval when reviewing charge and energy. This example contains raw counts. A dash means a physical total is unavailable. Raw counts need calibration before they can be interpreted as amperes or volts.

![Power recordings in Files](screen:viewer-power)

## Saved analysis

The session opens a recording together with its analysis settings. Find **clock.vcd** in the source list and add an equation. On the desktop use **Save analysis** to keep the setup. Keep the original recording with it. If the source moves, use **Relink recording** to identify the matching file.

![Saved analysis in Files](screen:viewer-analysis)

## Optical fields

Switch between **Intensity**, **Log intensity** and **Phase**. Compare the center of the beam with its edge. The logarithmic display reveals the faint outer region. Check the pixel position and physical coordinates in the readout. **Copy field** preserves numerical samples while **Copy image** takes the displayed visualization. See [Optical wave lab](../optical-wave-lab-user.md).

![Optical fields in Files](screen:viewer-optical)

## Circuit simulation

Inspect the [SPICE netlist](strip:spice) before opening a simulation on the desktop. Check the selected analysis and component values, then compare the output traces. See the [solver guide](../spice_solver_evaluation-user.md) for supported cases. The web example stops at the circuit preview.

![SPICE circuit file strip](strip:spice)
