# XML layout editor

The [user guide](layout-editor-user.md) covers pointer and keyboard workflows.
The implementation lives in `crates/clip-studios/src/text_editor/builder/layout.rs`
and its child modules. Files and workbench use the same session, canvas,
application palette and inspector controls. The renderer stays in its worker.

## Editing and validation

- `Book` indexes the current draw.io pages or BPMN planes. Its selected
  `Layout` owns source spans, node and edge geometry, and transient tools.
  `Region` identifies the exact range to install and the page to verify.
  Only page creation, duplication, renaming or reordering targets the whole
  draw.io envelope. BPMN planes refer to the shared definitions document.
- Parsing uses a 16,384-node XML budget. The canvas accepts 16 pages or
  planes, 128 shapes and 256 links per layout. A draw.io envelope has a
  combined 512 KiB expanded-body limit. The indexing queue handles page
  compression and decompression. Keep compressed source jumps disabled
  because a range in the decoded body cannot select characters in Base64.
- A gesture stages one proposal using original byte ranges. Attribute edits
  retain quoting. Element insertion handles compact and indented parents
  and expands supported self-closing containers. Unknown external references
  suppress destructive operations. Namespace-qualified edits use in-scope
  prefixes. Avoid serializing a reconstructed XML document.
- The shared validation path installs the proposed region, rebuilds the
  index and checks the destination. draw.io and BPMN also run the native
  rendering preflight. UMLet uses structural validation and the separate
  preview companion. A successful index does not establish that a custom
  UMLet instruction will render. The guarded text session owns Undo, Save,
  request cancellation and source revision checks.

## Coordinates and ownership

**draw.io.** The flat cell list is indexed by ID, including object wrappers.
Follow visible layer and ancestor chains, bounded to 64 steps. Local geometry
and parent offsets determine world bounds. Converting back on a move changes
the parent attribute only when needed. A frame move leaves its children's
local positions untouched. Relative children and locked positions are fixed.
New connections use the closest common ancestor when available. The vendored
source API supplies the bounded page codec, shared connector router and visible
HTML label text. Editing a uniquely bounded text run preserves its wrappers.
Ambiguous split runs remain read-only.

The renderer and editor both use `route_terminals`. A terminal can be a
vertex with a local transform or a point in the edge parent's coordinates.
The layout stores the original waypoints separately from the projected path.
For orthogonal connectors without pinned ports, a single bend aligned with
a terminal can choose the departure or arrival side. Parallel runs retain
their individual attachment coordinates. A bend beyond both boxes keeps
the detour instead of sending a segment back along the same line.
Only an attached pair has two XML binding ranges. A wire with a free end
can still carry bends. Electrical symbols share their outline, lead positions
and transform through `drawio_source`. The renderer resolves opted-in object
placeholders once in ancestor scope, escaping the values as text and charging
the page budget. The editable label keeps its original placeholders.
Elbow waypoints select the shared run. A floating endpoint can enter along
the adjacent side when that run reaches its bounds. The renderer places
relative child captions along the parent route and cuts a local gap in the
connector stroke for its own caption. Absolute captions use the bounds of
the route as the origin for their saved offset.

Built-in draw.io stencils and simplified country outlines live in the
vendored renderer. The layout indexer prepares small transparent tiles with
the same stencil renderer and a smaller decoded image budget. The indexer
prepares the tiles after checking the shape and connection counts. Dragging and resizing
repositions the tile until the next indexed revision supplies updated artwork.
Both surfaces keep using the existing source style and geometry.

**BPMN.** The selected plane resolves a process or collaboration. Scopes
map participant, lane and direct node IDs to semantic records and DI shapes.
A cross-lane move within one participant relocates the flow-node reference.
A pool move translates its child geometry and the internal waypoints of
attached connections. Resizing a complete horizontal lane stack changes
row widths and the final row's height. Do not infer ownership where scopes,
lanes or participant references are ambiguous. A sequence flow and message
flow have different owners. Only the former edits explicit incoming and
outgoing records. The editor checks these structural constraints and does
not validate execution semantics.

The preview reads BPMN color attributes by namespace, including the HTTP
and HTTPS forms of the OMG color namespace and the bpmn.io color dialect.
It preserves per-plane paint even when a DI record has no ID. The private
render model places wrapped boundary captions and draws authored data
inputs and outputs with the folded-page glyph and separate arrow markers.

**UMLet.** A UXF relation stores offsets in units of the default grid of
ten. Scale only those offsets by the saved zoom divided by ten when reading,
and invert that conversion on write. Shape bounds already use saved units.
The companion accepts integer zoom levels 1 through 40. Endpoint attachment
is inferred from border contact. Free endpoints remain movable independently.
Class compartments, note lines and relation properties are indexed separately.
A member move swaps source lines within its compartment. Keep encoded line
ranges distinct from the visible text.

Legacy `umlet_diagram` files retain the original envelope and `type` fields.
The companion admits historical built-ins through explicit constructor aliases.
Unknown custom classes and executable drawing instructions report an error.

## Routing and interaction

The palette and the drawing share shape painters. Palette payloads carry a
document identity, and a drop uses the primary release position even when
a subsequent pointer move is queued. Canvas keys go through the shared
focus gate. Page changes cancel pending gestures. A preview and its final
gesture resolve the same target and placement in world coordinates.

Automatic routing scores direct and offset paths for collisions, shared
segments and length. Only creation, retargeting and explicit route actions
replace the run of bends. BPMN keeps its endpoint elements. draw.io stores
internal points relative to the edge parent. UMLet recomputes a relation's
rectangle if a point moves outside it. If a waypoint contains additional
data, removal fails closed.

## Verification

Run `cargo test --locked -p clip-studios --lib -- builder::layout` and
`cargo test --locked --manifest-path vendor/document-svg-drawio/Cargo.toml --test source`.
The tests exercise the [release](../examples/diagrams/release.drawio),
[dispatch](../examples/diagrams/dispatch.bpmn),
[order](../examples/diagrams/order.bpmn) and
[UML class](../examples/diagrams/umlet/class-relations.uxf) fixtures.

Build Files with `cargo build --locked -p clip-file-manager --features docs`
and prepare `clip-diagram-worker` and the UMLet companion. Run
`python3 scripts/diagram_layout_acceptance.py --example drawio --appearance dark --output-dir /tmp/layout-drawio-dark`.
Repeat with `compact`, `bpmn`, `umlet` and `umlet-dense` and both appearances
in fresh directories. The compact case selects a shape at 656 × 460, changes
its label in the inspector and verifies the rendered draft, saved bytes and
Undo before restoring the split layout.
The dense case repeats the example class 80 times. It checks
that the [raster fallback](vector-previews-dev.md) shows the page and that
the outline can find the last class for a rename.
The script uses a private Weston and Niri session. It checks preview pixels,
semantic and geometric edits, guarded saves, and restoration of every
original byte after one Undo. Keep captures outside the repository.
