# Build a Vega or Vega-Lite chart

Open a `.vega.json` or `.vl.json` file in **Diagram → Chart designer**.
For an empty chart file, pick a starting example. Changes go through the
same source document as **Edit text**. Use **Undo** to reverse a change
and **Save** to write it to disk.

## Move an observation

Open [Cycling routes](../examples/diagrams/routes.vl.json) and choose
**Data**. Select **Quarry** in the table. The ring marks that route in
the point editor. Hover over another point to read its distance and climb.

- Drag the ring to change both numbers. Hold **Shift** to keep one
  coordinate fixed, or press **Escape** before release to cancel. Both
  numbers change in one undo step. If points overlap, click repeatedly
  until the right row is selected, then drag to separate it.
- Double-click empty plot space to copy the selected row at a new
  position. The copy retains the route name and surface. Double-click
  the name cell, type a new name and press **Enter**.
- Choose **Columns** and a numeric column to change one value at a time.
  Use the small bars even when several observations contribute to a
  single bar in **Rendered**. For example, two source rows contribute to
  one mean in [Latency by renderer](../examples/diagrams/native-vega-lite.vl.json).

The point editor works with pairs of numeric fields on individual source
rows. **Rendered** shows the chart after its grouping, scales and other
transformations. The table marks the selected row in either editing view.
Use **Up** or **Down** to move the whole row. **Add column** gives every
record an initial zero or empty string.

## Add a second series

Try [Local preview throughput](../examples/diagrams/native-vega.vega.json).
Each blue bar shows a budget calculated from `ms`.

1. Open **Layers**. Under **Add a layer**, keep **Line**, choose `ms`
   for Y and pick a contrasting color.
2. Choose **Add layer**. The new line runs through the middle of each
   stage. The bars still use the calculated budget.
3. In **Style**, drag **Line width**, try **Curve** and adjust the
   stroke. Choose a swatch or type a six-digit hex color.
4. Return to **Layers**. The top row draws in front. Select a row and
   choose **Raise** or **Lower** to change that order. Double-click a row
   to edit its mark and channels.

**Points** and **Labels** use the same controls. Try adding labels to
the bars in [Workshop hours](../examples/diagrams/workshop.vega.json).
The categories run vertically, so the value field goes on X.
**Duplicate** copies a complete layer for a more customized series.
**Remove** keeps at least one layer.

If the bars use **Group**, a new line follows each group separately.
Try adding a line to [Latency by renderer](../examples/diagrams/native-vega-lite.vl.json).
The **Detail** field keeps first and cached measurements on separate lines.

## Change what a mark represents

Open the [temperature range](../examples/diagrams/weather-band.vl.json).
The **Forecast** area runs between `high` on Y and `low` on **Y end**.
Drag the `measured` field onto **Y end** to change one edge of the band.
Choose **Thermometer** in the layer menu to edit the line separately.

In **Build**, click a field and then a channel, choose from the channel
menu, or drag a field onto **Rendered**. The bottom sets X, the left sets
Y and the middle sets color. **#** means numeric and **fx** means
calculated. In Vega-Lite, **Type** controls how the field is interpreted
and **Summary** can combine observations. Editing an inherited channel
creates an override on the selected layer. Clearing that override reveals
the shared setting again.

**Style** includes chart and axis titles, grid lines and options for the
selected mark. In Vega, a scale domain may serve several marks. Changing
it affects all of them. To stop sizing or coloring a mark by a field,
choose **Fixed** beside the mapping in **Build**, then adjust its value
in **Style**. The original scale stays available to other marks.

## Use an existing dataset

**Build** can reuse fields from a linked chart without opening the link.
Vega-Lite takes their types from the selected layer and shared encodings.
Vega reads explicit column types in `format.parse`. For example, drag a
date field onto an axis to keep its time scale. **Data** edits inline
records only. The linked table stays read-only.

The preview recognizes a small [offline collection](../../vendor/vega-datasets/README.md)
of Vega example datasets, including `data/cars.json` and `data/us-10m.json`.
Open **Notes** to see which files the preview used. No links are fetched.

For an optional sample such as `data/stocks.csv`, use the original file
from [vega-datasets 3.3.1](https://www.npmjs.com/package/vega-datasets/v/3.3.1).
Place `stocks.csv` directly in
`$XDG_CACHE_HOME/little-screen-clip/vega-datasets/`, which defaults to
`~/.cache/little-screen-clip/vega-datasets/`. Reopen the chart. Only the
listed names and [matching file hashes](../../vendor/vega-datasets/optional.sha256)
are accepted. For your own data, put the records in `data.values`.

## Inspect a chart over time

When a chart has a supported timer, **Rendered** opens on the first
frame. Choose **Step** to advance one interval or **Play** to run the
chart. **Pause** holds the displayed frame. **Reset** returns to the
start. The elapsed time beside the controls is chart time. A complex
frame can take longer to draw.

Playback stops after 60 steps. **Replay** starts again from the same
time. Changing the source resets playback and moving focus away pauses
it. Folder previews stay on the first frame.

Timers must share one interval from 100 milliseconds to 60 seconds.
Mixed or unsupported intervals leave the chart on its first frame.
Immediate layout timers can settle labels before the frame is drawn.

## When to use Source

Use **Source** for nested groups, custom expressions, conditional mappings
and complex scale domains. The table shows consistent scalar columns among
the first 24 fields of up to 512 inline records. The designer accepts up
to 32 top-level marks or layers.
Pointer events, browser tooltips and input bindings stay in the source.

The preview draws force charts after their layout iterations and uses
bundled fonts for word clouds.
