#!/usr/bin/env python3
"""Verify native Mermaid flowchart editing on a private 1280×800 Files desktop."""
from PIL import Image, ImageChops

from diagram_builder_acceptance import EXAMPLES
from diagram_mermaid_acceptance import (
    canvas_observation, replace_field, run_example_acceptance, save_exact, undo_exact,
)
from diagram_wireviz_wiring_acceptance import held_drag
from file_manager_acceptance import private, wait_for

DATA = (EXAMPLES / "fulfillment.mermaid").read_bytes()
ARROW = b"check -->|Yes| pack"
LABEL = (435, 444)


def paper(path):
    with Image.open(path) as screenshot:
        return screenshot.crop((105, 245, 888, 699)).convert("RGB")


def edit(session, path, name, expected):
    assert expected != DATA
    save_exact(session, path, expected, f"{name} affects only the selected segment")
    # Saving can finish before layout. Compare the drawing itself, without
    # selection handles or the updating badge, to the original fitted paper.
    original = paper(session.output / "01-loaded.png")
    def changed():
        session.click(430, 300)
        shot = session.output / f"{name}.png"
        session.capture_text(name, shot, [])
        differences = ImageChops.difference(original, paper(shot)).convert("L")
        return sum(differences.histogram()[32:]) > 50
    wait_for(changed, f"native drawing changes after {name}")
    session.observe(name, ["Flowchart editor", "Add step"])
    undo_exact(session, path, DATA, f"one Undo restores the original after {name}")
    canvas_observation(session, name + "-undone", ["Add step"])


def exercise(session, path):
    canvas_observation(session, "01-loaded", ["Add step"])
    session.key("f", "ctrl")
    private.run_checked(["wtype", "-d", "25", "refund"], env=session.env)
    session.observe("02-find", ["Find in flowchart", "refund"])
    session.key("Return")
    session.observe("03-revealed", ["Offer refund", "Shape", "Apply label"])
    session.click(*LABEL)
    session.observe("04-link", ["Reverse", "Line 12"])
    session.click(1034, 394)  # Thick arrow sample
    edit(session, path, "05-thick", DATA.replace(ARROW, b"check ==>|Yes| pack"))

    session.click(*LABEL)
    session.observe("06-selected", ["Reverse"])
    session.click(1136, 429)
    edit(session, path, "07-reverse", DATA.replace(ARROW, b"pack -->|Yes| check"))

    session.click(*LABEL)
    session.observe("08-handles", ["Reverse"])
    with held_drag(session, (460, 444), (650, 445)):
        session.observe("09-retargeting", ["Flowchart editor"], preserve_pointer=True)
        assert path.read_bytes() == DATA
    edit(session, path, "10-shipped", DATA.replace(ARROW, b"check -->|Yes| ship"))

    replace_field(session, 1020, 234, "Inspect")
    with held_drag(session, (1000, 270), LABEL):
        session.observe("11-pending", ["Insert on this arrow"], preserve_pointer=True)
        assert path.read_bytes() == DATA
    edit(session, path, "12-inserted", DATA.replace(ARROW, b'check -->|Yes| node_1{"Inspect"} --> pack'))

    session.click(522, 444)  # Pack order
    session.observe("13-middle", ["Shape", "Pack order", "ship"])
    before = paper(session.output / "13-middle.png")

    def highlighted():
        shot = session.output / "route-hover.png"
        session.capture_text("route-hover", shot, [])
        differences = ImageChops.difference(before, paper(shot))
        # Both neighbors must light up. A focus change in the sidebar is insufficient.
        return all(differences.crop(box).getbbox() for box in [
            (170, 150, 306, 310), (493, 180, 616, 225),
        ])

    with session.hover(948, 632):
        wait_for(highlighted, "pending route highlights the decision and shipment")
        session.observe("14-route", ["Flowchart editor"], preserve_pointer=True)
        assert path.read_bytes() == DATA
    session.click(948, 632)
    session.observe("15-connected", ["Reverse", "ship"])
    joined = (DATA.replace(ARROW, b"check -->|Yes| ship")
              .replace(b'    pack["Pack order"]\n', b"")
              .replace(b"    pack --> ship\n", b""))
    edit(session, path, "16-bypassed", joined)


if __name__ == "__main__":
    raise SystemExit(run_example_acceptance(
        __doc__, "Order routing", DATA, exercise, ["Add step"], view="Flowchart editor",
    ))
