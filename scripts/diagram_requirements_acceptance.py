#!/usr/bin/env python3
"""Trace, edit and verify the breaker example in a private Files session.

Run once per appearance with a separate output directory. All coordinates use
the initial fit on the 1280 by 800 private desktop. Only the scratch copy is
saved. Each accepted edit must round-trip through the guarded text session.
"""
from pathlib import Path

from PIL import Image

from diagram_builder_acceptance import EXAMPLES
from diagram_history_acceptance import saved
from diagram_wireviz_wiring_acceptance import held_drag, save_exact
from file_manager_acceptance import (
    application_arguments,
    media_fixture_directory,
    private,
    run_application_acceptance,
    wait_for,
)


FIXTURE = EXAMPLES / "requirements.mermaid"
SOURCE = FIXTURE.read_bytes()
BENCH = (260, 520)
RESET = (627, 321)
MAP, COVERAGE, MATRIX = (119, 198), (187, 198), (258, 198)


def native_tile(path):
    with Image.open(path) as screen:
        return screen.crop((842, 526, 1174, 754)).convert("RGB")


def ready(session, name):
    """After Undo, wait out stale thumbnails and compare actual native pixels."""
    original = None if name == "map" else native_tile(session.output / "map.png")

    def requirements_rendered():
        session.observe(name, ["Rendered", "Mermaid"])
        image = native_tile(session.output / f"{name}.png")
        if original is not None:
            return image.tobytes() == original.tobytes()
        colors = image.getcolors(image.width * image.height)
        ink = sum(n for n, rgb in colors if max(rgb) < 120)
        edges = sum(n for n, rgb in colors if max(rgb) - min(rgb) > 60)
        return ink > 300 and edges > 1500

    wait_for(requirements_rendered, f"{name} rendered requirements", timeout_seconds=35)


def edited(session, path, name, expected, *text):
    saved(session, path, name, expected, text)
    session.key("z", "ctrl")
    save_exact(session, path, SOURCE, f"one Undo restores every byte after {name}")
    ready(session, name + "-undo")


def enter(session, text, submit=True):
    private.run_checked(["wtype", "-d", "25", text, "-s", "250"], env=session.env)
    if submit:
        session.key("Return")


def trace(session, path):
    session.click(*BENCH)
    session.key("Right")
    session.observe("trace", ["verifies", "Reverse"])
    session.key("Right")
    session.observe("target", ["Functional Requirement", "High"])
    session.key("Return")
    session.observe("edit", ["Edit requirement", "Cancel"])
    enter(session, "Trip lock")
    edited(session, path, "renamed", SOURCE.replace(b"Overload trip", b"Trip lock"), "Trip lock")

    session.click(*RESET, delay=0.04)
    session.click(*RESET)
    session.observe("details", ["Edit requirement", "Cancel"])
    session.click(477, 491)  # Risk, High
    session.click(344, 528)  # Method, Test
    session.click(295, 564)
    changed = SOURCE.replace(b"risk: medium", b"risk: High").replace(
        b"verifyMethod: analysis", b"verifyMethod: Test")
    edited(session, path, "reclassified", changed, "High")


def create(session, path):
    session.click(350, 197)
    session.observe("new-requirement", ["New requirement", "Cancel"])
    enter(session, "Thermal lock", submit=False)
    session.click(384, 316)  # Functional
    session.click(430, 431)
    enter(session, "Open under heat", submit=False)
    session.click(407, 492)  # Medium
    session.click(473, 527)  # Inspection
    session.observe("filled", ["Design Constraint", "General"])
    session.key("Return", "ctrl")
    expected = SOURCE + (
        b'    functionalRequirement "Thermal lock" {\n'
        b'        id: REQ-01\n'
        b'        text: "Open under heat"\n'
        b'        risk: Medium\n'
        b'        verifyMethod: Inspection\n'
        b'    }\n'
    )
    edited(session, path, "created", expected, "Thermal lock")


