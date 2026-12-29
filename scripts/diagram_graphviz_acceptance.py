#!/usr/bin/env python3
"""Exercise the native DOT artwork and port editor in private 1280×800 Files."""
from pathlib import Path

from diagram_builder_acceptance import EXAMPLES
from diagram_history_acceptance import saved
from diagram_mermaid_acceptance import replace_field
from diagram_schema_acceptance import rendered
from diagram_wireviz_wiring_acceptance import drag, held_drag, save_exact
from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance,
)

FIXTURE = EXAMPLES / "delivery.gv"
SOURCE = FIXTURE.read_bytes()
EMPTY = b"digraph G {\n}\n"
BASKET, REVIEW = (184, 548), (505, 575)
ORDERS_EDGE = (451, 535)
PAID_END, PACK_END, ORDERS = (444, 538), (465, 532), (390, 548)
SWITCHED = SOURCE.replace(b"orders:ok", b"orders:hold")
HOLD_FIELD, PACK = (310, 630), (578, 448)


def native(session, shot):
    # Require the authored blue fill on the canvas. OCR alone can match the outline.
    rendered(session, shot, ["Graphviz", "Outline"], (217, 240, 255), minimum=1600)


def checked(session, path, name, expected, *words):
    saved(session, path, name, expected, words, marker="Graphviz")
    session.key("z", "ctrl")
    save_exact(session, path, SOURCE, f"one Undo preserves every byte before {name}")
    session.observe(name + "-undo", ["Graphviz", "Outline"])


def append(line):
    return SOURCE[:-2] + b"    " + line + b";\n}\n"


def connections(session, path):
    with held_drag(session, BASKET, REVIEW):
        session.observe("02-drag", ["Graphviz"], preserve_pointer=True)
        session.key("Escape")
    assert path.read_bytes() == SOURCE
    drag(session, BASKET, REVIEW)
    checked(session, path, "03-linked", append(b"basket -> review"), "Connection")

    session.click(227, 549)
    session.observe("04-chain", ["Split chain"])
    session.click(988, 268)
    checked(session, path, "05-split",
            SOURCE.replace(b"charge -> orders", b"charge; charge -> orders"), "Connection", "Stroke")

    # Select the curved green wire, then set the head compass to North.
    session.click(*ORDERS_EDGE)
    session.observe("06-endpoints", ["Connection", "Orders", "Pack"])
    session.click(1016, 299)
    session.observe("07-compass", ["North"])
    session.click(1018, 375)
    checked(session, path, "08-routed", SOURCE.replace(b"orders:ok -> pack", b"orders:ok -> pack:n"),
            "Connection", "North")


def retarget(session, path):
    session.click(*ORDERS_EDGE)
    session.observe("grips", ["Reverse", "Stroke"])
    with held_drag(session, PACK_END, REVIEW):
        session.observe("grip-target", ["destination"], preserve_pointer=True)
        session.key("Escape")
    drag(session, PACK_END, REVIEW)
    checked(session, path, "new-target",
            SOURCE.replace(b"orders:ok -> pack", b"orders:ok -> review"), "Review")

    # An incompatible port requires an explicit choice before any source edit.
    session.click(*ORDERS_EDGE)
    session.observe("original-link", ["Reverse", "Orders"])
    drag(session, PAID_END, BASKET)
    session.observe("missing-port", ["No port named", "Whole node"])
    session.key("Escape")
    session.observe("cancelled-port", ["Reverse", "Orders"])
    drag(session, PAID_END, ORDERS)
    session.observe("choose-field", ["Whole node", "Hold"])
    session.click(440, 678)
    checked(session, path, "switched", SWITCHED, "Connection", "Hold")

    session.click(*ORDERS_EDGE)
    session.observe("outbound", ["Reverse"])
    session.click(972, 435)
    checked(session, path, "reversed", SOURCE.replace(b"orders:ok -> pack", b"pack -> orders:ok"),
            "Connection", "Orders", "Pack")


def routes(session, path):
    session.click(704, 238)
    session.observe("routes", ["Straight", "Polyline", "Orthogonal"])
    session.click(954, 290)
    checked(session, path, "orthogonal", append(b"splines=ortho"), "Orthogonal")

    session.click(*BASKET)
    session.observe("basket", ["Group", "Appearance"])
    session.click(865, 366)
    session.observe("symbol-grid", ["Decision", "Storage", "Triangle"])
    session.click(966, 412)
    checked(session, path, "decision",
            SOURCE.replace(b'label="Basket"', b'label="Basket", shape="diamond"'), "Decision")


