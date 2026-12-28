#!/usr/bin/env python3
"""Exercise native Mermaid flowchart editing on the private Wayland desktop.

Run once with --appearance light and once with --appearance dark, using distinct
--output-dir paths. Screenshots show real rendered nodes and native controls;
saved fixture bytes prove every edit and exact shared-session undo.
"""
from pathlib import Path

from functools import partial

from diagram_vector_acceptance import color_bounds as artwork_bounds
from diagram_wireviz_wiring_acceptance import drag
from file_manager_acceptance import (
    application_arguments,
    media_fixture_directory,
    private,
    run_application_acceptance,
    wait_for,
)

# Exclude the inspector. Its color picker includes the same fill shades.
color_bounds = partial(artwork_bounds, right=893)
SOURCE = (Path(__file__).resolve().parents[1] /
          "docs/examples/diagrams/mermaid-editor.mermaid").read_bytes()
SEQUENCE = b"sequenceDiagram\n  participant Dana\n  participant Eli\n  Dana->>Eli: Hello\n"


def control(session, shot, word, **options):
    point = session.word(shot, word, required=False, **options)
    if point is None:
        point = session.word(shot, word, tree=True, **options)
    session.click(point[0] + 4, point[1])


def open_fixture(session, name, shot):
    session.observe(shot + "-folder", [name])
    control(session, shot + "-folder", name)
    session.key("Return")


def canvas_observation(session, name, expected):
    """Wait for colored canonical SVG artwork, rather than source text matches."""
    # Fit once, including immediately after Save while rendering may be pending.
    # Production retains that request until current-source geometry arrives.
    session.click(318, 162)  # Fit, after the shared zoom pair
    def rendered():
        session.observe(name, ["Flowchart editor"], timeout_seconds=45)
        try:
            color_bounds(session.output / f"{name}.png")
            color_bounds(session.output / f"{name}.png", (211, 249, 216))
        except AssertionError:
            return False
        session.observe(name, ["Flowchart editor", *expected], timeout_seconds=45)
        return True
    wait_for(rendered, "both authored Mermaid nodes rendered on the native canvas")


