#!/usr/bin/env python3
"""Exercise native whiteboard creation, guarded save and shared source undo."""
import json
from pathlib import Path

from PIL import Image

from diagram_wireviz_wiring_acceptance import drag, held_drag, save_exact
from file_manager_acceptance import (
    application_arguments,
    media_fixture_directory,
    private,
    run_application_acceptance,
    wait_for,
    write_text,
)

SOURCE = (Path(__file__).resolve().parents[1] / "docs/examples/diagrams/drawing.excalidraw").read_text()


def open_drawing(session, root, name="a-drawing.excalidraw", prefix=""):
    path = root / name
    session.observe(prefix + "01-folder", [path.name])
    x, y = session.word(prefix + "01-folder", path.name)
    session.click(x + 20, y)
    session.key("Return")
    def ready():
        session.observe(prefix + "02-canvas", ["Diagram", "Stroke", "Background"])
        # The toolbar is available while the diagram worker is still loading.
        # Use the two source fills as evidence of an actual fitted canvas.
        with Image.open(session.output / (prefix + "02-canvas.png")).convert("RGB") as image:
            return (image.getpixel((440, 302)) == (208, 235, 255)
                    and image.getpixel((989, 302)) == (211, 249, 216))
    wait_for(ready, "rectangle and ellipse fills in the native canvas")
    return path