def membership(session, path):
    session.click(465, 201)
    session.observe("09-assign", ["Drag a node"])
    drag(session, REVIEW, (692, 428))
    line = next(item for item in SOURCE.splitlines(keepends=True) if item.startswith(b"    review ["))
    end = b'        route -> post [label="no"];\n'
    expected = SOURCE.replace(line, b"").replace(end, end + b"    " + line)
    checked(session, path, "10-moved", expected, "Group")
    session.click(465, 201)

    session.click(294, 506)
    session.observe("11-cluster", ["Cluster", "Add inside"])
    replace_field(session, 246, 237, "Tracking")
    session.click(448, 239)
    end = b"        basket -> charge -> orders;\n"
    checked(session, path, "12-inside",
            SOURCE.replace(end, end + b'        tracking [label="Tracking"];\n'), "Tracking")


def fields(session, path):
    session.click(*ORDERS_EDGE)
    session.observe("paid", ["Reverse"])
    session.click(198, 203)
    session.observe("ports-grips", ["Rendered", "Orders", "Connection"])
    drag(session, (411, 615), HOLD_FIELD)
    checked(session, path, "ports-switched", SWITCHED, "Hold")
    session.observe("13-ports", ["Rendered", "Outline"])
    session.click(*HOLD_FIELD)
    session.observe("14-field", ["Fields and ports", "Hold"])
    replace_field(session, 934, 236, "Check")
    session.key("Return")
    checked(session, path, "15-caption", SOURCE.replace(b"<hold> Hold", b"<hold> Check"), "Check")
    drag(session, HOLD_FIELD, PACK)
    checked(session, path, "16-port-link", append(b"orders:hold -> pack"), "Connection")

    session.click(133, 204)
    native(session, "17-artwork")
    session.click(*ORDERS_EDGE)
    session.click(352, 162)
    session.observe("18-wide", ["Connection", "Orders", "Stroke"])


def author(session, path):
    session.observe("01-blank", ["Graphviz", "Outline"])
    replace_field(session, 249, 238, "North")
    session.click(537, 238)
    cluster = (b"digraph G {\n    subgraph cluster_north {\n"
               b'        label="North";\n        style=rounded;\n    }\n}\n')
    saved(session, path, "02-cluster", cluster, ["North", "Add inside"], marker="Graphviz")
    replace_field(session, 249, 238, "Hub")
    session.click(445, 239)
    hub = cluster.replace(b"    }\n", b'        hub [label="Hub"];\n    }\n')
    saved(session, path, "03-first", hub, ["Hub"], marker="Graphviz")
    session.click(137, 240)
    session.observe("04-shapes", ["Decision", "Record", "Storage"])
    session.click(231, 288)
    replace_field(session, 249, 238, "Review")
    session.click(439, 239)
    record = b'        review [shape=Mrecord, label="{Review|{<in> In|<out> Out}}"];\n'
    pair = hub.replace(b"    }\n}\n", record + b'    }\n    hub -> review;\n}\n')
    saved(session, path, "04-after", pair, ["Review"], marker="Graphviz")
    session.key("z", "ctrl")
    save_exact(session, path, hub, "one Undo removes the new node and its link")


def exercise(session, root):
    path = root / FIXTURE.name
    session.observe("folder", [])
    session.click(434, 269)
    session.key("Home")
    session.key("Return")
    if path.read_bytes() == EMPTY:
        author(session, path)
        return
    native(session, "01-delivery")
    connections(session, path)
    retarget(session, path)
    routes(session, path)
    membership(session, path)
    fields(session, path)


def main():
    args = application_arguments(
        __doc__, Path("target/debug/clip-file-manager"),
        lambda p: p.add_argument("--blank", action="store_true", help="Start with an empty digraph"))
    out, root = media_fixture_directory(args)
    (root / FIXTURE.name).write_bytes(EMPTY if args.blank else SOURCE)
    return run_application_acceptance(args, out, root, exercise, "Graphviz DOT editor")


if __name__ == "__main__":
    raise SystemExit(main())
