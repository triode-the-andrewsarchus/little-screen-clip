#!/usr/bin/env python3
"""Test actual Harness Maker picks, routing and guarded writes in private Files."""
import json
from pathlib import Path

from PIL import Image

from diagram_mermaid_acceptance import control, open_fixture
from diagram_wireviz_wiring_acceptance import held_drag, save_exact
from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance,
    private, wait_for,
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


def housing(session, path):
    session.click(191, 471)
    session.observe("13-unbound", ["Review housing"])
    session.click(941, 496)
    session.observe("14-review", ["Match cavity", "Mate ID"])
    assert path.read_bytes() == SOURCE
    session.click(958, 330)
    session.observe("15-bound", ["Match cavity", "Mate ID"])
    data, body = project(session, path)
    assert data["items"] == {"J1": {"part": "xlr_3", "profile": "aes14"}}
    assert body == SOURCE
    undo(session, path, "16-unbound")


def expect_xlr(session, path, plug):
    data, body = project(session, path)
    xlr = {"part": "xlr_3", "profile": "aes14", "position": [320, -176]}
    if plug:
        xlr["plug"] = True
    assert data["items"] == {"J3": xlr}, data
    block = ("  J3:\n    pins:\n      - 1\n      - 2\n      - 3\n"
             "    pinlabels:\n      - Shield / GND\n      - Hot (+)\n"
             "      - Cold (−)\n    type: XLR-3\n").encode()
    assert body == SOURCE.replace(b"cables:\n", block + b"cables:\n") + b"  - - J3\n"


def library(session, path):
    session.click(990, 248)
    session.observe("17-parts", ["All families", "DIN"])
    session.click(985, 333)
    private.run_checked(["wtype", "-d", "25", "xlr", "-s", "170"], env=session.env)
    session.observe("18-search", ["DMX", "All families"])
    row = (1044, 429)
    with held_drag(session, row, (548, 302)):
        session.observe("19-footprint", ["Placing", "Cancel"], preserve_pointer=True)
        assert path.read_bytes() == SOURCE
    session.observe("20-plug", ["Mating face", "Open"])
    expect_xlr(session, path, True)
    undo(session, path, "21-original")

    # The name, as well as the thumbnail, must open the configure view.
    session.click(990, 248)
    session.observe("22-repeat", ["DMX", "All families"])
    session.click(*row)
    session.observe("23-configure", ["Auto place", "Receptacle"])
    session.click(1067, 452)
    session.observe("24-socket", ["Mating face", "Socket"])
    session.click(937, 405)
    session.observe("25-place", ["Placing", "Cancel"])
    session.click(544, 302)
    session.observe("26-receptacle", ["Mating face", "Open"])
    expect_xlr(session, path, False)
    undo(session, path, "27-restored")
    straight_runs(session, "27-restored")


def reports(session, path):
    # Sort the Signals, then search across the Signal and Terminations cells.
    session.click(197, 196)
    session.click(363, 320)
    session.key("f", "ctrl")
    private.run_checked(["wtype", "-d", "22", "cold J2"], env=session.env)
    session.observe("28-filtered", ["Cold", "Terminations"])
    session.click(550, 360)
    session.observe("29-wire", ["Wire label", "Disconnect", "Cold"])

    # Wire 2 is connected to pin 3. Sort the tests after recording so this
    # failing pair moves to the top, then check that Undo keeps it selected.
    session.click(529, 196)
    session.observe("30-checklist", ["Probe", "Cold", "Pending"])
    session.click(324, 301)
    data, body = project(session, path)
    assert body == SOURCE and data["results"] == {"2": "Fail"}
    session.observe("31-recorded", ["failed", "Isolation"])
    session.click(1100, 382)
    session.click(701, 425)
    session.observe("32-sorted", ["Cold", "Continuity", "Fail"])
    session.key("z", "ctrl")
    save_exact(session, path, SOURCE, "probe undo leaves all source bytes intact")
    session.observe("33-test-restored", ["Cold", "Pending"])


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
    housing(session, path)
    library(session, path)
    reports(session, path)


def main():
    args = application_arguments(__doc__, Path("target/debug/clip-file-manager"))
    output, root = media_fixture_directory(args)
    (root / NAME).write_bytes(SOURCE)
    return run_application_acceptance(args, output, root, exercise, "shared Harness Maker")


if __name__ == "__main__":
    raise SystemExit(main())
