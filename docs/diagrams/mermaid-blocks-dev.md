# Mermaid block diagrams

The [build pipeline](../examples/diagrams/blocks.mermaid) exercises the [block grid](mermaid-blocks-user.md) in Files. `builder::drawing::kind` maps the `block` and `block-beta` headers to `block_grid::parse`. The shared Mermaid header detector skips front matter, comments and a leading byte order mark. The proposal worker checks a fresh index and renders the resulting Mermaid document before the shared text session accepts an edit.

## Source correspondence

`block_grid/source.rs` asks `little_clip_core::diagram::mermaid::capture` for the canonical Block model and its editor facts. The cursor consumes the parser's ID, label, width, direction, style and reference spans in byte order. Only structural punctuation between symbols needs local interpretation. That includes anonymous groups, unnumbered spaces, `columns auto` and each closing `end`. A mismatch in child order, counts or link endpoints rejects graphical changes.

A block’s first occurrence fixes its position. A later occurrence can update its shape or label. A single `space:3` contributes three model children but only one source token. An insertion inside it replaces just that token with the remaining prefix, new declaration and remaining suffix. Local changes preserve the surrounding statements and line endings.

Links can also declare their endpoints. A structural edit must keep the first occurrence in the requested cell. For interleaved definitions, background indexing prepares an equivalent source with the endpoint declarations in place and links after the blocks. It recaptures and checks that projection before enabling layout commands. Ordinary field edits still use the original ranges. Removing a link retains any endpoints it declares. Removing a subtree also detaches affected links and updates style and class targets.

## Geometry and interaction

`layout.rs` sizes local grids from the leaves up and translates their rectangles in a second pass. Occupied widths advance the cursor to the next free column or the next row, matching the native renderer’s row breaks. The working grid reserves independent targets for authored gaps and trailing slots. A group owns its own column count. A parent cannot be dropped inside its descendants.

`layout/routes.rs` reserves straight routes first, then scores alternate elbows against node bodies, group labels and previous paths. A gap traversed by one straight wire offers a **Split** checkbox. Placing a block there can retarget the original link and continue its marker to the old destination. The command changes both the grid and the link in one revision. The native preview retains Mermaid’s own direct paths and text placement.

The shared camera owns fit, pan and zoom. `tools.rs` holds transient drag, keyboard and popup state. The immutable grid and its hit geometry belong to a single revision. Only a requested ID or link index is restored after a successful replacement. The index is bounded to 384 editable cells, 384 links, 12 nested groups and 32 explicit columns or cells per width. Larger or ambiguous files remain available in Source.

## Verification

Run `cargo test --locked -p clip-studios --lib -- builder::block_grid`. Tests include implicit endpoints, rich labels, style references, nested moves, class overrides, every shape, bounded input and real rendering.

Build Files with `cargo build --locked -p clip-file-manager --features docs`. Run `python3 scripts/diagram_block_grid_acceptance.py --output-dir /tmp/blocks-dark --appearance dark` and repeat in a fresh directory with `--appearance light`. The harness uses its own Weston and Niri session and a scratch copy of the example. It checks native preview pixels, held drags, keyboard moves, group wrapping, line jumps, guarded saves and byte-exact Undo.
