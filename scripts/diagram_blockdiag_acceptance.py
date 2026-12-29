#!/usr/bin/env python3
"""Exercise native BlockDiag and ActDiag artwork, source edits and one-step Undo.

Use a separate --output-dir per example and appearance in the private 1280×800
Files harness. The shared smoke script also exercises the structural canvas.
"""

from diagram_builder_acceptance import EXAMPLES, block_canvas, run_editor_cases
from diagram_history_acceptance import saved
from diagram_mermaid_acceptance import replace_field
from diagram_wireviz_wiring_acceptance import drag, held_drag, save_exact
from file_manager_acceptance import private


def checked(session, path, shot, expected, *words, structure=False):
    saved(session, path, shot, expected, words, marker="Matrix")
    session.key("z", "ctrl")
    original = (EXAMPLES / path.name).read_bytes()
    save_exact(session, path, original, "one Undo restores the full original source")
    if structure:
        session.click(126, 203)
    block_canvas(session, shot + "-undo")


def pipeline(session, path):
    source = path.read_bytes()
    block_canvas(session, "01-artwork")
    session.click(698, 205)
    session.click(805, 261)
    session.click(785, 333)
    session.observe("01-wide", ["Columns", "Rows", "Shadows"])
    session.click(718, 377)
    spaced = (source.replace(b"span_width = 96", b"span_width = 160")
              .replace(b"span_height = 100", b"span_height = 72")
              .replace(b"shadow_style = none", b"shadow_style = blur"))
    checked(session, path, "01-layout", spaced, "Spacing", "Validation")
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
    session.click(484, 203)

    # The structural canvas routes in semantic order. Both views must
    # produce the exact same edit with no change to the dashed style.
    session.click(211, 202)
    session.click(462, 491)
    session.observe("12-structure", ["Connection", "invalid", "end circle"])
    drag(session, (462, 452), (706, 488))
    checked(session, path, "13-rewired", source.replace(b"parse -> rejected", b"preview -> rejected"),
            "Connection", "Preview", "invalid", structure=True)


def review(session, path):
    source = path.read_bytes()
    block_canvas(session, "01-artwork")
    session.click(557, 205)
    session.click(605, 261)
    session.click(594, 333)
    session.observe("01-roomy", ["Columns", "Rows", "Shadows"])
    session.click(570, 377)
    layout = b"  span_width = 96;\n  span_height = 100;\n  shadow_style = none;\n"
    checked(session, path, "01-layout", source[:-2] + layout + b"}\n", "Spacing", "Author")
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


CASES = {
    "pipeline": ("pipeline.blockdiag", pipeline),
    "review": ("review.actdiag", review),
}


if __name__ == "__main__":
    raise SystemExit(run_editor_cases(__doc__, "BlockDiag", CASES, ["Matrix", "Outline"],
                                      return_to_folder=False))
