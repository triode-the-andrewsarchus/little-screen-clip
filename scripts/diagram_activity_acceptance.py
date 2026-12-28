#!/usr/bin/env python3
"""Verify the PlantUML activity map and native output on an isolated desktop.

The private 1280 by 800 fixture has one stable fit. Drag coordinates deliberately
land in the canvas, outside the inspector and rendered output. Run with both
--appearance dark and --appearance light, using a separate output directory.
"""
from pathlib import Path

from PIL import Image

from diagram_wireviz_wiring_acceptance import drag, held_drag, save_exact
from file_manager_acceptance import (
    application_arguments,
    media_fixture_directory,
    private,
    run_application_acceptance,
    wait_for,
)

SAMPLE = Path(__file__).resolve().parents[1] / "docs/examples/diagrams/activity.puml"
SOURCE = SAMPLE.read_bytes()
OPEN_REQUEST = (462, 313)
NO_PATH = (544, 450)


def ready(session, shot, expected):
    """Wait for both the editable map and actual native preview pixels."""
    def rendered():
        session.observe(shot, ["PlantUML", "Decision", "Rendered", *expected])
        with Image.open(session.output / f"{shot}.png") as screen:
            pixels = screen.crop((850, 534, 1160, 752)).convert("L").histogram()
        return sum(pixels[250:]) > 50000 and sum(pixels[:128]) > 80

    wait_for(rendered, f"{shot} native activity preview")


def verify_edit(session, path, shot, text, expected):
    ready(session, shot, text)
    save_exact(session, path, expected, f"{shot} changes exactly the intended source ranges")
    session.key("z", "ctrl")
    ready(session, shot + "-undo", ["Review a change", "Open request"])
    save_exact(session, path, SOURCE, f"{shot} restores every byte in one Undo")


def exercise(session, root):
    path = root / SAMPLE.name
    session.observe("folder", [])
    session.click(434, 269)
    session.key("Home")
    session.key("Return")
    ready(session, "activity", ["Open request", "Request review", "Return diagnostics"])

    session.click(*OPEN_REQUEST)
    session.key("Down")
    session.key("Up")
    session.key("F2")
    session.observe("keyboard-edit", ["Edit step", "Open request"])
    private.run_checked(["wtype", "-d", "20", "Discard me"], env=session.env)
    session.key("Escape")
    ready(session, "dismissed", ["Open request", "All steps"])
    save_exact(session, path, SOURCE, "canceling a draft leaves the diagram open and unedited")

    with held_drag(session, OPEN_REQUEST, NO_PATH):
        session.observe("move-preview", ["All steps"], preserve_pointer=True)
    moved = SOURCE.replace(b":Open request;\n", b"").replace(
        b"else (no)\n", b"else (no)\n  :Open request;\n"
    )
    verify_edit(session, path, "moved", ["Open request", "All steps"], moved)

    session.click(*OPEN_REQUEST, delay=0.04)
    session.click(*OPEN_REQUEST)
    session.observe("edit-label", ["Edit step"])
    private.run_checked(["wtype", "-d", "24", "Receive ticket"], env=session.env)
    session.key("Return")
    verify_edit(session, path, "renamed", ["Receive ticket"],
                SOURCE.replace(b"Open request", b"Receive ticket"))

    session.click(462, 344)
    session.observe("insert", ["Insert", "Cancel"])
    private.run_checked(["wtype", "-d", "24", "Scan change"], env=session.env)
    session.key("Return")
    added = SOURCE.replace(b"if (Checks", b":Scan change;\nif (Checks")
    verify_edit(session, path, "inserted", ["Scan change"], added)

    session.click(366, 482)
    session.key("Down", "alt")
    reordered = SOURCE.replace(
        b"  :Request review;\n  :Merge change;", b"  :Merge change;\n  :Request review;"
    )
    verify_edit(session, path, "reordered", ["All steps"], reordered)

    drag(session, (366, 427), (544, 428))
    exchanged = SOURCE.replace(
        b"  :Request review;\n  :Merge change;\nelse (no)\n  :Return diagnostics;",
        b"  :Return diagnostics;\nelse (no)\n  :Request review;\n  :Merge change;",
    )
    verify_edit(session, path, "exchanged", ["All steps"], exchanged)

    with held_drag(session, (242, 198), (367, 512)):
        session.observe("decision-tool", [], preserve_pointer=True)
    session.observe("new-decision", ["Initial actions"])
    for index, value in enumerate(("Approved?", "Publish", "Revise")):
        if index:
            session.key("Tab")
        private.run_checked(["wtype", "-d", "24", value], env=session.env)
    session.key("Return")
    nested = SOURCE.replace(
        b"  :Merge change;",
        b"  if (Approved?) then (yes)\n    :Publish;\n  else (no)\n"
        b"    :Revise;\n  endif\n  :Merge change;",
    )
    verify_edit(session, path, "nested", ["Approved"], nested)


def main():
    args = application_arguments(__doc__, Path("target/debug/clip-file-manager"))
    output, root = media_fixture_directory(args)
    (root / SAMPLE.name).write_bytes(SOURCE)
    return run_application_acceptance(args, output, root, exercise,
                                      "PlantUML activity diagram editing")


if __name__ == "__main__":
    raise SystemExit(main())
