#!/usr/bin/env python3
"""Check Excalidraw alignment, pencil shapes, overview navigation and Undo.

Run the rebuilt Files in both appearances with distinct --output-dir values.
The fixture, compositor, input and all saved output belong to this private run.
"""
import json
import math
from pathlib import Path
import subprocess
import time

from PIL import Image, ImageChops

from diagram_schema_acceptance import artwork
from diagram_text_resize_acceptance import element
from diagram_wireviz_wiring_acceptance import drag, held_drag, save_exact
from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance, wait_for,
)

SOURCE = (Path(__file__).resolve().parents[1] /
          "docs/examples/diagrams/publishing.excalidraw").read_bytes()
ORIGINAL = json.loads(SOURCE)
YELLOW = (255, 236, 153)
START = (820, 594)
# Offset the expected intersection by about six screen pixels on both axes.
RELEASE = (872, 430)
ORIGINAL_AREA = (760, 555, 880, 630)
ALIGNED_AREA = (802, 390, 932, 455)


def observe(session, name, area, *, held=False, color=YELLOW, minimum=4600):
    def drawing_ready():
        session.observe(name, [], preserve_pointer=held)
        return artwork(session.output / f"{name}.png", color, minimum, area)
    wait_for(drawing_ready, f"expected card fill in {name}")


def save(session, path, name, *, aligned):
    session.key("s", "ctrl")
    wait_for(lambda: path.read_bytes() != SOURCE, "move reached guarded Save")
    value = json.loads(path.read_bytes())
    moved = element(value, "review")
    label = element(value, "review-label")
    assert label["containerId"] == moved["id"]
    assert math.isclose(label["x"] - moved["x"], 5.)
    assert math.isclose(label["y"] - moved["y"], 28.)
    for item in ORIGINAL["elements"]:
        if item["id"] not in ("review", "review-label"):
            assert element(value, item["id"]) == item
    if aligned:
        row = [element(value, key) for key in ("pitch", "draft", "review", "publish")]
        assert all(math.isclose(card["y"], 0., abs_tol=1e-8) for card in row)
        for left, right in zip(row, row[1:]):
            assert math.isclose(right["x"] - left["x"] - left["width"], 61.)
    else:
        assert 412 < moved["x"] < 419 and 1 < moved["y"] < 9, moved
    (session.output / f"{name}.excalidraw").write_bytes(path.read_bytes())
    observe(session, name, ALIGNED_AREA)
    session.click(635, 506)
    session.key("z", "ctrl")
    save_exact(session, path, SOURCE, "one Undo restores every authored byte")
    observe(session, name + "-undone", ORIGINAL_AREA)
    return moved["x"], moved["y"]


def pencil(session, path):
    session.click(520, 538)
    session.key("p")
    session.observe("08-pencil", ["Stroke"])
    # A short drag stays ink, even when the shape switch is turned on.
    session.click(119, 210)
    drag(session, (399, 534), (573, 544))
    verify_stroke(session, path, "09-quick", "freedraw")

    paused_loop(session, path, "10-box", "rectangle")
    paused_loop(session, path, "11-ink", "freedraw")


def paused_loop(session, path, name, expected):
    session.click(591, 515)
    session.key("p")
    override = None
    with held_drag(session, (399, 534), (573, 544)):
        for point in ((579, 630), (401, 624), (399, 536)):
            with session.hover(*point):
                time.sleep(.15)
        # The application explicitly waits for a pause before classifying.
        time.sleep(.8)
        session.observe(name + "-suggested", ["Release for rectangle"],
                        preserve_pointer=True, timeout_seconds=5)
        assert path.read_bytes() == SOURCE
        if expected == "freedraw":
            override = subprocess.Popen(
                ["wtype", "-M", "alt", "-s", "1450", "-m", "alt"], env=session.env)
            time.sleep(.25)
    if override is not None:
        assert override.wait(timeout=5) == 0
    verify_stroke(session, path, name, expected)


