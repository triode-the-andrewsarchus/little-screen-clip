#!/usr/bin/env python3
"""Check metadata-only entries and caller-dependent paths on a private desktop."""
from pathlib import Path

from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance,
)


def exercise(session, root):
    session.observe("01-strips", ["a-boot", "Kernel boot parameters", "metadata only"])
    session.hide_shelf()
    session.observe("02-folder", ["a-boot", "b-memory", "c-settings", "d-caller"])
    session.open_preview_strip("02-folder", "a-boot")
    session.observe("03-boot", ["Kernel boot parameters", "Contents were not read", "File mode",
                                "Owner", "Group", "Others", "Explore kernel reports"])
    x, y = session.word("03-boot", "Explore", tree=True, minimum_y=215)
    session.click(x + 6, y)
    session.observe("04-reports", ["Processes and kernel reports", "Available RAM",
                                   "Kernel registrations", "Back in inspector"])
    session.click(*session.word("04-reports", "Back", minimum_y=90))
    session.observe("05-return", ["Kernel boot parameters", "Metadata only"])
    session.key("Escape")
    session.observe("06-folder", ["b-memory", "c-settings"])
    session.open_preview_strip("06-folder", "b-memory")
    session.observe("07-memory", ["Virtual memory counters", "Contents were not read",
                                   "Explore NUMA nodes", "File mode"])
    session.key("Escape")
    session.observe("08-folder", ["c-settings", "d-caller"])
    session.open_preview_strip("08-folder", "c-settings")
    session.observe("09-setting", ["Core kernel settings", "sysctl", "Inspect kernel",
                                    "Contents were not read", "File mode"])
    session.key("Escape")
    session.observe("10-folder", ["c-settings", "d-caller"])
    session.open_preview_strip("10-folder", "d-caller")
    session.observe("11-caller", [f"PID {session.process.pid}", "thread counts", "Metadata only",
                                   "Contents were not read", "Inspect"])
    session.key("Escape")
    session.observe("12-return", ["a-boot", "c-settings", "d-caller", "notes.txt"])


def main():
    args = application_arguments(__doc__, Path("target/release/clip-file-manager"))
    output, root = media_fixture_directory(args)
    (root / "a-boot").symlink_to("/proc/cmdline")
    (root / "b-memory").symlink_to("/proc/vmstat")
    (root / "c-settings").symlink_to("/proc/sys/kernel/hostname")
    (root / "d-caller").symlink_to("/proc/self/status")
    (root / "notes.txt").write_text("Only metadata is shown for these kernel entries.\n")
    return run_application_acceptance(args, output, root, exercise, "protected procfs entries")


if __name__ == "__main__":
    raise SystemExit(main())
