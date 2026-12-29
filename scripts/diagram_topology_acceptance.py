#!/usr/bin/env python3
"""Exercise Mermaid service topology in the private 1280×800 Files harness."""
from pathlib import Path

from diagram_builder_acceptance import EXAMPLES
from diagram_history_acceptance import saved
from diagram_mermaid_acceptance import replace_field, start_example
from diagram_schema_acceptance import rendered
from diagram_wireviz_wiring_acceptance import drag, held_drag, save_exact
from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance,
)
import ui_acceptance_capture as private

FIXTURE = EXAMPLES / "services.mermaid"
SOURCE = FIXTURE.read_bytes()
EMPTY = b"architecture-beta\n"
STORAGE_BOTTOM = (688, 457)
ORDERS_TOP = (688, 534)
ORDERS_LEFT = (627, 586)
SQL = (576, 585)
API = (462, 586)


def undo(session, path, name, expected=SOURCE):
    session.key("z", "ctrl")
    save_exact(session, path, expected, f"one Undo restores every byte before {name}")
    session.observe(name + "-undone", ["Rendered"])


def connections(session, path):
    with held_drag(session, STORAGE_BOTTOM, ORDERS_TOP):
        session.observe("02-snap", ["Escape cancels"], preserve_pointer=True)
        session.key("Escape")
        session.observe("03-cancel", ["Drag between ports"], preserve_pointer=True)
    drag(session, STORAGE_BOTTOM, ORDERS_LEFT)
    session.observe("03-occupied", ["port is occupied"])
    session.key("s", "ctrl")
    assert path.read_bytes() == SOURCE, "occupied sockets must leave the file unchanged"
    drag(session, STORAGE_BOTTOM, ORDERS_TOP)
    added = SOURCE + b"    files:B --> T:db\n"
    saved(session, path, "04-join", added, ["Connection"])
    undo(session, path, "04-join")

    # The pinned renderer overlays these two service icons, even with distinct
    # sockets. The independent working canvas must leave both cards accessible.
    drag(session, ORDERS_LEFT, ORDERS_TOP)
    crowded = SOURCE.replace(b"L:db", b"T:db")
    saved(session, path, "05-overlap", crowded, ["overlap in Rendered"])
    session.click(402, 753)  # Try db:L
    saved(session, path, "06-separated", SOURCE, ["Drag between ports"])
    undo(session, path, "06-separated", crowded)
    undo(session, path, "05-overlap")

    session.click(*SQL)
    session.observe("07-endpoints", ["Arrows", "Connection"])
    session.click(1055, 384)  # Split the connection
    legs = (b"    junction hub in cluster\n"
            b"    api:R <-[SQL]- L:hub\n"
            b"    hub:R --> L:db")
    split = SOURCE.replace(b"    api:R <-[SQL]-> L:db", legs)
    saved(session, path, "08-junction", split, ["Junction"])
    undo(session, path, "08-junction")

    session.click(*SQL)
    session.click(941, 313)   # Forward
    replace_field(session, 931, 349, "Query")
    session.key("Return")
    marked = SOURCE.replace(b"<-[SQL]->", b"-[Query]->")
    saved(session, path, "09-arrows", marked, ["Query"])
    undo(session, path, "09-arrows")


def containment(session, path):
    session.click(333, 586)  # HTTPS
    session.click(843, 312)  # Stop at the Private cloud boundary
    session.click(856, 418)  # Apply
    saved(session, path, "10-boundary", SOURCE.replace(b"L:api", b"L:api{group}"), ["boundary"])
    undo(session, path, "10-boundary")

    drag(session, (209, 586), (511, 371))
    moved = SOURCE.replace(b"[Shop]", b"[Shop] in cluster")
    saved(session, path, "10-member", moved, ["Private cloud"])
    undo(session, path, "10-member")

    session.click(*API)
    session.click(489, 203)  # New subgroup in the selected service's group
    group = SOURCE.replace(b"\n\n", b"\n    group zone(cloud)[Group] in cluster\n\n")
    saved(session, path, "11-subgroup", group, ["Group"])
    session.click(286, 203)  # Server
    child = group.replace(b"\n\n", b"\n    service server(server)[Server] in zone\n\n")
    saved(session, path, "12-child", child, ["Server"])
    undo(session, path, "12-child", group)
    undo(session, path, "11-subgroup")


