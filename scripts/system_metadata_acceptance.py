#!/usr/bin/env python3
"""Check protected entries, kernel identity and caller-dependent paths in private Files."""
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
                                   "Kernel registrations", "Running kernel", "Back in inspector"])
    session.click(*session.word("04-reports", "Running"))
    session.observe("04a-kernel", ["Running kernel", "Kernel release", "Kernel build", "Machine",
                                   "Kernel name", "through uname", "System uptime", "Back in inspector"])
    session.click(*session.word("04a-kernel", "Back", minimum_y=90))
    session.observe("04b-reports", ["Processes and kernel reports", "Running kernel"])
    session.click(*session.word("04b-reports", "Back", minimum_y=90))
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
    session.observe("12-return", ["a-boot", "c-settings", "d-caller"])
    if (root / "e-release").is_symlink():
        session.scroll_to_visible("13-release", ["e-release", "Kernel release", "uname", "notes.txt"], attempts=5)
        session.open_preview_strip("13-release", "e-release")
        session.observe("14-release", ["Kernel release", "Kernel build", "Machine", "through uname"])
        session.key("Escape")
        session.observe("15-final", ["e-release", "notes.txt"])


def main():
    args = application_arguments(__doc__, Path("target/release/clip-file-manager"))
    output, root = media_fixture_directory(args)
    (root / "a-boot").symlink_to("/proc/cmdline")
    (root / "b-memory").symlink_to("/proc/vmstat")
    (root / "c-settings").symlink_to("/proc/sys/kernel/hostname")
    (root / "d-caller").symlink_to("/proc/self/status")
    release = Path("/proc/sys/kernel/osrelease")
    if release.is_file():
        (root / "e-release").symlink_to(release)
    (root / "notes.txt").write_text("These procfs files stay closed during inspection.\n")
    return run_application_acceptance(args, output, root, exercise, "protected procfs entries")


if __name__ == "__main__":
    raise SystemExit(main())
