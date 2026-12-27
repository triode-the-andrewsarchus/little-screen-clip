#!/usr/bin/env python3
"""Test actual Harness Maker picks, routing and guarded writes in private Files."""
import json
from pathlib import Path

from PIL import Image

from diagram_mermaid_acceptance import control, open_fixture
from diagram_wireviz_wiring_acceptance import held_drag, save_exact
from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance,
    wait_for,
)

SOURCE = (Path(__file__).resolve().parents[1] / "docs/examples/diagrams/mic.wireviz").read_bytes()
PREFIX = b"# clip-harness-v1 "
NAME = "mic.wireviz"


def project(session, path):
    session.key("s", "ctrl")
    wait_for(lambda: path.read_bytes().startswith(PREFIX), "guarded workshop Save")
    header, body = path.read_bytes().split(b"\n", 1)
    return json.loads(header.removeprefix(PREFIX)), body


def undo(session, path, shot):
    session.click(371, 682)
    session.key("z", "ctrl")
    save_exact(session, path, SOURCE, "one Undo restores every original byte")
    session.observe(shot, ["Auto layout", "Shield", "Hot", "Cold"])


def straight_runs(session, name):
    """All six runs must be horizontal on this fixture, including the shield."""
    with Image.open(session.output / (name + ".png")).convert("RGB") as image:
        for left, right in [(316, 397), (581, 662)]:
            for x in range(left, right):
                pixels = [image.getpixel((x, y)) for y in range(504, 571)]
                assert any(max(p) < 40 for p in pixels[:10]), "black shield"
                assert any(r > 195 and g < 60 and b < 60 for r, g, b in pixels[28:39]), "red hot"
                assert any(min(p) > 244 for p in pixels[55:]), "white cold"


def moving(session, path):
    start = (464, 470)
    target = (498, 328)
    # Reject a collision and cancel a second move before the pointer releases.
    with held_drag(session, start, (213, 465)):
        def blocked():
            session.observe("08-conflict", [], preserve_pointer=True)
            # The component border and the bottom warning turn red. The
            # error color is too saturated for full-window OCR in dark mode.
            with Image.open(session.output / "08-conflict.png").convert("RGB") as image:
                def warning(rect):
                    return sum(r > g + 48 and r > b + 48
                               for r, g, b in image.crop(rect).get_flattened_data()) > 75
                return warning((135, 434, 355, 457)) and warning((390, 708, 580, 762))
        wait_for(blocked, "overlap warning on both part and drop area", 5)
    save_exact(session, path, SOURCE, "overlap keeps the initial circuit")
    with held_drag(session, start, target):
        session.key("Escape")
        session.observe("09-cancel", ["Harness Maker"], preserve_pointer=True)
    save_exact(session, path, SOURCE, "Escape cancels the move without leaving the editor")
    with held_drag(session, start, target):
        session.observe("10-held", ["Edit part"], preserve_pointer=True)
        assert path.read_bytes() == SOURCE
    data, body = project(session, path)
    assert data["items"] == {"W1": {"position": [304, -144]}}
    assert body == SOURCE
    session.observe("11-moved", ["Edit part", "Harness Maker"])
    undo(session, path, "12-restored")
    straight_runs(session, "12-restored")


def exercise(session, root):
    path = root / NAME
    open_fixture(session, NAME, "01")
    session.observe("02-explorer", ["Harness Maker"])
    control(session, "02-explorer", "Maker")
    session.observe("03-design", ["Auto layout", "Shield", "Hot", "Cold"])
    straight_runs(session, "03-design")
    session.click(470, 470)
    session.observe("04-whole", ["Edit part", "Shield"])
    session.click(460, 509)
    session.observe("05-shield", ["Cable shield", "Disconnect"])
    session.click(209, 539)
    session.observe("06-pin", ["Review housing", "Hot", "unbound"])
    session.click(275, 197)
    session.observe("07-faces", ["Mating face", "Rear view"])
    assert path.read_bytes() == SOURCE
    session.click(121, 198)
    moving(session, path)


def main():
    args = application_arguments(__doc__, Path("target/debug/clip-file-manager"))
    output, root = media_fixture_directory(args)
    (root / NAME).write_bytes(SOURCE)
    return run_application_acceptance(args, output, root, exercise, "shared Harness Maker")


if __name__ == "__main__":
    raise SystemExit(main())
