#!/usr/bin/env python3
"""Exercise Mermaid Git history in the private 1280×800 Files harness."""
from pathlib import Path
import subprocess
import time

from diagram_builder_acceptance import EXAMPLES
from diagram_mermaid_acceptance import replace_field
from diagram_wireviz_wiring_acceptance import drag, held_drag, save_exact
from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance, wait_for,
)

FIXTURE = EXAMPLES / "changes.mermaid"
SOURCE = FIXTURE.read_bytes()
EDITOR = (184, 480)
MAIN = (617, 370)
FOCUS = (535, 588)


def saved(session, path, name, expected, visible, *, marker="Rendered"):
    # Rendering validates the complete proposal before Save is enabled.
    # Only the previous or final source may reach the disposable file.
    previous = path.read_bytes()
    assert previous != expected

    def ready():
        current = path.read_bytes()
        if current == expected:
            return True
        assert current == previous, (name, expected, current)
        session.key("s", "ctrl")
        return False

    wait_for(ready, f"{name} reaches guarded Save", timeout_seconds=30)
    session.observe(name, [marker, *visible])


def undo(session, path, name, expected=SOURCE):
    session.key("z", "ctrl")
    save_exact(session, path, expected, f"one Undo restores the exact bytes before {name}")
    session.observe(name + "-undone", ["Release branches", "Rendered"])


def gestures(session, path):
    with held_drag(session, EDITOR, MAIN):
        session.observe("02-merge-target", ["Merge editor into main"], preserve_pointer=True)
        session.key("Escape")
        session.observe("03-cancelled", ["Drag a branch name"], preserve_pointer=True)
    drag(session, EDITOR, MAIN)
    saved(session, path, "04-merged", SOURCE + b"    merge editor\n", ["Pick base"])
    undo(session, path, "04-merged")

    with held_drag(session, FOCUS, EDITOR):
        session.observe("05-pick-target", ["Focus onto editor"], preserve_pointer=True)
    picked = SOURCE + b'    checkout editor\n    cherry-pick id: "Focus"\n'
    saved(session, path, "06-picked", picked, ["Picked from"])
    undo(session, path, "06-picked")

    modifier = subprocess.Popen(
        ["wtype", "-M", "shift", "-s", "1800", "-m", "shift"], env=session.env)
    try:
        time.sleep(0.15)
        drag(session, EDITOR, FOCUS)
    finally:
        assert modifier.wait(timeout=5) == 0
    moved = SOURCE.replace(b"branch editor", b"branch editor order: 1")
    saved(session, path, "07-reordered", moved, ["Move lane"])
    undo(session, path, "07-reordered")


def edits(session, path):
    session.click(290, 372)  # Base
    session.click(330, 204)  # + Branch
    session.observe("08-fork", ["Branch from Base"])
    replace_field(session, 400, 264, "stable")
    session.key("Return")
    fork = SOURCE.replace(b"    branch editor", b"    branch stable\n    checkout main\n    branch editor")
    saved(session, path, "09-forked", fork + b"    checkout stable\n", ["stable", "Forked from"])
    undo(session, path, "09-forked")

    session.click(767, 480)  # editor lane plus
    commit = SOURCE + b'    checkout editor\n    commit id: "C7"\n'
    saved(session, path, "10-commit", commit, ["Commit message"])
    replace_field(session, 915, 243, "Polish")
    replace_field(session, 899, 347, "rc1")
    session.click(1023, 313)  # Highlight
    session.click(1065, 349)  # Apply
    changed = commit.replace(b'"C7"', b'"Polish" type: HIGHLIGHT tag: "rc1"')
    saved(session, path, "11-highlight", changed, ["Polish"])
    undo(session, path, "11-highlight", commit)
    undo(session, path, "10-commit")


def navigation(session, path):
    session.click(*FOCUS)
    session.key("Right")  # Next commit in time is Patch, a merge
    session.observe("12-parents", ["Pick base", "Parents"])
    session.click(1005, 382)  # Focus is the second immediate parent.
    session.click(956, 411)   # Pick onto editor via the inspector.
    picked = SOURCE + b'    checkout editor\n    cherry-pick id: "Patch" parent: "Focus"\n'
    saved(session, path, "13-pick-merge", picked, ["Picked from"])
    undo(session, path, "13-pick-merge")

    session.click(*EDITOR)
    replace_field(session, 919, 239, "author team")
    session.key("Return")
    saved(session, path, "14-rename", SOURCE.replace(b"editor", b'"author team"'), ["Move lane"])
    undo(session, path, "14-rename")

    session.click(504, 203)  # Render top to bottom
    saved(session, path, "15-vertical", SOURCE.replace(b"gitGraph", b"gitGraph TB:"), ["Output"])
    undo(session, path, "15-vertical")

    session.click(*MAIN)     # Patch
    session.click(993, 203)  # Line 11
    session.observe("16-source", ["gitGraph", "checkout main"])


def exercise(session, root):
    path = root / FIXTURE.name
    session.observe("00-folder", [])
    session.click(434, 269)
    session.key("Home")
    session.key("Return")
    session.observe("01-history", ["Release branches", "Merge into", "Rendered"], timeout_seconds=45)
    gestures(session, path)
    edits(session, path)
    navigation(session, path)


def main():
    args = application_arguments(__doc__, Path("target/debug/clip-file-manager"))
    out, root = media_fixture_directory(args)
    (root / FIXTURE.name).write_bytes(SOURCE)
    return run_application_acceptance(args, out, root, exercise, "Mermaid Git history")


if __name__ == "__main__":
    raise SystemExit(main())
