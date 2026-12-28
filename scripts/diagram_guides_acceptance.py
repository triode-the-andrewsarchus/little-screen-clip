#!/usr/bin/env python3
"""Check Excalidraw alignment, spacing, keyboard override and one-step Undo.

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


def observe(session, name, area, *, held=False):
    def drawing_ready():
        session.observe(name, [], preserve_pointer=held)
        return artwork(session.output / f"{name}.png", YELLOW, 4600, area)
    wait_for(drawing_ready, "Review is filled in the expected part of the drawing")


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


def main():
    args = application_arguments(__doc__, Path("target/debug/clip-file-manager"))
    output, root = media_fixture_directory(args)
    (root / "a-publishing.excalidraw").write_bytes(SOURCE)
    return run_application_acceptance(args, output, root, exercise,
        "actual snapped artwork, measured gaps, label coordinates, free dragging and one Undo")


if __name__ == "__main__":
    raise SystemExit(main())