def exercise(session, root):
    session.ocr_regions = [
        ("strip-title-preview.png", (1091, 203, 1179, 233)),
        ("strip-title-face.png", (115, 468, 194, 496)),
        ("strip-title-shape-apply.png", (110, 355, 197, 391)),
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
    objects(session, path)
    typography(session, path)
    wrapping(session, path)
    session.click(1120, 71)
    pinned_connections(session, open_drawing(session, root, "b-fixed.excalidraw", "fixed-"))


def saved_edit(session, path, shot, panel="Stroke", source=SOURCE):
    session.key("s", "ctrl")
    wait_for(lambda: path.read_text() != source, f"{shot} reaches guarded Save")
    saved = json.loads(path.read_bytes())
    original = json.loads(source)
    assert saved["files"] == original["files"]
    session.observe(shot, [panel, "Undo"])
    session.key("z", "ctrl")
    save_exact(session, path, source.encode(), f"{shot} undoes to the exact original")
    session.observe(shot + "-undone", [panel, "Redo"])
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


def objects(session, path):
    original = {item["id"]: item for item in json.loads(SOURCE)["elements"]}
    session.click(540, 345)
    session.key("Right", "shift")
    nudged = saved_edit(session, path, "14-nudge")
    assert nudged["capture"]["x"] == original["capture"]["x"] + 10
    assert nudged["capture-label"]["x"] == original["capture-label"]["x"] + 10
    assert nudged["explore"] == original["explore"]
    drag(session, (365, 216), (1160, 448))
    session.observe("15-marquee", ["3 selected", "Group"])
    session.key("g", "ctrl")
    session.observe("16-group", ["Ungroup", "Undo"])
    session.key("s", "ctrl")
    wait_for(lambda: path.read_text() != SOURCE, "group reaches guarded Save")
    grouped = path.read_bytes()
    members = json.loads(grouped)["elements"][:5]
    group, = members[0]["groupIds"]
    assert all(item["groupIds"] == [group] for item in members)
    session.key("d", "ctrl")
    session.key("s", "ctrl")
    wait_for(lambda: len(json.loads(path.read_bytes())["elements"]) == len(original) + 5,
             "duplicated group includes both labels and arrow")
    copy = path.read_bytes()
    left, right, arrow, label, _ = json.loads(copy)["elements"][-5:]
    assert left["groupIds"] == right["groupIds"] != [group]
    assert label["containerId"] == left["id"]
    assert arrow["startBinding"]["elementId"] == left["id"]
    assert arrow["endBinding"]["elementId"] == right["id"]
    session.observe("17-copy", ["3 selected", "Ungroup"])
    private.run_checked(["wtype", "-M", "ctrl", "-M", "shift", "-k", "g",
                         "-m", "shift", "-m", "ctrl"], env=session.env)
    session.observe("18-split", ["3 selected", "Arrange"])
    session.key("s", "ctrl")
    wait_for(lambda: path.read_bytes() != copy, "split selection reaches guarded Save")
    split = json.loads(path.read_bytes())["elements"]
    assert split[:len(original)] == json.loads(grouped)["elements"]
    assert all(not item["groupIds"] for item in split[-5:])
    for prior in (copy, grouped, SOURCE.encode()):
        session.key("z", "ctrl")
        save_exact(session, path, prior, "object command undoes exactly")
    session.click(371, 748)
    session.observe("19-layers", ["Properties", "Drag to reorder"])
    with held_drag(session, (203, 539), (203, 342)):
        session.observe("20-insertion", ["Properties"], preserve_pointer=True)
        assert path.read_text() == SOURCE
    moved = saved_edit(session, path, "21-order", "Properties")
    assert list(moved)[-2:] == ["capture", "capture-label"]
    assert moved["connection"] == original["connection"]


def typography(session, path):
    session.click(371, 748)  # close Layers
    session.observe("21-inspector", ["Stroke", "Background"])
    session.click(540, 345, delay=0.04)
    session.click(540, 345)
    session.observe("22-text", ["Apply text", "Cancel"])
    write_text(session, "Ready")
    session.click(221, 411)
    session.observe("23-fonts", ["Nunito"])
    session.click(153, 483)
    session.click(165, 446)
    session.click(192, 483)
    session.click(191, 519)
    session.observe("24-placed", ["Ready", "Apply text"])
    session.click(155, 373)
    labelled = saved_edit(session, path, "25-typography")
    text = labelled["capture-label"]
    assert text["fontFamily"] == 6 and text["fontSize"] == 20
    assert text["textAlign"] == "center" and text["verticalAlign"] == "middle"
    assert abs(text["x"] + text["width"] / 2 - 90) < 0.01
    assert abs(text["y"] + text["height"] / 2 - 95) < 0.01
    assert text["text"] == "Ready"
    session.click(761, 339, delay=0.04)
    session.click(761, 339)
    arrow_caption(session, path)


def pinned_connections(session, path):
    source = path.read_text()
    left, right, arrow = json.loads(source)["elements"][:3]
    session.click(761, 344)
    session.observe("fixed-selected", ["Detach start", "Detach end"])
    drag(session, (852, 344), (750, 465))
    session.observe("fixed-retained", ["Detach end"])
    session.click(255, 267)
    saved = saved_edit(session, path, "fixed-released", "Detach start", source)
    assert saved["capture"] == left
    assert saved["connection"]["endBinding"] is None
    for key in ("startBinding", "points", "x", "y"):
        assert saved["connection"][key] == arrow[key]
    assert saved["explore"]["boundElements"] == [
        b for b in right["boundElements"] if b["id"] != "connection"]
    session.click(154, 296)  # Add label on the restored arrow.
    arrow_caption(session, path, source, "fixed-", "pinned")


def arrow_caption(session, path, source=SOURCE, prefix="", hint="Drag the label"):
    session.observe(prefix + "26-arrow-input", ["Apply text"])
    write_text(session, "Sync")
    session.observe(prefix + "26-arrow-preview", ["Text preview"])
    assert path.read_text() == source
    session.key("Return", "ctrl")
    session.key("s", "ctrl")
    wait_for(lambda: path.read_text() != source, "arrow caption reaches guarded Save")
    caption = path.read_bytes()
    label = json.loads(caption)["elements"][-1]
    assert label["containerId"] == "connection" and label["text"] == "Sync"
    session.observe(prefix + "27-caption", [hint])
    # Compare the caption interior, clear of the committed selection border.
    area = (725, 316, 803, 360)
    assert label_pixels(session, prefix + "26-arrow-preview", area) == label_pixels(
        session, prefix + "27-caption", area
    ), "arrow and midpoint handle must leave the draft caption readable"
    session.click(749, 570)
    with held_drag(session, (744, 342), (763, 459)):
        session.observe(prefix + "28-caption-drag", [hint], preserve_pointer=True)
        assert path.read_bytes() == caption
    session.key("s", "ctrl")
    wait_for(lambda: path.read_bytes() != caption, "caption drag bends its arrow")
    document = json.loads(path.read_bytes())
    left, right, arrow = document["elements"][:3]
    original = json.loads(source)["elements"]
    assert [left, right] == original[:2]
    for key in ["startBinding", "endBinding"]:
        assert arrow[key] == original[2][key]
    assert len(arrow["points"]) == 3
    moved = document["elements"][-1]
    assert moved["id"] == label["id"]
    for axis, dimension, i in [("x", "width", 0), ("y", "height", 1)]:
        midpoint = arrow[axis] + arrow["points"][1][i]
        assert abs(moved[axis] + moved[dimension] / 2 - midpoint) < 0.01
    session.observe(prefix + "29-bent", ["Straighten"])
    for prior in (caption, source.encode()):
        session.key("z", "ctrl")
        save_exact(session, path, prior, "arrow caption undoes exactly")


def label_pixels(session, shot, area=(423, 281, 650, 400)):
    # Default to the inside of the blue card, clear of the selection handles.
    with Image.open(session.output / f"{shot}.png") as image:
        return image.convert("RGB").crop(area).tobytes()


def type_label(session, name, word):
    session.click(540, 345, delay=0.04)
    session.click(540, 345)
    session.observe(name, ["Wrap", "Apply text"])
    write_text(session, word + " comments")


def check_preview(session, path, prior, word):
    original = label_pixels(session, "32-edit-input")
    session.observe("32-preview", ["Text preview"])
    proposal = label_pixels(session, "32-preview")
    assert proposal != original, "the label must change on the canvas while typing"
    session.key("s", "ctrl")
    session.click(231, 373)  # Cancel
    session.observe("32-cancel", ["Stroke"])
    assert label_pixels(session, "32-cancel") == original
    assert path.read_bytes() == prior
    type_label(session, "32-reopen", word)
    session.observe("32-retype", ["Text preview"])
    assert label_pixels(session, "32-retype") == proposal
    return proposal


def wrapping(session, path):
    session.observe("30-ready", ["Stroke"])
    original = json.loads(SOURCE)
    prior = SOURCE.encode()
    for name, word in [("31-fit", "Review"), ("32-edit", "Resolve")]:
        type_label(session, name + "-input", word)
        if name == "31-fit":
            session.click(170, 244)  # Wrap
            session.click(282, 374)  # Fit
        else:
            proposal = check_preview(session, path, prior, word)
            session.key("Return", "ctrl")
        session.key("s", "ctrl")
        wait_for(lambda: path.read_bytes() != prior, "wrapped text reaches guarded Save")
        prior = path.read_bytes()
        updated = json.loads(prior)
        label = updated["elements"][3]
        assert label["originalText"] == word + " comments"
        assert label["text"] == word + "\ncomments"
        assert label["fontSize"] == 24 and label["height"] == 60
        assert updated["elements"][:3] == original["elements"][:3]
        assert updated["elements"][4:] == original["elements"][4:]
        assert updated["files"] == original["files"]
        session.observe(name, ["Stroke", "Undo"])
        if name == "31-fit":
            wrapped = prior
        else:
            assert label_pixels(session, name) == proposal
    for expected in (wrapped, SOURCE.encode()):
        session.key("z", "ctrl")
        save_exact(session, path, expected, "Undo after Ctrl+Enter restores the drawing")


def run_scenario(exercise, scope, *, include_pins=False):
    args = application_arguments(__doc__, Path("target/debug/clip-file-manager"))
    output, root = media_fixture_directory(args)
    (root / "a-drawing.excalidraw").write_text(SOURCE)
    if include_pins:
        fixed = json.loads(SOURCE)
        arrow = fixed["elements"][2]
        arrow["startBinding"]["fixedPoint"] = [1, 0.5]
        arrow["endBinding"]["fixedPoint"] = [0, 0.5]
        (root / "b-fixed.excalidraw").write_text(json.dumps(fixed, indent=2) + "\n")
    return run_application_acceptance(args, output, root, exercise, scope)


if __name__ == "__main__":
    raise SystemExit(run_scenario(exercise, "native whiteboard canvas", include_pins=True))
