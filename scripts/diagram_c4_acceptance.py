#!/usr/bin/env python3
"""Exercise Mermaid C4 models in the private 1280×800 Files harness."""
from diagram_builder_acceptance import EXAMPLES
from diagram_history_acceptance import saved
from diagram_mermaid_acceptance import replace_field, run_example_acceptance
from diagram_schema_acceptance import artwork, rendered
from diagram_topology_acceptance import undo
from diagram_wireviz_wiring_acceptance import drag, held_drag
from file_manager_acceptance import wait_for
import ui_acceptance_capture as private

SOURCE = (EXAMPLES / "c4.mermaid").read_bytes()
SHOPPER = (488, 394)
CHECKOUT = (266, 578)
API = (482, 581)
SUBMITS = (376, 581)


def join_and_move(session, path):
    with held_drag(session, SHOPPER, API):
        session.observe("02-drag", ["Drag between elements"], preserve_pointer=True)
        session.key("Escape")
    drag(session, CHECKOUT, API)
    session.observe("03-duplicate", ["already exists"])
    session.key("s", "ctrl")
    assert path.read_bytes() == SOURCE, "Escape and duplicate links must preserve the source"

    drag(session, SHOPPER, API)
    joined = SOURCE + b'    Rel(shopper, api, "Uses")\n'
    saved(session, path, "04-join", joined, ["Relationship"])
    undo(session, path, "04-join", SOURCE)

    session.click(699, 239)  # Move
    drag(session, SHOPPER, (483, 538))
    person = SOURCE.splitlines(keepends=True)[2]
    moved = SOURCE.replace(person, b"").replace(b"    }\n", b"    " + person + b"    }\n")
    saved(session, path, "05-move", moved, ["Escape cancels"])
    undo(session, path, "05-move", SOURCE)
    session.click(699, 239)

    session.click(*API)
    session.click(234, 204)
    session.observe("06-types", ["External", "Database"])
    session.click(186, 307)  # Database
    replace_field(session, 438, 203, "Ledger")
    session.click(618, 204)  # Add linked
    created = SOURCE.replace(b"    }\n", b'        ContainerDb(ledger, "Ledger")\n    }\n')
    created += b'    Rel(api, ledger, "Uses")\n'
    saved(session, path, "07-linked", created, ["Ledger"])
    undo(session, path, "07-linked", SOURCE)


def boundaries(session, path):
    session.click(484, 508)  # Store heading
    session.click(935, 333)  # Connect
    session.observe("07-armed", ["Click another element"])
    session.click(*SHOPPER)
    joined = SOURCE + b'    Rel(store, shopper, "Uses")\n'
    saved(session, path, "07-boundary", joined, ["Relationship"])
    undo(session, path, "07-boundary", SOURCE)
    session.click(484, 508)
    session.click(892, 365)  # Dissolve boundary
    flat = SOURCE.replace(b'    System_Boundary(store, "Store") {\n', b"")
    flat = flat.replace(b"    }\n", b"").replace(b"        Container", b"    Container")
    saved(session, path, "07-flat", flat, ["Outline"])
    undo(session, path, "07-flat", SOURCE)


def relationships(session, path):
    session.click(*SUBMITS)
    session.click(1047, 202)  # Target
    session.observe("08-targets", ["Orders", "Shopper"])
    session.click(1004, 349)  # Orders
    session.click(1103, 202)  # Retarget
    retargeted = SOURCE.replace(b"Rel(web, api,", b"Rel(web, db,")
    saved(session, path, "09-retarget", retargeted, ["Relationship"])
    undo(session, path, "09-retarget", SOURCE)
    session.click(*SUBMITS)
    session.click(921, 395)
    session.click(887, 468)  # Two-way
    two_way = SOURCE.replace(b"Rel(web,", b"BiRel(web,")
    saved(session, path, "10-both", two_way, ["Relationship"])
    undo(session, path, "10-both", SOURCE)

    session.click(*SUBMITS)
    session.click(944, 234)  # Style
    session.observe("11-offset", ["Rendered label offset"])
    replace_field(session, 852, 436, "23")
    session.key("Return")
    session.click(720, 470)
    offset = SOURCE + b'    UpdateRelStyle(web, api, $offsetY="23")\n'
    saved(session, path, "12-offset", offset, ["Relationship"])
    session.click(983, 395)  # Reverse, including the style reference
    reverse = offset.replace(b"(web, api,", b"(api, web,")
    saved(session, path, "13-reverse", reverse, ["Relationship"])
    session.click(1063, 395)  # Remove the link and its own style
    removed = b"".join(row for row in SOURCE.splitlines(keepends=True) if b"Submits" not in row)
    saved(session, path, "14-remove", removed, ["Outline"])
    undo(session, path, "14-remove", reverse)
    undo(session, path, "13-reverse", offset)
    undo(session, path, "12-offset", SOURCE)