def details(session, path):
    session.click(*API, delay=0.04)
    session.click(*API)
    private.run_checked(["wtype", "-d", "26", "Checkout", "-s", "180"], env=session.env)
    session.key("Return")
    saved(session, path, "13-caption", SOURCE.replace(b"Order API", b"Checkout"), ["Checkout"])
    undo(session, path, "13-caption")

    session.click(*API)
    session.click(1052, 270)  # Cloud
    replace_field(session, 933, 303, "checkout")
    session.key("Return")
    changed = SOURCE.replace(b"api", b"checkout").replace(b"(server)", b"(cloud)")
    saved(session, path, "14-rename", changed, ["checkout"])
    undo(session, path, "14-rename")

    session.click(*API)
    session.click(1147, 270)  # Aa
    replace_field(session, 933, 303, "ORD")
    session.key("Return")
    saved(session, path, "14-badge", SOURCE.replace(b"(server)", b' "ORD"'), ["Badge"])
    undo(session, path, "14-badge")

    session.click(*API)
    session.click(386, 162)
    session.observe("15-wide", ["Private cloud", "Drag between ports"])
    session.click(386, 162)
    session.click(938, 203)  # Line 5
    session.observe("16-source", ["architecture-beta", "service"])


def author(session, path):
    session.observe("01-empty", ["Add your first service"], timeout_seconds=45)
    session.click(416, 203)
    zone = EMPTY + b"    group zone(cloud)[Group]\n"
    saved(session, path, "02-zone", zone, ["Group"])
    session.click(254, 203)  # Database
    database = zone + b"    service database(database)[Database] in zone\n"
    saved(session, path, "03-database", database, ["Database"])
    session.click(373, 504)  # arm left socket
    session.observe("04-armed", ["Choose another port"])
    session.click(219, 203)  # add and connect a server in one edit
    built = (database + b"    service server(server)[Server] in zone\n"
             b"    database:L --> R:server\n")
    saved(session, path, "05-pair", built, ["Server"])
    undo(session, path, "05-pair", database)
    undo(session, path, "03-database", zone)
    undo(session, path, "02-zone", EMPTY)

    session.click(427, 405, delay=0.04)
    session.click(427, 405)
    saved(session, path, "06-double-click", EMPTY + b"    service server(server)[Server]\n", ["Server"])
    undo(session, path, "06-double-click", EMPTY)


def exercise(session, root):
    path = root / FIXTURE.name
    session.observe("00-folder", [])
    session.click(434, 269)
    session.key("Home")
    session.key("Return")
    initial = path.read_bytes()
    if initial == EMPTY:
        author(session, path)
        return
    if not initial:
        start_example(session, "01-picker", "Service topology")
        saved(session, path, "01-chosen", SOURCE, ["Order processing"])
    # Wait for the blue service icons in the worker output as well as the editor.
    rendered(session, "01-topology", ["Rendered", "Private cloud", "Order processing"],
             (8, 126, 191), minimum=2000)
    if not initial:
        session.key("z", "ctrl")
        save_exact(session, path, initial, "one Undo returns to a zero-byte file")
        session.observe("02-picker", ["New Mermaid"])
        return
    connections(session, path)
    containment(session, path)
    details(session, path)


def main():
    def variants(parser):
        choices = parser.add_mutually_exclusive_group()
        choices.add_argument("--blank", dest="initial", action="store_const", const=EMPTY,
                             help="Build from the header only")
        choices.add_argument("--starter", dest="initial", action="store_const", const=b"",
                             help="Choose Service topology from an empty file")
        parser.set_defaults(initial=SOURCE)

    args = application_arguments(__doc__, Path("target/debug/clip-file-manager"), variants)
    out, root = media_fixture_directory(args)
    (root / FIXTURE.name).write_bytes(args.initial)
    return run_application_acceptance(args, out, root, exercise, "Mermaid service topology")


if __name__ == "__main__":
    raise SystemExit(main())
