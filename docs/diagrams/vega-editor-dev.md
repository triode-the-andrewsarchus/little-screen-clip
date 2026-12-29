# Vega chart editing

The chart designer in `clip-studios/src/text_editor/builder/chart.rs`
shares one text revision, cursor and edit path across Build, Data, Style
and Layers. The worker compiles the real chart. See
[the renderer notes](vega-research-dev.md) for the embedded engines,
loader restrictions and timer limits.

Playback belongs to the editor's `diagram_preview` session. The worker
can return an optional `ChartFrame` with the original epoch, interval and
step number. A response without it remains a still image. A tick recreates
the chart in a fresh worker and advances its virtual clock to the requested
step. Only one frame may be in flight. The last published frame remains
visible while it runs. Pause cancels the pending job. An edit, suspension
or source replacement discards the timer state. Playback never changes
document bytes or adds an undo entry.

## Source identity and proposals

- `json.rs` records byte spans from borrowed JSON values. Keys are decoded
  for lookup. New literals use JSON escaping. Edits replace disjoint ranges
  from right to left, leaving unedited number spellings, expressions,
  escaped strings and line endings intact.
- `Sheet` resolves the selected mark, its own channels, inherited
  Vega-Lite channels and shared inline data. A new Vega-Lite override is
  copied from the inherited binding. Raw Vega reads update properties
  ahead of enter properties. A field change follows a dedicated scale
  only when its data, field and single use match.
- Each proposal is indexed again and rendered through the shared
  validation job. The host accepts a checked result only for the original
  revision. Selection changes following an insertion or reorder travel
  with the old layer's weak identity. A rejected draft keeps that layer
  alive. Drags carry the layer identity as well, so a stale field cannot
  rebind an unrelated document.

## Editing boundaries

The shared designer limits a source to 256 KiB. The JSON index rejects
duplicate keys, more than 32,768 values or more than 64 nesting levels.
There are at most 32 direct layers. Field discovery uses 512 object rows,
24 source columns and up to 32 fields including transform aliases. The
table virtualizes offscreen rows. Extra or inconsistent fields stay in
the JSON and follow the row when it moves.

For a literal data URL, the palette reads Vega-Lite field definitions
and raw Vega `format.parse` entries from the source index. It resolves the
selected layer before inherited encodings and deduplicates by field name.
Only inline records supply numeric row indices and draggable data handles.
The editor never opens a linked file or assumes a schema from its name.
The [worker's offline catalog](vega-research-dev.md) is separate.

`plot.rs` indexes paired numeric observations before display. Each handle
maps to exactly one row. Computed axes, bins and aggregates stay in the
column view. Explicit two-number domains are used where they contain the
data. Other extents fit the source values. The local point plot works in
linear source coordinates. Only the native preview represents the final
scales and transformations. A drag edits at most two original numeric
tokens, with a single proposal on release. Placing a copy inserts a
modified record beside its original.

`layers.rs` promotes a Vega-Lite unit by moving its original mark and
encoding into the first layer while retaining root data and transforms.
An overlay copies relevant channels and any layer-local data source.
Line overlays keep existing detail channels or derive them from group
offset fields so that each series gets a separate line.
Raw Vega overlays carry the original `from` clause. Centered positions
use half a band on either categorical axis. When sharing a simple
single-field domain with a new series, the editor expands the domain to
include both measures. Explicit domain ranges and expressions remain
untouched. Copying an existing mark omits its name to avoid reusing its
identity. Structural changes are disabled for mixed groups and
parameterized compositions. Unsupported charts retain Source and Rendered.

## Checks

Run `cargo test --locked -p clip-studios --lib -- builder::chart`.
Tests exercise the source index, private and shared scales, layer order,
mark conversion, protected expressions, inherited fields, coincident
points and native rendering. Build Files with its docs feature and prepare
the diagram worker for private application checks.

```sh
for theme in dark light
do
    for example in routes overlap vega weather workshop grouped blank
    do
        python3 scripts/diagram_chart_acceptance.py --appearance "$theme" \
            --example "$example" --output-dir "/tmp/chart-$theme-$example"
    done
done
```

The private script checks the chart canvas and saved bytes. The data
cases cover cancelling a drag, separating overlapping points, moving
both coordinates, adding a final record and editing an exact cell.
The chart cases cover band alignment, shared scales, fixed paint, layer
order, grouped lines, labels on horizontal bars and starting a new file.

The shared `diagram_builder_acceptance.py` adds `chart`, `channel` and
`scale` cases for raw record bars and field drops on the native preview.
