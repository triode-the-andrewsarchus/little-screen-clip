# Edit Mermaid radar charts

Open [Product comparison](../examples/diagrams/comparison.mermaid) in Files
and choose **Diagram**. To start in an empty Mermaid file, choose **Product
comparison** from the examples. Its two camera series share six criteria,
each scored out of ten.

## Compare scores

Choose **Compact** or **Mirrorless** above the plot to highlight that series.
The colored scores below an axis name follow the same order as the series
buttons. Click a score to select that point, even if it overlaps another
point. Small charts show fewer scores to keep names legible.
The first axis starts at the top.
The other axes follow clockwise. The center is the scale minimum, and the
outer ring is the maximum.

- Drag a point outward to increase that score or inward to reduce it.
  Hold Shift for finer steps. Release to apply, or press Escape to cancel.
- Double-click a point, enter an exact **Score** and press Enter.
- Choose **Table** to compare all series side by side. Each cell shows its
  score and a bar for its position on the scale. Drag horizontally to adjust
  it or double-click for exact entry. This also gives access to points
  that coincide on the chart.
- With the plot focused, Left and Right move between axes. Up and Down
  change series. In **Table**, arrows move between neighboring cells.
  Plus and Minus adjust a score. Enter focuses its field.

## Change the comparison

Choose **+ Axis** to add a criterion for every camera. Supply an initial
score or copy the scores from the selected axis. For example, you could
start a new **Handling** criterion at 5 and adjust its two points separately.

Choose **+ Series** to add another camera. Start with one score on every
axis or copy the selected camera's scores. The new series is selected
for editing.

Drag an axis name onto another to exchange their positions. The scores
follow their axes. The two rotation buttons in the inspector move the
selected axis one place at a time.

Double-click an axis name to rename it. The inspector also has separate
name fields for the selected series and axis. Press Enter to apply a new
display name or Escape to discard your changes to the fields. References
in the file keep their original identifiers.

The trash button beside the axis removes that criterion from every series.
The one beside the series removes one entire set of scores. **Undo**
reverses the entire change in one step.

## Set the scale and appearance

Choose **Scale** to change the minimum, maximum, ring count, circular or
polygon grid and the legend in the rendered image. **Auto** uses the
highest score as the maximum. Enter a fixed maximum when comparing charts
or when a change to the largest value should leave the scale unchanged.
Scores outside the scale keep their values and appear at the nearest
limit. Choose **Apply scale** to commit the settings together.

Click the heading above the chart to edit a simple title. Check **Rendered**
for the final Mermaid appearance. The line number beside the selected score
opens its declaration in **Source**. **Save** writes the draft.

The editor accepts `radar-beta` and `radar-beta:` charts with 3–24 distinct
axis identifiers and 1–12 series. Each series needs one nonnegative score
per axis. Both positional lists and named values work, including named
values written in a different order. Use **Source** for configuration,
special formatting or declarations that need repair. See the
[Mermaid editing guide](mermaid-editor-user.md) for the other diagrams.
