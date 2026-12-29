#!/usr/bin/env python3
"""Exercise Mermaid mind maps in private Files at 1280×800.

Run each --example with a separate --output-dir. The source fixture is always
copied and every accepted change is saved, undone and checked byte for byte.
"""
from diagram_builder_acceptance import find, run_editor_cases, write_text
from diagram_history_acceptance import saved
from diagram_schema_acceptance import artwork
from diagram_wireviz_wiring_acceptance import held_drag, save_exact
from file_manager_acceptance import wait_for

INSPECT = (594, 419)
EDIT = (325, 479)
BRANCH = b"    Inspect\n      Preview\n      Compare\n"
EDIT_BRANCH = b"    Edit\n      Annotate\n      Export\n"


def ready(session, name):
    # The central topic has a distinctive blue fill in the pinned renderer.
    # Restrict the check to the actual preview, excluding the editable map.
    def rendered():
        session.observe(name, ["Rendered", "Find a topic"])
        return artwork(session.output / f"{name}.png", (0, 0, 236), 200,
                       (838, 524, 1180, 750))

    wait_for(rendered, f"{name} has a rendered mind map", timeout_seconds=35)


def undo(session, path, name, source):
    session.key("z", "ctrl")
    save_exact(session, path, source, f"Undo restores the original bytes after {name}")
    ready(session, name + "-undo")


def build(session, path):
    source = path.read_bytes()
    ready(session, "01-map")
    session.click(*INSPECT)
    session.observe("02-selected", ["Fold branches", "Annotate", "Export"])
    session.click(647, 405)  # Direct plus handle
    session.observe("03-tiles", ["Child of Inspect", "Cloud", "Cancel"])
    session.key("Escape")
    session.key("Tab")
    session.observe("04-add", ["Child of Inspect", "Hex", "Cancel"])
    session.click(771, 551)  # Box
    write_text(session, "Beta")
    session.key("Return", "shift")
    session.observe("05-continue", ["Sibling after Beta", "Cancel"])
    write_text(session, "Gamma")
    session.key("Return")
    first = source.replace(BRANCH, BRANCH + b"      [Beta]\n")
    both = first.replace(b"      [Beta]\n", b"      [Beta]\n      [Gamma]\n")
    saved(session, path, "06-boxes", both, ["12 topics"])
    undo(session, path, "06-second", first)
    undo(session, path, "06-first", source)

    session.click(*INSPECT)
    session.key("Delete")
    session.observe("07-confirm", ["entire branch", "Cancel"])
    session.click(597, 525)
    saved(session, path, "08-pruned", source.replace(BRANCH, b""), ["7 topics"])
    undo(session, path, "08-pruned", source)


def navigate(session, path):
    source = path.read_bytes()
    ready(session, "01-map")
    session.click(*INSPECT)
    session.key("space")
    session.observe("02-folded", ["Expand all"])
    session.key("f", "ctrl")
    write_text(session, "ar")
    session.observe("03-search", ["Clear", "Share"])
    session.key("Down")  # The first match, Compare, is folded.
    session.key("Down")  # Move past Share to Clipboard.
    session.key("Return")
    session.key("F2")
    session.observe("04-rename", ["Rename topic", "Cancel"])
    write_text(session, "Pinboard")
    session.key("Return")
    saved(session, path, "05-found", source.replace(b"Clipboard", b"Pinboard"), ["Expand all"])
    undo(session, path, "05-found", source)

    session.click(*INSPECT)
    session.key("space")
    find(session, "Compare")
    session.observe("06-revealed", ["Fold branches", "Compare"])
    session.key("Left")
    session.key("Down", "ctrl")
    reordered = source.replace(BRANCH + EDIT_BRANCH, EDIT_BRANCH + BRANCH)
    saved(session, path, "07-reordered", reordered, ["Inspect"])
    undo(session, path, "07-reordered", source)

    with held_drag(session, INSPECT, EDIT):
        session.observe("08-drop-target", ["Move Inspect"], preserve_pointer=True)
        session.key("Escape")
    session.key("s", "ctrl")
    assert path.read_bytes() == source
    find(session, "Compare")
    session.key("Tab", "shift")
    lifted = source.replace(b"      Compare", b"    Compare")
    saved(session, path, "09-outdent", lifted, ["Compare"])
    undo(session, path, "09-outdent", source)


def field(session, path):
    source = path.read_bytes()
    ready(session, "01-field")
    session.click(520, 204)  # Collapse all top-level branches
    session.observe("02-summary", ["Expand all"])
    find(session, "coast")  # Authored ID, underneath a closed branch
    session.key("f")
    session.observe("03-focused", ["Shore birds", "Tide pools", "Whole map"])
    session.click(965, 204)  # Topic
    session.observe("04-details", ["ID coast", "Class", "Parent"])
    session.click(922, 275)
    session.observe("05-shapes", ["Burst", "Hex"])
    session.click(810, 389)
    changed = source.replace(b'coast["Inlet (east)"]', b'coast{{"Inlet (east)"}}')
    saved(session, path, "06-hex", changed, ["ID coast", "Hex"])
    session.key("Escape")
    session.observe("07-overview", ["Focus branch", "Expand all"])
    undo(session, path, "07-overview", source)

    find(session, "journal")
    session.key("F2")
    session.observe("08-protected", ["rich labels", "Source"])
    session.key("s", "ctrl")
    assert path.read_bytes() == source


CASES = {
    "build": ("ideas.mermaid", build),
    "navigate": ("ideas.mermaid", navigate),
    "field": ("field-study.mermaid", field),
}


if __name__ == "__main__":
    raise SystemExit(run_editor_cases(__doc__, "Mind map", CASES,
                                      ["Find a topic", "Drag a branch"],
                                      return_to_folder=False))