def properties(session, path):
    session.click(*API, delay=0.04)
    session.click(*API)
    session.observe("15-select", ["Technology", "Description"])
    private.run_checked(["wtype", "-d", "26", "Checkout API", "-s", "180"], env=session.env)
    replace_field(session, 960, 302, "Go")
    session.key("Return")
    edited = SOURCE.replace(b'Order API", "Rust', b'Checkout API", "Go')
    saved(session, path, "16-edit", edited, ["Technology"])
    undo(session, path, "16-edit", SOURCE)

    session.click(*API)
    session.click(1001, 205)  # Style
    session.observe("17-fill", ["Rendered colors"])
    session.click(846, 262)  # Green
    green = SOURCE + b'    UpdateElementStyle(api, $bgColor="#158672")\n'
    saved(session, path, "18-color", green, ["Technology"])

    def painted():
        session.observe("18-native", ["Rendered"])
        return artwork(session.output / "18-native.png", (21, 134, 114), minimum=350,
                       bounds=(835, 522, 1182, 765))
    wait_for(painted, "fill changed on the actual worker output")
    replace_field(session, 935, 236, "sales")
    session.key("Return")
    renamed = green.replace(b"api", b"sales")
    saved(session, path, "19-rename", renamed, ["Alias"])
    undo(session, path, "19-rename", green)
    undo(session, path, "18-color", SOURCE)


def views(session, path):
    session.click(382, 239)  # Layout
    session.observe("20-layout", ["Elements per row"])
    replace_field(session, 518, 297, "2")
    session.key("Return")
    session.click(397, 365)
    compact = SOURCE + b'    UpdateLayoutConfig($c4ShapeInRow="2", $c4BoundaryInRow="2")\n'
    saved(session, path, "21-compact", compact, ["Outline"])
    undo(session, path, "21-compact", SOURCE)

    session.click(213, 236)  # View
    session.click(178, 384)  # Dynamic
    dynamic = SOURCE.replace(b"C4Container", b"C4Dynamic")
    saved(session, path, "22-dynamic", dynamic, ["Dynamic"])
    session.click(388, 580)
    session.observe("22-steps", ["Earlier", "Later"])
    session.click(937, 268)
    rows = dynamic.splitlines(keepends=True)
    rows[-3], rows[-2] = rows[-2], rows[-3]
    saved(session, path, "23-reorder", b"".join(rows), ["Later"])
    undo(session, path, "23-reorder", dynamic)
    undo(session, path, "22-dynamic", SOURCE)

    session.click(757, 239)  # Matrix
    session.click(616, 381)
    session.observe("24-matrix", ["Select an empty cell", "Relationship"])
    session.click(703, 239)
    session.click(385, 162)  # Hide preview
    session.click(652, 517)
    session.observe("25-wide", ["Alias", "Technology", "Description"])
    session.click(385, 162)
    session.click(1053, 205)  # Line 6
    session.observe("26-source", ["C4Container", "System_Boundary"])


def edits(session, path):
    rendered(session, "01-model", ["Customer orders", "Rendered", "Outline"],
             (67, 141, 213), minimum=950)
    join_and_move(session, path)
    boundaries(session, path)
    relationships(session, path)
    properties(session, path)
    views(session, path)
    assert path.read_bytes() == SOURCE


if __name__ == "__main__":
    raise SystemExit(run_example_acceptance(__doc__, "C4 model", SOURCE, edits, ["Customer orders"]))