def connect(session, path):
    with held_drag(session, BENCH, RESET):
        session.observe("dragging", [], preserve_pointer=True)
    session.observe("relationship", ["New relationship", "verifies", "Cancel"])
    session.click(360, 374)  # Traces
    session.key("Return")
    edited(session, path, "connected",
           SOURCE + b'    "Load bench" - traces -> "Reset delay"\n', "traces")

    session.click(*BENCH)
    session.key("Delete")
    session.observe("confirm", ["Remove", "Cancel"])
    session.key("Escape")
    ready(session, "dismissed")
    assert path.read_bytes() == SOURCE
    session.click(1075, 204)  # Inspector trash action
    session.observe("remove", ["Remove", "Cancel"])
    session.click(371, 301)
    start = SOURCE.index(b'    element "Load bench"')
    end = SOURCE.index(b'\n\n', start) + 1
    removed = (SOURCE[:start] + SOURCE[end:]).replace(
        b'    "Load bench" - verifies -> "Overload trip"\n', b'')
    edited(session, path, "deleted", removed, "Breaker")


def coverage(session, path):
    session.click(*COVERAGE)
    session.observe("coverage", ["Verification linked", "Design linked", "Reset delay"])
    session.click(205, 298)  # No verification
    session.observe("missing", ["Reset delay", "High risk"])
    session.click(549, 380)
    session.observe("suggested", ["New relationship", "Load bench", "Reset delay"])
    session.click(375, 466)  # Use a new element
    session.observe("evidence", ["New element", "Reset delay"])
    enter(session, "Reset bench")
    expected = SOURCE + (
        b'    element "Reset bench" {\n'
        b'        type: Test\n'
        b'    }\n'
        b'    "Reset bench" - verifies -> "Reset delay"\n'
    )
    edited(session, path, "verified", expected, "Reset bench")


def matrix(session, path):
    session.click(*MATRIX)
    session.observe("matrix", ["From row", "Load bench"])
    session.click(351, 425)  # Load bench → Overload trip
    session.observe("matrix-trace", ["verifies", "Reverse"])
    session.key("Right")
    session.key("Return")
    session.observe("matrix-link", ["New relationship", "Reset delay"])
    session.key("Return")
    edited(session, path, "matrix-added",
           SOURCE + b'    "Load bench" - verifies -> "Reset delay"\n', "verifies")


def exercise(session, root):
    session.ocr_regions = [
        ("requirement-dialog-ocr.png", (258, 233, 661, 589)),
        ("requirement-inspector-ocr.png", (834, 184, 1180, 474)),
    ]
    path = root / FIXTURE.name
    session.observe("folder", [])
    session.click(434, 269)
    session.key("Home")
    session.key("Return")
    ready(session, "map")
    trace(session, path)
    create(session, path)
    connect(session, path)
    coverage(session, path)
    matrix(session, path)
    session.click(*MAP)
    session.observe("return-map", ["Drag between cards", "Overload trip"])
    session.click(611, 579)
    session.observe("selected-field", ["Line 5", "Functional Requirement"])
    session.click(861, 204)
    session.observe("source", ["docRef", "verifyMethod"])
    # The fifth line's value should be selected, excluding its key and neighbors.
    with Image.open(session.output / "source.png") as screen:
        image = screen.convert("RGB")
        for bounds, selected in [
            ((220, 248, 386, 260), True),  # "Cut power above 12 A"
            ((165, 248, 210, 260), False),  # text:
            ((220, 232, 386, 244), False),  # ID
            ((220, 264, 386, 276), False),  # risk
        ]:
            area = image.crop(bounds)
            colors = area.getcolors(area.width * area.height)
            highlight = sum(n for n, (r, _, b) in colors if b - r > 55)
            assert (highlight > area.width * area.height / 2) == selected, bounds


def main():
    args = application_arguments(__doc__, Path("target/debug/clip-file-manager"))
    output, root = media_fixture_directory(args)
    (root / FIXTURE.name).write_bytes(SOURCE)
    return run_application_acceptance(args, output, root, exercise, "Mermaid requirements")


if __name__ == "__main__":
    raise SystemExit(main())
