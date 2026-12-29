# Vega and Vega-Lite renderer review

Reviewed 2026-11-13. The implementation uses canonical Vega 6.4.0 and Vega-Lite
6.5.0 in the application's existing bounded QuickJS interpreter. It uses a
limited text and glyph adapter without a browser, DOM or Node installation.
Vega-Lite compiles the actual JSON grammar to Vega. Vega executes that dataflow
and exports SVG through its public `View.toSVG()` API. The shared SVG composer
then outlines labels with bundled metric-compatible fonts and applies the common
image and dimension policies.

## Candidate comparison

| Candidate | What it actually implements | Decision |
| --- | --- | --- |
| [Vega](https://github.com/vega/vega) and [Vega-Lite](https://github.com/vega/vega-lite) | Canonical grammar compiler, expression parser, transforms, scales, axes, legends and scenegraph/SVG renderer. JavaScript libraries, usable headlessly. | Selected in the existing interpreter. This preserves authored semantics instead of translating a small chart subset. |
| [vl-convert-rs](https://github.com/vega/vl-convert) | A genuine Rust conversion library embedding the canonical JS compiler/renderer in V8; it also owns Canvas 2D/font integration. It is not a separate pure-Rust Vega parser. | Strong compatibility alternative, but duplicates the already-approved script runtime and brings a substantially larger runtime/dependency boundary. Keep as a future option if accurate canvas layout becomes necessary. |
| [VegaFusion](https://github.com/vega/vegafusion) | Native Rust analysis, query planning and supported transform execution, with Python/JS integration for scaling Vega. It does not replace Vega's entire mark/layout/SVG renderer. | Valuable for large datasets; not a standalone renderer for this task. Adding its compute stack would not remove the canonical renderer. |
| [Charton](https://github.com/wangjiawen2013/charton) | A genuine native Rust grammar-of-graphics library, with SVG, raster and GPU backends. Its documented input is its own Rust dataset/mark/encoding API. | Considered honestly as a native renderer. Altair-inspired API is not evidence of accepting Vega/Vega-Lite JSON. A translation layer would introduce a second partial grammar and lose compatibility. |
| [Plotters](https://github.com/plotters-rs/plotters) | Native Rust plotting and SVG/raster drawing using its own chart-building API. | Useful drawing primitives, not a Vega schema parser/compiler. Reimplementing the two grammars on it is not a practical compatibility improvement. |
| [vega_lite_4](https://docs.rs/vega_lite_4/latest/vega_lite_4/) | Generated schema structures and JSON builders for Vega-Lite v4. Its documentation calls it a thin wrapper. | Data-model/export support, not a native parser/layout/SVG renderer. It would also pin an older grammar. |
| [vega 0.0.1](https://docs.rs/vega/0.0.1/vega/) | The published crate contains generated schema structures; `lib.rs` exports `schema` and serde dependencies. | Schema bindings, not a renderer. The crate name is not compatibility evidence. |
| [vega-view](https://docs.rs/vega-view/latest/vega_view/) | Nushell chart viewer using Wry and a platform webview. | Conflicts with the no-browser requirement. |
| [encdr](https://docs.rs/encdr/latest/encdr/) | Hardware/device/screen interface library. | Name-search false positive; unrelated to Vega grammar rendering. |

These comparisons use primary project documentation and the published crate
source. No candidate was called a native schema renderer solely because its
package name or API resembles Vega. No global tools or packages were installed.

## Graphical editing comparison

The [canonical Vega Editor](https://github.com/vega/editor) is a browser-based
source/live-preview environment, with examples and debugging tools. It is the
compatibility reference for authored source, not an embeddable native widget.
[Lyra](https://github.com/vega/lyra) supports graphical mark placement, property
bindings and data pipelines; its own README distinguishes incomplete Lyra 2
work from its stable branches. [Voyager](https://github.com/vega/voyager) provides
field-to-channel specification and chart recommendations, with a browser
React/Redux interface. None is an existing egui/Rust editor that can be imported
without bringing a browser engine.

The [chart designer](vega-editor-dev.md) now shares the text session's
revision tracking and native preview. It edits bindings, layers, styles
and individual inline records. General dataflow expressions stay in Source.

## Boundaries and fidelity

- The worker installs its loader in the `View` constructor before data
  requests begin. It accepts inline data, named inline datasets and exact
  [Vega example keys](../../vendor/vega-datasets/README.md). Filesystem,
  network and image requests are disabled. Missing data fails the render
  with a diagnostic so an incomplete plot cannot look like a valid result.
- The worker recognizes `data/`, `./data/`, the official Vega dataset
  site and the pinned jsDelivr 3.3.1 prefix. It can decompress at most
  12 MiB of bundled data per request. A separate optional catalog matches
  literal URL entries to fixed filenames before interpreter execution.
  It reads at most eight entries totaling 2 MiB through
  `DocumentResources` under the user's Vega sample cache. Only bytes
  matching the pinned SHA-256 and valid UTF-8 can reach the interpreter.
  JavaScript has no file access. See [installing an optional sample](vega-editor-user.md).
- JSON enters the interpreter as data. Vega-Lite compiles to Vega and
  Vega evaluates the chart. The worker settles dynamic force transforms
  and runs up to 48 virtual 17 ms ticks for immediate layout timers.
  The queue holds 128 timers with a 512-callback ceiling. At most 60
  playback steps are available when every timer has the same integer
  interval between 100 and 60,000 ms. Passive views, mixed periods and
  unsupported intervals keep the first frame. The view is finalized on
  every exit. The interpreter normally stops after three seconds of thread
  CPU time or five seconds of elapsed time. Once the built-in loader has
  decoded a table larger than the 256 KiB chart source limit, it permits
  four seconds of CPU time and seven seconds of elapsed time in total.
  This covers charts that bin and filter 200,000 rows. The clock starts
  once per render. Repeated loads cannot reset it. The outer worker keeps
  its six-second CPU and eight-second elapsed limits.
- For crossfilter indexes of 4,096 to 262,144 finite numeric entries, the
  worker supplies a stable permutation of row numbers. Equal values keep
  their input order, including positive and negative zero. Vega applies the
  permutation and evaluates its original filters and aggregates. Mixed,
  missing and non-finite values use the original JavaScript comparison.
  Only Vega-Lite requests evaluate the Vega-Lite compiler.
- A narrow canvas adapter measures text and rasterizes glyph masks for
  word placement with bundled fonts. It limits the long edge to 2,048
  pixels and total raster work to 16 megapixels. It supplies no DOM or
  general browser graphics environment. A cramped fit chart may rerun
  with outer padding to preserve its plot and title.
- For a single projected geometry transform in compiled Vega-Lite,
  `clipVegaProject` retains the projected path between layout and SVG
  output. This avoids a second pass over large county maps. The common
  SVG compositor preserves the chart viewport and its authored padding.
  Tooltips, input bindings and pointer events stay inactive.
- QuickJS lacks browser `structuredClone`, which Lite 6.5 calls. The local prelude
  preserves JSON values, undefined, non-finite numbers, dates, regular
  expressions, arrays/holes, maps, sets, typed arrays/buffers, cycles and shared
  references. Functions and symbols are rejected. Browser transferable objects,
  DOM objects, shared buffers and Error-specific cloning semantics are outside
  this data-only compiler use and are not claimed.

## Provenance and validation

Pristine npm archives were pinned, their SHA-512 integrity checked, and imported
files SHA-256 recorded separately in `vendor/vega-js/PROVENANCE.md` and
`vendor/vega-lite-js/PROVENANCE.md`. Both are BSD-3-Clause; each distinct copyright
text is retained. The conservative dependency license closure is recorded in
`vendor/vega-js/licenses/inventory.json`, with exact package/archive/license-file
hashes. It retains CLI/type dependency notices even when Rollup omits that code.
The Vega-Lite UMD sourcemap lists its own 181 source files and its only UMD
external is Vega. The preview uses the readable Vega bundle with the
[local crossfilter change](../../vendor/vega-js/PROVENANCE.md#local-change).
The upstream minified bundles are unchanged.

Review fixtures:

- `docs/examples/diagrams/native-vega.vega.json`: inline records, formula
  transform, band/linear scales, axes, title and rectangles.
- `docs/examples/diagrams/native-vega-lite.vl.json`: aggregation, grouped bars,
  field offset, legend, rounded marks and authored colors.

Run `cargo test -p clip-diagrams --lib diagram::vega` for rendering,
offline data, timer, canvas and loader tests. Use the
[chart acceptance checks](vega-editor-dev.md) for native editing.
