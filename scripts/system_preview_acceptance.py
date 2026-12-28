#!/usr/bin/env python3
"""Exercise read-only system inspection on the private Weston/Niri desktop."""
from pathlib import Path
import subprocess
import time
import ui_acceptance_capture as private

from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance,
)


def fixtures(root):
    # References only: no device opens or kernel writes manufacture fixtures.
    (root / "a-network").symlink_to("/sys/class/net/lo", target_is_directory=True)
    (root / "b-null").symlink_to("/dev/null")
    (root / "c-kernel").symlink_to("/proc/uptime")
    (root / "d-notes.txt").write_text("Ordinary text remains readable.\n" * 20)


def exercise(session, root):
    session.observe("01-ready", ["a-network", "b-null", "Carrier Up"])
    session.hide_shelf()
    session.observe("01-mixed", ["a-network", "b-null", "d-notes.txt", "Carrier Up"])
    # Modifier clicks on system preview icons must select, not inspect/open.
    x, y = session.word("01-mixed", "a-network")
    session.click(x + 30, y)
    session.observe("01a-first-selected", ["1 Folder", "a-network", "b-null"])
    for modifier, source, target, count in [
        ("ctrl", "01a-first-selected", "b-null", "Selection: 1 folder | 1 file"),
        ("shift", "01a-first-selected", "c-kernel", "Selection: 1 folder | 2 files"),
    ]:
        # Reset the range anchor so Shift spans the directory and both nodes.
        if modifier == "shift":
            x, y = session.word("01b-ctrl-selected", "a-network")
            session.click(x + 30, y)
        x, y = session.word(source, target)
        modifier_process = subprocess.Popen(
            ["wtype", "-M", modifier, "-s", "1200", "-m", modifier], env=session.env)
        try:
            time.sleep(.15)
            session.click(x + 32, y + 55)
        finally:
            modifier_process.wait(timeout=3)
        session.observe("01b-ctrl-selected" if modifier == "ctrl" else "01c-shift-selected",
                        [count, "a-network", "b-null", "c-kernel"])
    x, y = session.word("01-mixed", "a-network")
    session.click(x + 30, y, delay=.03)
    session.click(x + 30, y)
    session.observe("02-directory-navigation", ["/sys/devices/virtual/net/lo", "queues"])
    session.key("Left", "alt")
    session.observe("03-browser-back", ["a-network", "b-null"])
    x, y = session.word("03-browser-back", "a-network")
    session.click(x + 32, y + 55)
    session.observe("04-network-inspector", ["Network interface", "Namespace view", "Operational state"])
    session.click(*session.word("04-network-inspector", "Pause"))
    session.observe("04a-paused", ["Paused", "Resume"])
    session.filter_inspector("carrier")
    text = session.observe("04a-filter", ["Carrier", "Clear", "Up"])
    assert "Operational state" not in text, "unmatched fields must be hidden"
    session.click(*session.word("04a-filter", "Sources"))
    session.observe("04a-source", ["Raw", "documented sysfs attribute", "generation"])
    session.key("Escape")
    session.observe("04a-reset", ["Operational state", "Resume", "Network interface"])
    session.click(*session.word("04a-reset", "Resume"))
    session.observe("04b-relationships", ["Related kernel objects", "Browse folder", "Pause"])
    # Drag the link itself without a preliminary click (which would navigate).
    # The sidebar can start alongside the first reading. Match the singular
    # link label, distinct from the heading and the interface description.
    x, y = session.word("04b-relationships", "object")
    private.run_checked([str(session.pointer), "drag", "1280", "800",
                         str(x + 12), str(y), "120", "70"], env=session.env)
    session.observe("04c-drag-cancel", ["Network interface", "Related kernel objects", "Browse folder"])
    protocol = (session.output / "files.log").read_text()
    assert 'offer("text/uri-list")' in protocol, "relationship must offer native file references"
    assert 'set_actions(1)' in protocol, "relationship drag must advertise Copy only"
    x, y = session.word("04c-drag-cancel", "Browse")
    session.click(x + 15, y)
    session.observe("05-browse-relationship", ["/sys/devices/virtual/net/lo", "queues"])
    session.key("Left", "alt")
    session.observe("06-browser-history", ["a-network", "b-null"])
    x, y = session.word("06-browser-history", "b-null")
    session.click(x + 25, y)
    session.key("Return")
    session.observe("07-pseudo-device", ["Null device", "Interface semantics", "Discard sink", "Unverified", "Back to folder"])
    session.key("Escape")
    session.observe("08-return", ["a-network", "b-null"])
    session.key("Down")
    session.key("Return")
    session.observe("09-uptime", ["System uptime", "Time since boot", "Estimated boot", "Explore CPU topology"])
    session.click(*session.word("09-uptime", "Explore", tree=True, minimum_y=220))
    session.observe("09a-explore", ["CPU membership", "Online CPUs", "Back in inspector"])
    session.click(*session.word("09a-explore", "Back", minimum_y=90))
    session.observe("09b-report", ["Time since boot", "Idle time", "Explore CPU topology"])
    session.key("Escape")
    session.observe("10-ordinary-return", ["d-notes.txt"])
    x, y = session.word("10-ordinary-return", "d-notes.txt")
    session.click(x + 25, y)
    session.key("Return")
    session.observe("11-ordinary-text", ["Ordinary text remains readable", "Edit"])
    session.key("Escape")
    session.observe("12-final-folder", ["a-network", "b-null"])


def main():
    args = application_arguments(__doc__, Path("target/release/clip-file-manager"))
    output, root = media_fixture_directory(args)
    fixtures(root)
    return run_application_acceptance(
        args, output, root, exercise, "system inspector navigation and reference dragging",
        prepare_environment=lambda env, _: env.update(WAYLAND_DEBUG="client"))


if __name__ == "__main__":
    raise SystemExit(main())
