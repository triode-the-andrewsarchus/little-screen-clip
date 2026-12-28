#!/usr/bin/env python3
"""Manipulate a rendered TikZ figure on an isolated Files desktop."""
from diagram_builder_acceptance import run_editor_cases, write_text
from diagram_timing_acceptance import round_trip
from diagram_wireviz_wiring_acceptance import held_drag, save_exact


def reconnect(session, path):
    source = path.read_bytes()
    session.click(469, 458)
    session.observe("01-grips", ["Connection", "Bend"])
    with held_drag(session, (231, 400), (468, 389)):
        session.observe("02-target", ["Connection"], preserve_pointer=True)
        session.key("Escape")
    save_exact(session, path, source, "Escape cancels the proposed attachment")
    session.click(469, 458)
    session.observe("03-unchanged", ["Connection", "Bend"])
    with held_drag(session, (231, 400), (468, 389)):
        session.observe("04-anchor", ["Connection"], preserve_pointer=True)
        assert path.read_bytes() == source
    round_trip(session, path, "05-reconnected",
               source.replace(b"(source.south)", b"(layout.south)"),
               ["Connection", "Bend"], ["Matrix", "Curve"])


def compass(session, path):
    source = path.read_bytes()
    session.click(469, 458)
    session.observe("01-grips", ["Connection", "Bend"])
    session.click(1060, 272)
    session.observe("02-compass", ["Connection", "Auto"])
    # Pick the last cell to guard against a clipped bottom row.
    session.click(1085, 429)
    round_trip(session, path, "03-corner",
               source.replace(b"(preview.south)", b"(preview.south east)"),
               ["Connection", "Bend"], ["Matrix", "Curve"])


def radii(session, path):
    source = path.read_bytes()
    session.click(452, 466)
    session.observe("01-ellipse", ["X radius", "Y radius"])
    session.click(345, 206)
    with held_drag(session, (466, 417), (466, 385)):
        session.observe("02-resizing", ["Y radius"], preserve_pointer=True)
        assert path.read_bytes() == source
    round_trip(session, path, "03-resized", source.replace(b"y radius=6mm", b"y radius=10mm"),
               ["Y radius"], ["Matrix", "Curve"])


def numeric(session, path):
    source = path.read_bytes()
    session.click(215, 465)
    session.observe("01-circle", ["Position", "Radius"])
    session.click(935, 431)
    session.key("a", "ctrl")
    write_text(session, "1")
    session.key("Return")
    session.observe("02-cm", ["Radius", "1.00"])
    session.click(881, 468)
    round_trip(session, path, "03-mm", source.replace(b"circle (8mm)", b"circle (10mm)"),
               ["Radius"], ["Matrix", "Curve"])


CASES = {
    "anchors": ("native-tikz.tikz", reconnect),
    "compass": ("native-tikz.tikz", compass),
    "radii": ("gauges.tikz", radii),
    "numeric": ("gauges.tikz", numeric),
}


if __name__ == "__main__":
    raise SystemExit(run_editor_cases(
        __doc__, "TikZ ·", CASES, ["Matrix", "Curve", "Drag to move"],
        shot="00-figure", return_to_folder=False))
