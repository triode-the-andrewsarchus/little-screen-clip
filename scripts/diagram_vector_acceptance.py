#!/usr/bin/env python3
"""Verify live filled artwork while a native drawing drag is still held."""
import json
import subprocess
import time

from PIL import Image

from diagram_drawing_acceptance import SOURCE, open_drawing, run_scenario
from file_manager_acceptance import wait_for


def color_bounds(path, color=(208, 235, 255), *, right=None):
    with Image.open(path).convert("RGB") as image:
        mask = image.point(lambda _: 0).convert("L")
        pixels, marked = image.load(), mask.load()
        count = 0
        for y in range(280, image.height - 50):
            for x in range(100, right or image.width - 20):
                if all(abs(a - b) <= 3 for a, b in zip(pixels[x, y], color)):
                    marked[x, y] = 255
                    count += 1
        assert count > 2000, "native artwork must retain the rectangle's filled interior"
        return mask.getbbox(), count


def exercise(session, root):
    path = open_drawing(session, root)
    # Allow the worker's first valid source to arrive, using actual artwork
    # rather than a fixed delay or a toolbar that can appear before loading.
    def filled():
        session.capture_text("03-loaded", session.output / "03-loaded.png", ["Stroke"])
        try:
            color_bounds(session.output / "03-loaded.png")
            return True
        except AssertionError:
            return False
    wait_for(filled, "the canonical filled drawing is visible")
    # Leave room inside the paper to move beyond the original export extent.
    # One wheel event may carry its entire delta in the gesture's start phase.
    with session.hover(1100, 396):
        time.sleep(.2)
        session.scroll(1100, 396, 160)
    session.observe("03-space", ["Stroke"])
    before, _ = color_bounds(session.output / "03-space.png")
    green_before, _ = color_bounds(session.output / "03-space.png", (211, 249, 216))
    assert before[0] > 560, "first wheel event must zoom out around the right side"
    x, y = before[0] + 15, (before[1] + before[3]) // 2
    drag = subprocess.Popen(
        [str(session.pointer), "drag-held", "1280", "800", str(x), str(y), str(x - 200), str(y + 35)],
        env=session.env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
    )
    try:
        assert drag.stdout.readline().strip() == "holding private drag"
        session.observe("04-held-artwork", ["Stroke"], preserve_pointer=True)
        assert drag.poll() is None, "capture must finish while the pointer is still held"
        during, _ = color_bounds(session.output / "04-held-artwork.png")
        green_during, _ = color_bounds(session.output / "04-held-artwork.png", (211, 249, 216))
        assert all(abs(a - b) <= 2 for a, b in zip(green_before, green_during)), "moving one object must leave the other artwork in place"
        # This crosses the original export plane's left edge while remaining
        # inside the editor widget. Export dimensions must not clip the artwork.
        assert all(abs((b - a) - delta) <= 3 for a, b, delta in zip(before, during, (-200, 35, -200, 35))), (before, during)
        # The connecting line must leave the moved box and reach the stationary
        # ellipse while the drag is held. This midpoint was blank in the old
        # view, whose arrow stayed at the original position until release.
        midpoint = ((during[2] + green_during[0]) // 2,
                    (during[1] + during[3] + green_during[1] + green_during[3]) // 4)
        with Image.open(session.output / "04-held-artwork.png").convert("RGB") as held:
            px, py = midpoint
            dark = sum(max(held.getpixel((x, y))) < 100
                       for x in range(px - 5, px + 6) for y in range(py - 6, py + 7))
            assert dark >= 5, "bound arrow must follow the object before pointer release"
        assert path.read_text() == SOURCE, "a held gesture cannot mutate the source file"
    finally:
        drag.communicate("release\n", timeout=12)
        assert drag.returncode == 0
    session.key("s", "ctrl")
    wait_for(lambda: path.read_text() != SOURCE, "the released visual movement reaches guarded save")
    saved = json.loads(path.read_text())
    assert saved["files"] == json.loads(SOURCE)["files"]
    session.key("z", "ctrl")
    session.key("s", "ctrl")
    wait_for(lambda: path.read_text() == SOURCE, "shared undo restores the exact drawing source")
    session.observe("05-undone", ["Stroke", "Redo"])
    bounds, _ = color_bounds(session.output / "05-undone.png")
    center = ((bounds[0] + bounds[2]) // 2, (bounds[1] + bounds[3]) // 2)
    with session.hover(*center):
        time.sleep(.2)
        session.scroll(*center, -1000)
    session.observe("06-vector-zoom", ["1600%", "Stroke"])


if __name__ == "__main__":
    raise SystemExit(run_scenario(exercise, "live vector drawing artwork"))