def select_blue_node(session, shot):
    bounds, _ = color_bounds(session.output / f"{shot}.png")
    session.click((bounds[0] + bounds[2]) // 2, (bounds[1] + bounds[3]) // 2)


def replace_field(session, x, y, text):
    session.click(x, y)
    session.key("a", "ctrl")
    private.run_checked(["wtype", "-d", "26", text, "-s", "180"], env=session.env)


def start_example(session, shot, name, gallery="New Mermaid"):
    """Choose a starter by name, independent of card order and window size."""
    session.observe(shot, [gallery], timeout_seconds=45)
    session.key("f", "ctrl")
    private.run_checked(["wtype", "-d", "26", name, "-s", "180"], env=session.env)
    session.key("Return")


def save_exact(session, path, expected, reason):
    session.key("s", "ctrl")
    wait_for(lambda: path.read_bytes() == expected, reason)


def run_example_acceptance(description, example, source, edits, started, *, view="Rendered"):
    """Open one owned Mermaid fixture or create it from a blank document."""
    args = application_arguments(
        description, Path("target/debug/clip-file-manager"),
        lambda parser: parser.add_argument("--starter", action="store_true"),
    )
    output, root = media_fixture_directory(args)
    path = root / "example.mermaid"
    path.write_bytes(b"" if args.starter else source)

    def check(session, _):
        session.observe("folder", [])
        session.click(430, 265)
        session.key("Home")
        session.key("Return")
        if args.starter:
            start_example(session, "01-blank", example)
            save_exact(session, path, source, f"{example} produces its repository fixture")
            session.observe("started", [view, *started], timeout_seconds=45)
            session.key("z", "ctrl")
            save_exact(session, path, b"", "Undo restores the empty document")
            session.observe("empty-again", ["New Mermaid"])
        else:
            edits(session, path)
        session.key("Escape")
        session.observe("folder-return", ["Folder previews"])

    return run_application_acceptance(args, output, root, check, f"Mermaid {example}")


def undo_exact(session, path, expected, reason):
    # An actual canvas click gives the shared session undo ownership rather
    # than undoing text typed into the inspector's local label field.
    session.click(430, 300)
    session.key("z", "ctrl")
    save_exact(session, path, expected, reason)


def label_edit(session, path):
    select_blue_node(session, "02-canvas")
    session.observe("03-node-selected", ["Shape", "Apply label", "Connection label"])
    _, y = session.word("03-node-selected", "Label", minimum_y=300)
    replace_field(session, 1040, y + 28, "Plan")
    session.observe("04-label-entered", ["Plan", "Apply label"])
    control(session, "04-label-entered", "Apply", minimum_y=300)
    changed = SOURCE.replace(b'["Prepare"]', b'["Plan"]', 1)
    # Saving immediately after acceptance exercises the existing deferred save
    # path while the source-preserving edit is running on its bounded worker.
    save_exact(session, path, changed, "canvas label edit reaches guarded Save")
    canvas_observation(session, "05-label-saved", ["Plan", "Publish"])
    undo_exact(session, path, SOURCE, "Undo restores all original Mermaid bytes")
    canvas_observation(session, "06-label-undone", ["Prepare", "Publish"])


def add_and_connect(session, path):
    # Source is hidden, so the Add step inspector is on the right of the full
    # native canvas in the harness's fixed 1280 x 800 client.
    _, y = session.word("06-label-undone", "step", minimum_y=180)
    replace_field(session, 1040, y + 27, "Review")
    session.click(430, 300)  # Remove the text caret before OCR of the entered label.
    session.observe("07-add-ready", ["Review", "Add step"])
    # Light-theme OCR omits this bordered button even in the inspector crop;
    # the screenshot records the visible control and saved bytes prove its action.
    session.click(941, 308)
    added = SOURCE + b'node_1["Review"];\n'
    save_exact(session, path, added, "Add node appends one ordinary Mermaid declaration")
    canvas_observation(session, "08-node-added", ["Review", "Publish"])

    select_blue_node(session, "08-node-added")
    session.observe("09-connect-source", ["Connection label"])
    control(session, "09-connect-source", "Connect", minimum_y=400)
    session.observe("10-connect-destination", ["Connect from prepare"])
    control(session, "10-connect-destination", "Review", minimum_y=300)
    connected = added + b"prepare --> node_1;\n"
    save_exact(session, path, connected, "canvas destination creates a real source connection")
    canvas_observation(session, "11-connected", ["Prepare", "Review", "Publish"])
    undo_exact(session, path, added, "connection Undo preserves the added node and original source")
    canvas_observation(session, "12-connection-undone", ["Review", "Publish"])
    undo_exact(session, path, SOURCE, "node Undo restores exact original source bytes")
    canvas_observation(session, "13-original-restored", ["Prepare", "Publish"])


def drag_connection(session, path):
    shot = session.output / "13-original-restored.png"
    left, _ = color_bounds(shot)
    right, _ = color_bounds(shot, (211, 249, 216))

    def center(bounds):
        return ((bounds[0] + bounds[2]) // 2, (bounds[1] + bounds[3]) // 2)

    drag(session, center(right), center(left))
    save_exact(session, path, SOURCE + b"publish --> prepare;\n", "drag links the two rendered nodes")
    canvas_observation(session, "14-reverse-link", ["Publish", "Prepare"])
    undo_exact(session, path, SOURCE, "one undo removes the dragged connection")


def sequence_editor(session, root):
    session.click(1120, 71)
    path = root / "b-sequence.mermaid"
    open_fixture(session, path.name, "15")
    session.observe("16-timeline", ["Dana", "Eli", "Hello"], timeout_seconds=45)
    # Inspecting a second participant must not create a message. Drag the
    # sender header to the receiver to send explicitly.
    eli, dana = (651, 295), (306, 295)
    session.click(*eli)
    session.click(*dana)
    session.observe("16-inspected", ["Dana", "Send from here"])
    drag(session, eli, dana)
    save_exact(session, path, SEQUENCE + b"    Eli->>Dana: Message\n", "timeline appends a real message")
    session.observe("17-message", ["Dana", "Eli", "Message"])
    drag(session, (437, 352), (437, 410))
    reordered = SEQUENCE.replace(b"  Dana->>", b"    Eli->>Dana: Message\n  Dana->>")
    save_exact(session, path, reordered, "dragging a message moves the whole statement")
    undo_exact(session, path, SEQUENCE + b"    Eli->>Dana: Message\n", "one undo restores order")
    undo_exact(session, path, SEQUENCE, "timeline undo restores sequence source")
    session.click(336, 162)  # Highlighted source beside the preview
    session.observe("18-source", ["sequenceDiagram", "Hello"])
    changed = SEQUENCE.replace(b"Hello", b"Welcome")
    replace_field(session, 200, 214, changed.decode())
    save_exact(session, path, changed, "sequence source remains editable")
    session.observe("19-source-edit", ["Welcome"])
    session.click(215, 162)
    session.observe("20-timeline", ["Welcome", "Dana", "Eli"])
    undo_exact(session, path, SEQUENCE, "timeline shares source undo")


def exercise(session, root):
    path = root / "a-flowchart.mermaid"
    open_fixture(session, path.name, "00")
    session.observe("01-flowchart", ["Flowchart editor", "Prepare", "Publish"], timeout_seconds=45)
    canvas_observation(session, "02-canvas", ["Prepare", "Publish"])
    label_edit(session, path)
    add_and_connect(session, path)
    drag_connection(session, path)
    sequence_editor(session, root)
    assert path.read_bytes() == SOURCE
    assert (root / "b-sequence.mermaid").read_bytes() == SEQUENCE

    session.click(1120, 71)
    blank = root / "c-empty.mermaid"
    open_fixture(session, blank.name, "21")
    start_example(session, "22-examples", "Flowchart")
    save_exact(session, blank, SOURCE, "keyboard selection starts a flowchart")
    canvas_observation(session, "23-created", ["Prepare", "Publish"])
    undo_exact(session, blank, b"", "Undo restores the original empty draft")
    session.observe("24-examples", ["New Mermaid", "Flowchart", "Journey"])


def main():
    args = application_arguments(__doc__, Path("target/debug/clip-file-manager"))
    output, root = media_fixture_directory(args)
    (root / "a-flowchart.mermaid").write_bytes(SOURCE)
    (root / "b-sequence.mermaid").write_bytes(SEQUENCE)
    (root / "c-empty.mermaid").write_bytes(b"")
    return run_application_acceptance(args, output, root, exercise,
                                      "native Mermaid flowchart canvas and sequence timeline")


if __name__ == "__main__":
    raise SystemExit(main())
