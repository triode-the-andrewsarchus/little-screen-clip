# Mermaid mind map editor

The [Mind map guide](mermaid-mindmap-user.md) uses [Ideas](../examples/diagrams/ideas.mermaid) and [Field study](../examples/diagrams/field-study.mermaid). `builder::drawing::kind` routes the `mindmap` header to `mindmap::parse`. The surface implements the shared drawing, inspector, selection and cancellation interfaces.

## Source and revision boundaries

`mindmap/source.rs` reads the bundled Mermaid semantic model. The model supplies the parent and child indices, node types, descriptions, classes and icons. The source index skips the header, standalone comments and blank lines, then binds each topic to one physical declaration and its following decoration lines. Reverse traversal records a half-open preorder interval and byte range for each branch. Missing or unmatched declarations, unsupported delimiters, multiline topics and maps over 256 nodes fail indexing. Source editing remains available.

The token span, raw payload and proven editable title are separate. A quoted title changes inside the original quotes. Shape changes patch the delimiters around the payload. This keeps explicit IDs, Markdown delimiters, decorations and trailing comment spacing. A sanitized display value that cannot be matched to its original bytes has no writable title span. Plain labels with brackets require an explicit shape and are quoted when inserted.

`mindmap/edit.rs` makes one proposed revision per gesture. Branch moves use `drawing::move_lines` and the destination’s existing indentation. Reordering swaps whole ranges, leaving the separators between them intact. Moving the root, creating a cycle, deleting an annotated branch containing `%%`, mixed indentation within the moving block and excessive indentation growth are guarded. The editor keeps CRLF and an intentionally missing final newline.

A compact cursor in `View::focus` records the selected topic, isolated root, folded positions, inspector tab and optional next shape. Splicing old and new preorder intervals keeps positions meaningful even for repeated labels. The common validation worker reindexes the entire proposal and renders the result before the text session accepts it. The replacement surface consumes the cursor on acceptance. Draft text and drag state belong to a single source revision.

## Working view

`layout.rs` reserves subtree heights bottom-up and places visible topics outward from the root on alternating sides. Folding or adding a descendant keeps unrelated first-level branches on their original side. Only finite topic boxes accept hits. The same plan supplies the active path, direct add and fold controls, sibling navigation and drop feedback. The separate **Rendered** pane retains the full native output.

`gestures.rs` takes map commands only while the enabled canvas has focus and no draft is open. Text fields retain their own input. Shift+Enter checks the Enter event’s modifier state. The common release-position helper pins drag drops to their release event. `inspector.rs` renders only visible outline rows. A nonempty search scans the whole bounded model and can reveal a topic outside a folded or isolated branch.

## Verification

Run the focused tests with `cargo test --locked -p clip-studios --lib -- builder::mindmap`. Build the diagram worker and Files with the workspace’s normal host options. Run these checks against a private Weston/Niri session in both themes. Use a fresh output directory each time.

```sh
python3 scripts/diagram_builder_acceptance.py --example mindmap --appearance light --output-dir /tmp/mindmap-smoke
python3 scripts/diagram_mindmap_acceptance.py --example build --appearance dark --output-dir /tmp/mindmap-build
python3 scripts/diagram_mindmap_acceptance.py --example navigate --appearance dark --output-dir /tmp/mindmap-navigate
python3 scripts/diagram_mindmap_acceptance.py --example field --appearance dark --output-dir /tmp/mindmap-field
```

The shared smoke check drags a branch and verifies its indentation. The dedicated checks exercise the shape palette, continued insertion, search, keyboard moves, cancellation, isolation, branch removal and decorated labels. They check native preview pixels and compare the disposable file with the expected bytes after Save and Undo.
