# Architecture editor internals

The [architecture editor](architecture-editor-user.md) in
`clip-studios/src/text_editor/builder/architecture` serves Structurizr,
PlantUML description diagrams and the two C4 dialects. The shared
`drawing::Surface` routes all of them through the builder's asynchronous
source index, proposal checker, native diagram worker and document history.
A gesture produces a candidate string. The builder reparses and renders
that proposal before committing the corresponding text edit. A rejected
proposal leaves the previous source and its history intact.

## Source ownership

`source.rs` records each declaration's byte range, optional body, editable
fields and owner in the original document. It collects relationships
before binding their two endpoint tokens to model elements. These tokens
remain in authored order even for a left-pointing arrow. Implicit PlantUML
endpoints keep their original spelling. A repeated alias or an unsupported
scope cannot redirect an edit to an unrelated declaration.

The shared nested board supports 64 elements and 256 relationships.
`edit.rs` computes legal destinations for an element. Moving a scope
excludes every descendant. Ordinary moves carry complete lines, preserving
nested contents and line endings. New declarations precede existing
relationships in the same block when the syntax requires earlier
definitions. The model inspector shares its endpoint selection and
filtering rules with connection gestures.

`source/plant.rs` distinguishes quoted display names, bracket shorthand,
alias positions and optional local decorations. A role conversion on a
shorthand requires an independent alias. `plant.rs` updates just the
operator, dependency annotation, stereotype or color span involved in a
change. PlantUML C4 choices reflect the imported bundled library.
`source/c4.rs` tracks positional and named metadata, including empty
arguments. Mermaid C4 additionally cross-checks native symbol spans and
the typed model. Its style targets follow renamed aliases and retargeted
links.

## Structurizr views

`clip-diagrams/src/diagram/structurizr_source.rs` obtains the workspace
syntax tree and token locations from the pinned DSL parser. The lexer
reports character positions. A character-to-byte index and the location
of the next token delimit the original UTF-8 spelling, including escaped
strings. The parser's `resolve_with_identifiers` entry point resolves that
tree with the same self-contained workspace policy as rendering. The
returned alias map ties each view member to its declaration, including
multiple deployments of a single container. The editor never guesses
identity from a display label.

For a static or deployment animation, the parser groups selectors by
source line. The preview resolves element and instance names, static
declarations, outgoing neighbor selectors and `element.tag==` against
the members of that view. It removes undisclosed element and edge groups
from copies of the single native layout. A final frame that would omit
an element, unknown selectors or an over-budget sequence fall back to
the complete diagram. The ordinary compositor scopes SVG IDs before
numbered panels are arranged into a sheet. Separate limits of 16 planes
and 256 selectors per animation bound the expansion.

View binding caps the model at 32 KiB and 512 statement rows, with at
most 128 element declaration tokens and 512 arrows across the document.
It accepts up to 16 views, 64 resolved members and 256 relationships or
steps per view. Constants stay outside this projection. External includes,
workspace extension, scripts and plugins remain unavailable.
When resolution fails, the source index can still serve the model and
the affected view explains its editing limitation.

- `workspace/index.rs` indexes each supported view in source order, then
  matches it with the resolved view of that kind. A missing body still
  occupies its place. Ambiguous compact declarations are protected.
  Title and layout edits replace only their own argument, retaining
  layout distances, styles and unrelated clauses.
- `workspace/map.rs` translates local board indices back into model
  identities. Membership changes append one explicit include or exclude
  clause. The resolver recomputes membership, implied links and
  replicated relationships. Only an addressable model declaration can
  be opened for editing.
- `workspace/dynamic.rs` pairs one authored step per physical line with
  its resolved endpoints and reply flag. Messages have independent text
  spans. A reorder moves a complete line, including a trailing comment.
  Explicit numbering, parallel groups and multiple steps on a line require
  Source for reordering. The worker rejects a reply with no preceding
  request when the model has no corresponding reverse relationship.
- `workspace/panel.rs` resolves the selected page key in the new revision
  after Undo or Redo. Returning to a missing page refits the fallback
  canvas. A single dynamic or deployment view opens directly on first use.

## Verification

Run `cargo test --locked -p clip-diagrams --lib -- structurizr` and
`cargo test --locked -p clip-studios --lib -- builder::architecture`.
The tests include compact syntax, multibyte offsets, CRLF, replica identity,
camera recovery, invalid reply order, group movement, alias protection,
metadata slots and native rendering.

Prepare the diagram worker and Files with its docs feature. Run each
case in the private compositor, using a fresh output directory per run.

```sh
for theme in light dark
do
    for example in pipeline requests deployment components use-cases c4
    do
        python3 scripts/diagram_architecture_acceptance.py \
            --appearance "$theme" --example "$example" \
            --output-dir "/tmp/architecture-$theme-$example"
    done
done
```

The application checks exercise the authored fixtures, assert exact
saved bytes and verify Undo. They cover member exclusion, adding a view,
reply and reorder gestures, instance placement and reassignment,
component styling, hierarchy changes and endpoint retargeting.
