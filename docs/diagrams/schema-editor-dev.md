# Schema editing internals

[Schema](../../crates/clip-studios/src/text_editor/builder/schema.rs)
uses the text studio's shared validation job, source history, inspector,
preview and graph board. The file remains the authoritative model.
The [user guide](schema-editor-user.md) walks through all seven input
families.

## Build the source index

A document holds ordered groups, members and links. Each item exposes
separate source ranges for selection, replacement and removal. A port
consists of a card and an optional row. A connection can have two editable
ends, a fixed member and a movable end, or two fixed ends. Labels, operators
and multiplicities remain independent of endpoint ownership.

- [Mermaid](../../crates/clip-studios/src/text_editor/builder/schema/mermaid.rs)
  starts from the renderer model and native symbol facts. Relationships
  can declare endpoints before a body appears. Binding checks the number
  of relationships, even for parallel links. Only recognized tokens claim
  braces, aliases, members, attribute keys and relationship roles.
- [DBML](../../crates/clip-studios/src/text_editor/builder/schema/data/database.rs)
  uses the native schema AST and resolved column pairs. Every range keeps
  its offset in the original file, including a leading BOM. A partial's
  expanded fields can be selected without granting ownership to the
  receiving table. Positional records prevent insertion. Record-bearing
  columns, shared definitions and composite references have additional
  restrictions.
- [Erd](../../crates/clip-studios/src/text_editor/builder/schema/data.rs)
  uses the core parser and advances insertions past multiline options.
  [Nwdiag](../../crates/clip-studios/src/text_editor/builder/schema/data/network.rs)
  uses the shared block scanner. Network occurrences of the same host
  have a common identifier and separate addresses.
- [PlantUML](../../crates/clip-studios/src/text_editor/builder/schema/classes.rs)
  separates display names and identifiers, identifies simple inheritance,
  and binds recognized note targets. [Nomnoml](../../crates/clip-studios/src/text_editor/builder/schema/classes/nomnoml.rs)
  keeps member compartments and relation gaps distinct. Both reuse the
  [signature index](../../crates/clip-studios/src/text_editor/builder/schema/signature.rs)
  with Mermaid classes. Unrecognized signatures stay visible.

The design view is bounded to 64 declarations, 128 members per declaration
and 256 relationships. An action must own the range it changes. Whole-card
removal also requires a contiguous, isolated declaration with no external
uses and a separate confirmation.

## Propose and validate changes

[Draft](../../crates/clip-studios/src/text_editor/builder/schema/draft.rs)
keeps pending controls separate from the original selection. The canvas
and matrix share the same selection and endpoint picks. Escape first
cancels an active pick, then discards a draft. Search returns at most 96
visible results.

[Edits](../../crates/clip-studios/src/text_editor/builder/schema/edits.rs)
collect replacements against one immutable source revision. The patcher
rejects overlapping owned ranges and orders insertions on a token boundary.
Class renames use bound identifiers and type positions. DBML type changes
traverse the connected column family and fail together if a field is fixed.
Settings edits preserve untouched attributes. Removing a relationship
reifies an implicit entity where required.

The [validation worker](../../crates/clip-studios/src/text_editor/builder/validation.rs)
rebuilds the source index and checks the native render before accepting the
proposal. It rejects stale results through the shared session checks.
Selection restoration uses the shared view. Accepted graphical edits call
`Schema::after_edit` to transfer manual positions by stable card key
and move newly overlapping cards apart. Changing direction or replacing
the source starts a fresh arrangement.

## Verification

Run the focused tests and the private Files exercises from the project root.
The [acceptance script](../../scripts/diagram_schema_editor_acceptance.py)
drives the project harness and checks saved bytes before and after one Undo.
Use a separate output directory for each run.

```sh
cargo test --locked -p clip-studios --lib -- builder::schema
cargo build --locked -p clip-file-manager --features docs
for appearance in light dark
do
    for example in dbml defaults sampled class links endpoints isolated entities plant erd nomnoml network
    do
        python3 scripts/diagram_schema_editor_acceptance.py \
            --appearance "$appearance" --example "$example" \
            --output-dir "${XDG_CACHE_HOME:-$HOME/.cache}/schema/$appearance/$example"
    done
done
```
