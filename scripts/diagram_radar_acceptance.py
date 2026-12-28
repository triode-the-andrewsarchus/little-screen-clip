#!/usr/bin/env python3
"""Exercise Mermaid radar point editing in the private Files desktop."""
from diagram_builder_acceptance import EXAMPLES
from diagram_mermaid_acceptance import replace_field, run_example_acceptance
from diagram_timing_acceptance import round_trip
from diagram_wireviz_wiring_acceptance import drag, held_drag, save_exact

CAMERAS = (EXAMPLES / "comparison.mermaid").read_bytes()
VISIBLE = ["Travel cameras", "Compact", "Score", "Table"]
IMAGE = (462, 370)
PORTABILITY = (683, 386)
BATTERY = (683, 595)


def scores(session, path):
    with held_drag(session, IMAGE, (462, 392)):
        session.key("Escape")
        session.observe("cancelled", ["Score", "Compact"], preserve_pointer=True)
    save_exact(session, path, CAMERAS, "Escape cancels a held radial edit")
    # A perpendicular component of the drag must leave the radial value alone.
    with held_drag(session, IMAGE, (495, 352)):
        session.observe("held", ["Score", "Release"], preserve_pointer=True)
        assert path.read_bytes() == CAMERAS
    moved = CAMERAS.replace(b"{7, 9, 6", b"{8, 9, 6")
    round_trip(session, path, "radial", moved, ["Score", "Compact"])

    session.click(*IMAGE)
    session.key("Down")
    session.key("Right")
    session.key("minus")
    changed = CAMERAS.replace(b"travel: 5", b"travel: 4.9")
    round_trip(session, path, "keyboard", changed, ["Score", "Portability"])

    # Double-click the second colored readout on the same axis. The name
    # selects the axis, but its scores select individual series.
    session.click(485, 298, delay=0.04)
    session.click(485, 298)
    for key in ("8", "period", "2", "5", "Return"):
        session.key(key)
    exact = CAMERAS.replace(b"image: 9", b"image: 8.25")
    round_trip(session, path, "exact", exact, ["Score", "Mirrorless"])


def dimensions(session, path):
    with held_drag(session, PORTABILITY, BATTERY):
        session.observe("swapping", ["Exchange Portability and Battery"], preserve_pointer=True)
    swapped = CAMERAS.replace(b'travel["Portability"], battery["Battery"]',
                              b'battery["Battery"], travel["Portability"]')
    swapped = swapped.replace(b"7, 9, 6, 7", b"7, 6, 9, 7")
    round_trip(session, path, "swapped", swapped, ["Score", "Portability"])

    session.click(*PORTABILITY)
    replace_field(session, 934, 288, "Weight")
    session.key("Return")
    renamed = CAMERAS.replace(b"Portability", b"Weight")
    round_trip(session, path, "renamed", renamed, ["Score", "Weight"])

    session.click(246, 202)  # + Axis
    replace_field(session, 280, 259, "Handling")
    session.key("Return")
    added = CAMERAS.replace(b'price["Value"]', b'price["Value"], axis1["Handling"]')
    added = added.replace(b"5, 8}", b"5, 8, 5}")
    added = added.replace(b"image: 9", b"image: 9, axis1: 5")
    round_trip(session, path, "axis", added, ["Handling", "Score"])

    session.click(325, 202)  # + Series
    replace_field(session, 333, 259, "Bridge")
    session.key("Return")
    other = b'    curve series1["Bridge"] {5, 5, 5, 5, 5, 5}\n'
    added = CAMERAS.replace(b"    }\n", b"    }\n" + other)
    round_trip(session, path, "series", added, ["Bridge", "Score"])

    session.click(*BATTERY)
    session.click(1154, 289)  # Remove this axis from every series
    removed = CAMERAS.replace(b', battery["Battery"]', b'')
    removed = removed.replace(b"7, 9, 6, 7", b"7, 9, 7").replace(b"battery: 8, ", b"")
    round_trip(session, path, "remove-axis", removed, ["Score", "Compact"])

    session.click(*IMAGE)
    session.click(1154, 373)  # Remove the entire Compact series
    row = next(line for line in CAMERAS.splitlines(keepends=True) if b"curve compact" in line)
    removed = CAMERAS.replace(row, b"")
    round_trip(session, path, "remove-series", removed, ["Score", "Mirrorless"])


def appearance(session, path):
    session.click(395, 203)  # Scale
    replace_field(session, 431, 295, "4")
    session.click(494, 295)  # Circle
    session.click(384, 332)  # Hide the legend in Rendered
    session.observe("scale", ["Chart scale", "Rings"])
    session.click(465, 365)
    changed = CAMERAS.replace(b"ticks 5", b"ticks 4").replace(b"polygon", b"circle")
    changed = changed.replace(b"showLegend true", b"showLegend false")
    round_trip(session, path, "circular", changed, ["Score", "Travel cameras"])


def comparison(session, path):
    session.observe("opened", VISIBLE, timeout_seconds=45)
    scores(session, path)
    dimensions(session, path)
    appearance(session, path)
    session.click(455, 203)  # Table
    session.observe("table", ["Battery", "Autofocus", "Score"])
    drag(session, (510, 435), (474, 435))
    edited = CAMERAS.replace(b"video: 9", b"video: 7")
    round_trip(session, path, "cell", edited, ["Video", "Score"])

    session.click(510, 435)
    session.key("Left")
    session.key("Up")
    session.key("minus")
    edited = CAMERAS.replace(b"6, 7, 5", b"6, 6.9, 5")
    round_trip(session, path, "cell-keys", edited, ["Autofocus", "Score"])


if __name__ == "__main__":
    raise SystemExit(run_example_acceptance(
        __doc__, "Product comparison", CAMERAS, comparison, VISIBLE,
    ))
