#!/usr/bin/env python3
"""Exercise the Mermaid grid on a private 1280×800 Files desktop.

Run in both appearances with distinct output directories. Every operation uses
the same fitted grid and a scratch copy. The guarded file and its native render
must agree with the current revision after Undo.
"""
from pathlib import Path

from PIL import Image

from diagram_builder_acceptance import EXAMPLES
from diagram_history_acceptance import saved
from diagram_wireviz_wiring_acceptance import drag, held_drag, save_exact
from file_manager_acceptance import (
    application_arguments,
    media_fixture_directory,
    private,
    run_application_acceptance,
    wait_for,
)

FIXTURE = EXAMPLES / "blocks.mermaid"
SOURCE = FIXTURE.read_bytes()
PUSH, ALERT = (240, 340), (684, 340)
PACKAGE = (675, 510)
GAP_BUTTON = (522, 531)


def rendered_pixels(session, shot, rgb):
    with Image.open(session.output / f"{shot}.png") as im:
        native = im.crop((840, 522, 1180, 758)).convert("RGB")
        return sum(count for count, color in native.getcolors(native.width * native.height)
                   if color == rgb)


def grid(session, shot):
    """Verify the actual rendered class fill, outside the working grid."""
    def present():
        session.observe(shot, ["Mermaid", "Columns", "Rendered", "Connect"])
        return rendered_pixels(session, shot, (214, 245, 227)) > 3000

    wait_for(present, "rendered build pipeline")


def edit(session, path, shot, expected, *words):
    saved(session, path, shot, expected, words)
    if shot == "styled":
        assert rendered_pixels(session, shot, (255, 201, 201)) > 500
    session.key("z", "ctrl")
    save_exact(session, path, SOURCE, f"one Undo restores all source bytes after {shot}")
    grid(session, shot + "-undo")


def layout(session, path):
    with held_drag(session, PUSH, ALERT):
        session.observe("move-preview", [], preserve_pointer=True)
        assert path.read_bytes() == SOURCE
    swapped = SOURCE.replace(
        b'push["Push"]  check{"Pass?"}  alerts(["Alert"])',
        b'alerts(["Alert"])  check{"Pass?"}  push["Push"]',
    )
    edit(session, path, "exchanged", swapped, "Push")

    session.click(*ALERT)
    session.key("Left", "alt")
    moved = SOURCE.replace(b'check{"Pass?"}  alerts(["Alert"])',
                           b'alerts(["Alert"])  check{"Pass?"}')
    edit(session, path, "keyboard", moved, "Alert")

    session.click(*PUSH)
    drag(session, (316, 370), (532, 370))
    wider = SOURCE.replace(b'push["Push"]', b'push["Push"]:2')
    edit(session, path, "wider", wider, "Span")

    session.click(1022, 239)
    edit(session, path, "columns", SOURCE.replace(b"columns 3", b"columns 4", 1), "Columns")


def connections(session, path):
    session.click(*GAP_BUTTON)
    session.observe("insert", ["Place", "Split", "Cancel"])
    private.run_checked(["wtype", "-d", "22", "Sign"], env=session.env)
    session.key("Return")
    split = SOURCE.replace(b"  space  ", b'  item1["Sign"]  ').replace(
        b"cache --> pack", b"cache --> item1\n  item1 --> pack")
    edit(session, path, "split", split, "Sign")

    session.click(*ALERT)
    with held_drag(session, (779, 340), PACKAGE):
        session.observe("connecting", [], preserve_pointer=True)
    edit(session, path, "connected", SOURCE + b"  alerts --> pack\n", "Reverse")


def properties(session, path):
    session.click(*PACKAGE, delay=0.04)
    session.click(*PACKAGE)
    session.observe("label", ["Block label", "Cancel"])
    private.run_checked(["wtype", "-d", "22", "Publish"], env=session.env)
    session.key("Return")
    edit(session, path, "renamed", SOURCE.replace(b"Package", b"Publish"), "Publish")

    session.click(*ALERT)
    session.click(993, 383)
    edit(session, path, "styled", SOURCE.replace(b"#fde3d1", b"#ffc9c9"), "Alert")

    session.click(*ALERT)
    session.key("g", "ctrl")
    nested = SOURCE.replace(b'alerts(["Alert"])',
                            b'block:group1\n    columns 1\n    alerts(["Alert"])\n  end')
    edit(session, path, "grouped", nested, "Columns")

    session.click(*ALERT)
    session.observe("selected", ["Alert", "Span"])
    session.click(977, 204)
    session.observe("source", ["columns", "style", "worker"])


def exercise(session, root):
    path = root / FIXTURE.name
    session.observe("folder", [])
    session.click(434, 269)
    session.key("Home")
    session.key("Return")
    grid(session, "grid")
    session.click(*ALERT)
    session.key("Left")
    session.key("Right")
    session.key("F2")
    session.observe("keyboard-edit", ["Block label", "Alert"])
    session.key("Escape")
    grid(session, "dismissed")
    save_exact(session, path, SOURCE, "Escape dismissed the draft without leaving the editor")
    layout(session, path)
    connections(session, path)
    properties(session, path)


def main():
    args = application_arguments(__doc__, Path("target/debug/clip-file-manager"))
    output, root = media_fixture_directory(args)
    (root / FIXTURE.name).write_bytes(SOURCE)
    return run_application_acceptance(args, output, root, exercise, "Mermaid block diagram")


if __name__ == "__main__":
    raise SystemExit(main())
