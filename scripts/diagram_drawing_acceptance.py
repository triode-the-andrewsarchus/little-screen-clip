#!/usr/bin/env python3
"""Exercise native whiteboard creation, guarded save and shared source undo."""
import json
from pathlib import Path

from PIL import Image

from diagram_wireviz_wiring_acceptance import held_drag, save_exact
from file_manager_acceptance import (
    application_arguments,
    media_fixture_directory,
    private,
    run_application_acceptance,
    wait_for,
)

SOURCE = (Path(__file__).resolve().parents[1] / "docs/examples/diagrams/drawing.excalidraw").read_text()


def open_drawing(session, root):
    path = root / "a-drawing.excalidraw"
    session.observe("01-folder", [path.name])
    x, y = session.word("01-folder", path.name)
    session.click(x + 20, y)
    session.key("Return")
    def ready():
        session.observe("02-canvas", ["Diagram", "Stroke", "Background"])
        # The toolbar is available while the diagram worker is still loading.
        # Use the two source fills as evidence of an actual fitted canvas.
        with Image.open(session.output / "02-canvas.png").convert("RGB") as image:
            return (image.getpixel((440, 302)) == (208, 235, 255)
                    and image.getpixel((989, 302)) == (211, 249, 216))
    wait_for(ready, "rectangle and ellipse fills in the native canvas")
    return path


def exercise(session, root):
    session.ocr_regions = [
        ("strip-title-apply.png", (110, 339, 197, 375)),
        ("strip-title-bindings.png", (107, 242, 321, 280)),
        ("strip-title-attach.png", (108, 206, 295, 237)),
    ]
    path = open_drawing(session, root)
    session.click(900, 490)
    session.key("r")
    # Private runner fixes the native client at 1280×800. This is within the
    # whiteboard below its controls and creates over existing paper if needed.
    private.run_checked(
        [str(session.pointer), "drag", "1280", "800", "900", "490", "1060", "620"],
        env=session.env,
    )
    session.key("s", "ctrl")
    original_count = len(json.loads(SOURCE)["elements"])
    wait_for(lambda: len(json.loads(path.read_text())["elements"]) == original_count + 1,
             "one complete drawing gesture reaches its guarded save")
    saved = json.loads(path.read_text())
    assert saved["elements"][-1]["type"] == "rectangle"
    assert saved["files"] == json.loads(SOURCE)["files"]
    session.observe("03-created", ["Stroke", "Undo"])
    session.key("z", "ctrl")
    session.key("s", "ctrl")
    wait_for(lambda: path.read_text() == SOURCE, "canvas undo restores and saves exact source bytes")
    session.observe("04-undone", ["Stroke", "Redo"])
    connectors(session, path)


def saved_edit(session, path, shot):
    session.key("s", "ctrl")
    wait_for(lambda: path.read_text() != SOURCE, f"{shot} reaches guarded Save")
    saved = json.loads(path.read_bytes())
    original = json.loads(SOURCE)
    assert saved["files"] == original["files"]
    session.observe(shot, ["Stroke", "Undo"])
    session.key("z", "ctrl")
    save_exact(session, path, SOURCE.encode(), f"{shot} undoes to the exact original")
    session.observe(shot + "-undone", ["Stroke", "Redo"])
    return {item["id"]: item for item in saved["elements"]}


def connectors(session, path):
    original = {item["id"]: item for item in json.loads(SOURCE)["elements"]}
    session.click(540, 345)  # label, in the fitted rectangle
    session.observe("05-shape", ["1 selected", "Apply text"])
    session.click(761, 344)  # straight line midpoint
    session.observe("06-arrow", ["Detach start", "Detach end"])
    with held_drag(session, (761, 344), (767, 465)):
        session.observe("07-bend-preview", [], preserve_pointer=True)
        assert path.read_text() == SOURCE
    bend = saved_edit(session, path, "08-bend")
    assert len(bend["connection"]["points"]) == 3
    for key in ("startBinding", "endBinding"):
        assert bend["connection"][key] == original["connection"][key]
    session.click(761, 344)
    session.observe("09-end", ["Detach end"])
    with held_drag(session, (852, 344), (750, 465)):
        session.observe("10-release-preview", [], preserve_pointer=True)
    free = saved_edit(session, path, "11-release")
    assert free["connection"]["endBinding"] is None
    assert free["capture"] == original["capture"]
    assert free["explore"]["boundElements"] == [{"id": "explore-label", "type": "text"}]
    session.click(705, 258)
    session.key("a")
    with held_drag(session, (541, 354), (985, 342)):
        session.observe("12-attach-preview", ["Attach to shapes"], preserve_pointer=True)
    added = saved_edit(session, path, "13-attach")
    assert added["connection"] == original["connection"]
    new_id, = set(added) - set(original)
    arrow = added[new_id]
    assert arrow["type"] == "arrow"
    assert len(arrow["points"]) == 3 and abs(arrow["points"][1][1]) > 5
    for name, key in (("capture", "startBinding"), ("explore", "endBinding")):
        assert arrow[key]["elementId"] == name
        assert added[name]["boundElements"] == [
            *original[name]["boundElements"], {"id": new_id, "type": "arrow"}]


def run_scenario(exercise, scope):
    args = application_arguments(__doc__, Path("target/debug/clip-file-manager"))
    output, root = media_fixture_directory(args)
    (root / "a-drawing.excalidraw").write_text(SOURCE)
    return run_application_acceptance(args, output, root, exercise, scope)


if __name__ == "__main__":
    raise SystemExit(run_scenario(exercise, "native whiteboard canvas"))
