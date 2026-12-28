#!/usr/bin/env python3
"""Exercise native BlockDiag and ActDiag artwork, source edits and one-step Undo.

Use a separate --output-dir per example and appearance in the private 1280×800
Files harness. The shared smoke script also exercises the structural canvas.
"""
from pathlib import Path

from diagram_builder_acceptance import EXAMPLES, block_canvas
from diagram_history_acceptance import saved
from diagram_mermaid_acceptance import replace_field
from diagram_wireviz_wiring_acceptance import drag, held_drag, save_exact
from file_manager_acceptance import (
    application_arguments, media_fixture_directory, private, run_application_acceptance,
)


def checked(session, path, shot, expected, *words, structure=False):
    saved(session, path, shot, expected, words, marker="Matrix")
    session.key("z", "ctrl")
    original = (EXAMPLES / path.name).read_bytes()
    save_exact(session, path, original, "one Undo restores the full original source")
    if structure:
        session.click(126, 203)
    block_canvas(session, shot + "-undo")


def pipeline(session, path, source):
    # Target the caption above the dashed route rather than its line.
    session.click(462, 482)
    session.observe("02-caption", ["Connection", "invalid", "From"])
    with held_drag(session, (438, 498), (695, 500)):
        session.observe("03-reconnect", ["Connection", "From"], preserve_pointer=True)
    checked(session, path, "04-rewired", source.replace(b"parse -> rejected", b"preview -> rejected"),
            "Connection", "Preview", "invalid")

    session.click(306, 498)
    session.observe("05-chain", ["Split chain", "Shared caption"])
    session.click(876, 274)
    checked(session, path, "06-split", source.replace(b"parse -> preview;", b"parse;\n  parse -> preview;"),
            "Connection", "From", "To")

    session.click(306, 498)
    session.click(134, 237)
    session.observe("07-symbols", ["Decision", "Storage", "Actor", "Ellipse"])
    session.click(314, 281)
    replace_field(session, 251, 238, "Confirm")
    session.click(420, 237)
    inserted = (source.replace(b"source -> parse", b"source -> step1 -> parse")
                .replace(b"\n}\n", b'\n  step1 [label="Confirm", shape=diamond];\n}\n'))
    checked(session, path, "08-inserted", inserted, "Confirm", "Decision", "Connections")

    session.click(227, 498)
    session.key("c")
    session.observe("09-armed", ["Choose a destination"])
    for _ in range(3):
        session.key("Right")
    session.key("Return")
    checked(session, path, "10-connected", source.replace(b"\n}\n", b"\n  source -> preview;\n}\n"),
            "Connection", "Preview", "From")

    session.click(484, 203)
    drag(session, (691, 500), (462, 468))
    checked(session, path, "11-assigned", source.replace(b"  }\n", b"    preview;\n  }\n"),
            "Validation", "Connections")


def review(session, path, source):
    session.click(575, 357)
    session.observe("02-editor", ["Earlier", "Members"])
    session.key("F2")
    session.key("a", "ctrl")
    private.run_checked(["wtype", "-d", "25", "Copy desk", "-s", "180"], env=session.env)
    session.key("Return")
    checked(session, path, "03-renamed", source.replace(b'"Editor"', b'"Copy desk"'),
            "Copy desk", "Members")

    session.click(472, 498)
    session.observe("04-route", ["Split chain", "Insert"])
    replace_field(session, 220, 238, "Gate")
    session.click(388, 238)
    inserted = (source.replace(b"draft -> review", b"draft -> step1 -> review")
                .replace(b"    publish;", b'    publish;\n    step1 [label="Gate"];'))
    checked(session, path, "05-inserted", inserted, "Gate", "Author", "Connections")

    session.click(337, 203)
    with held_drag(session, (576, 545), (340, 551)):
        session.observe("06-drop-target", ["Turn off Assign"], preserve_pointer=True)
    moved = source.replace(b"    review;\n", b"").replace(
        b"    publish;", b"    publish;\n    review;")
    checked(session, path, "07-moved", moved, "Author", "Connections")
    session.click(337, 203)

    # Empty lanes do not appear in the rendered output. The editor switches
    # to Lanes so the newly created target can receive its first task.
    replace_field(session, 235, 239, "Operations")
    session.click(479, 239)
    lane = b'  lane lane1 {\n    label = "Operations";\n  }\n'
    checked(session, path, "08-added", source[:-2] + lane + b"}\n",
            "Operations", "Empty", "Members", structure=True)


def main():
    examples = {"pipeline": ("pipeline.blockdiag", pipeline), "review": ("review.actdiag", review)}
    args = application_arguments(
        __doc__, Path("target/debug/clip-file-manager"),
        lambda parser: parser.add_argument("--example", choices=examples, required=True))
    out, root = media_fixture_directory(args)
    name, exercise_example = examples[args.example]
    path = root / name
    source = (EXAMPLES / name).read_bytes()
    path.write_bytes(source)

    def exercise(session, _):
        session.observe("folder", [])
        session.click(434, 269)
        session.key("Home")
        session.key("Return")
        block_canvas(session, "01-artwork")
        exercise_example(session, path, source)
        assert path.read_bytes() == source

    return run_application_acceptance(args, out, root, exercise, f"Native {name}")


if __name__ == "__main__":
    raise SystemExit(main())