def verify_stroke(session, path, name, kind):
    session.key("s", "ctrl")
    wait_for(lambda: path.read_bytes() != SOURCE, "one pencil gesture reached Save")
    edited = json.loads(path.read_bytes())
    *prior, added = edited["elements"]
    assert prior == ORIGINAL["elements"]
    assert added["type"] == kind, added
    assert 165 < added["width"] < 195
    if kind == "rectangle":
        assert 85 < added["height"] < 112
        assert "points" not in added
    else:
        assert len(added["points"]) >= 3
    (session.output / f"{name}.excalidraw").write_bytes(path.read_bytes())
    session.observe(name, ["Stroke"])
    session.click(635, 506)
    session.key("z", "ctrl")
    save_exact(session, path, SOURCE, "a single Undo restores the original drawing")
    observe(session, name + "-undone", ORIGINAL_AREA)


def navigate(session, path):
    # Center a different card without changing tools or adding a rectangle.
    center = (490, 348, 892, 612)
    pitch = (208, 235, 255)
    publish = (178, 242, 187)
    session.click(636, 523)
    session.scroll(464, 420, -670)
    observe(session, "12-zoom", center, color=pitch, minimum=64000)
    session.key("r")
    session.click(1149, 669)
    observe(session, "13-publish", center, color=publish, minimum=64000)
    with held_drag(session, (1144, 681), (1028, 666)):
        observe(session, "14-navigating", center, color=pitch, minimum=64000, held=True)
    observe(session, "15-pitch", center, color=pitch, minimum=64000)
    save_exact(session, path, SOURCE, "navigation cannot draw a rectangle")
    session.observe("16-navigated", ["Stroke"])
    assert path.read_bytes() == SOURCE


def exercise(session, root):
    path = root / "a-publishing.excalidraw"
    session.observe("00-folder", [])
    session.click(434, 269)
    session.key("Home")
    session.key("Return")
    observe(session, "01-original", ORIGINAL_AREA)
    session.click(*START)
    save_exact(session, path, SOURCE, "click selects without editing")
    session.click(635, 506)

    with held_drag(session, START, RELEASE):
        observe(session, "02-guides", ALIGNED_AREA, held=True)
    save(session, path, "03-aligned", aligned=True)
    with Image.open(session.output / "02-guides.png") as held, \
         Image.open(session.output / "03-aligned.png") as released:
        # A guide belongs to the transient overlay. Two gaps contain a
        # measurement while held, and only blank paper after release.
        changed = ImageChops.difference(held.convert("RGB"), released.convert("RGB"))
        for left in (744, 946):
            crop = changed.crop((left, 405, left + 45, 443)).convert("L")
            assert sum(crop.histogram()[30:]) > 110, "missing temporary spacing guide"

    modifier = subprocess.Popen(
        ["wtype", "-M", "alt", "-s", "1800", "-m", "alt"], env=session.env)
    try:
        time.sleep(.15)
        drag(session, START, RELEASE)
    finally:
        assert modifier.wait(timeout=5) == 0
    free = save(session, path, "04-alt", aligned=False)
    session.click(635, 506)
    session.key("s")
    drag(session, START, RELEASE)
    assert save(session, path, "05-disabled", aligned=False) == free
    session.click(635, 506)
    session.key("s")
    with held_drag(session, START, RELEASE):
        observe(session, "06-restored-guides", ALIGNED_AREA, held=True)
        session.key("Escape")
        observe(session, "07-cancelled", ORIGINAL_AREA, held=True)
    save_exact(session, path, SOURCE, "Escape leaves the original drawing intact")
    pencil(session, path)
    navigate(session, path)


def main():
    args = application_arguments(__doc__, Path("target/debug/clip-file-manager"))
    output, root = media_fixture_directory(args)
    (root / "a-publishing.excalidraw").write_bytes(SOURCE)
    return run_application_acceptance(args, output, root, exercise,
        "spacing, ink override, recognized shapes, Undo and overview navigation")


if __name__ == "__main__":
    raise SystemExit(main())
