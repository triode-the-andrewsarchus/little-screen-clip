# D2 graph editing internals

The [D2 walkthrough](d2-editor-user.md) uses three small documents. Together
they cover compound nodes, a connection chain, SQL columns and the difference
between a display label and a key.

## Index and proposals

`clip_diagrams::diagram::d2_source::capture` projects the pinned D2 parser's
typed syntax tree onto UTF-8 byte ranges. Indexing does not run layout,
load imports or expand variables. The shared diagram builder runs this
work off the UI thread.

The reader in `clip-studios` under `text_editor/builder/graph/d2` resolves
keys in their original scope. A quoted dot belongs to its key. Bare `_`
ascends to the parent. A property starts at the first unquoted reserved
word. Each use keeps both the spelling span and the qualified path span.
Tables and classes fold children into ports after collecting all declarations
so an earlier connection can name a later field.

- A label edit patches its scalar. Quoted text escapes D2 substitutions.
  Computed and formatted values remain under source control.
- A field rename updates the key tokens that resolved to the same field.
  A move recomputes each relative path, leaving the original statements,
  indentation, comments and line endings in place. Unknown references,
  nested children and conflicting names block the move.
- A chained relationship keeps one operator per segment and a shared span
  for caption and style. Endpoints between neighboring segments are shared.
  Splitting duplicates the suffix only for a standalone single-line chain.
  Opaque indexed edges disable operations that could change link identity.
- The builder reindexes a proposal and checks a native render before
  publishing one revision to the common text history. A superseded proposal
  cannot replace a newer source edit.

The source index accepts 256 KiB, 4,096 declarations and properties, 32
nested scopes, 576 elements including members, 64 displayed nodes and
256 connections. Repeated path substitutions and chain expansion stop at
the source budget. Inputs that require more stay in Source.

## Native geometry and interaction

D2 produces the PNG through its native scene builder so rich labels retain
their appearance. A worker separately projects the same export's outer SVG
groups, paths, row bounds and caption cutouts into a small geometry tree.
Only direct, recognized groups in the D2 viewport contribute identities.
The projection emits its own IDs, admits numeric geometry and never copies
source IDs, links, CSS or user markup. The group budget is 1,024. The
editor resolves those IDs through D2's own node and edge naming rules.
Unresolved names have no artwork target. The source-based views remain
available.

`graph/artwork.rs` shares camera, selection, connection and navigation
gestures with Graphviz. Only a fresh frame provides targets. Hit testing
maps the complete image including the D2 viewport origin, then prefers
a precise field or shape over a nearby path and the enclosing container.
A single native path supplies endpoint handles in authored order, including
for reverse arrows. Label rectangles remain pickable while the trace
highlight clips around each caption. The fit command can ignore most of
D2's default empty border. A custom margin leaves the full page in view.

The native host opts into `sql_row_ports` in the vendored D2 facade.
When compiled edge metadata specifies a SQL column and the document has no
explicit layout engine, the dispatcher chooses its existing ELK layout.
This keeps row endpoints identical in PNG, SVG and the picking geometry.
An explicit layout and the public WASM defaults still take precedence.

For a single board, the worker resolves a root edge style such as
`(** -> **)[*].style.stroke` against the compiled graph. It emits a
scoped rule for each distinct endpoint pair with the matching arrow.
Keeping `[*]` on the pair lets the compiler style parallel links and new
links appended by **Add after**, even when the rule comes first. Later
overrides retain their precedence. The source editor keeps the original
wildcard and its location. The worker limits expansion to 4,096 link and
rule combinations and the usual 256 KiB D2 source budget.

Both Files and the studio paint the native scene raster. The scene's
image resolver checks registered raster copies for exact HTTP(S) keys,
then looks up recognized catalog URLs in the shared icon packs.
An unrecognized web link can use a device or service symbol if all of
its shape captions identify the same role. The resolver passes only
verified PNG data or bundled SVG bytes into the scene importer. Missing assets keep D2's
placeholder. For multiple boards the worker composes a bounded sheet of
up to sixteen frames, with board names and distinct SVG ID namespaces.
The sheet has no single-board picking map.

## Verification

Run the focused checks from the repository root.

```sh
cargo test --locked -p clip-diagrams --lib -- diagram::d2
cargo test --locked -p clip-ui --lib -- vectors::svg::trace
cargo test --locked -p clip-studios --lib -- builder::graph::d2 builder::graph::dot
cargo build --locked -p clip-diagrams --bin clip-diagram-worker
cargo build --locked -p clip-file-manager --features docs
```

For private desktop coverage use a new output directory for each run.

```sh
out=$(mktemp -d)
for theme in light dark
do
    for example in portal tables
    do
        python3 scripts/diagram_d2_acceptance.py --appearance "$theme" \
            --example "$example" --output-dir "$out/$example-$theme"
    done
done
```

The suite checks actual canvas pixels, native selections, pointer and
keyboard gestures, exact saved bytes and single-step Undo. The shared
`diagram_builder_acceptance.py` cases `d2` and `columns` cover styled links
and field-to-field creation. Also rerun `diagram_graphviz_acceptance.py`
and `diagram_mermaid_acceptance.py` when changing shared interaction or
caption clipping.
