#!/usr/bin/env python3
"""Check bounded kernel inventory views on the private Files desktop."""
from pathlib import Path

from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance,
)


def exercise(session, root):
    session.observe("01-strips", ["a-processors", "Logical CPUs shown"])
    session.hide_shelf()
    session.observe("02-mixed", ["a-processors", "notes.txt"])
    session.open_preview_strip("02-mixed", "a-processors")
    text = session.observe("03-processors", ["Processor information", "Logical CPUs shown",
                                             "Explore CPU topology"])
    if "Common flags" in text:
        x, y = session.word("03-processors", "flags", minimum_y=372)
        session.click(x + 3, y)
        session.observe("03a-features", ["Flags on every shown CPU", "Common flags", "Clear"])
        session.click(*session.word("03a-features", "Sources"))
        session.observe("03a-sources", ["procfs cpuinfo", "generation"])
        session.key("Escape")
        session.observe("03b-cores", ["Processor information", "Logical CPUs shown"])
    session.key("Escape")
    session.observe("04-return", ["a-processors", "b-devices", "c-filesystems"])
    session.open_preview_strip("04-return", "b-devices")
    session.observe("05-majors", ["Registered device majors", "Character devices",
                                  "Block devices", "Sort by name", "Look up device numbers"])
    x, y = session.word("05-majors", "Block", minimum_y=225)
    session.click(x + 5, y)
    session.observe("05a-block", ["Block devices", "Look up device numbers"])
    session.key("Escape")
    session.observe("06-return", ["b-devices", "c-filesystems"])
    session.open_preview_strip("06-return", "c-filesystems")
    session.observe("07-filesystems", ["Filesystem types", "No block device", "Device-backed",
                                       "Explore filesystem interfaces", "sysfs"])
    session.filter_inspector("sysfs")
    session.observe("07a-sysfs", ["sysfs", "no block device required", "Clear"])
    session.key("Escape")
    session.observe("07b-reset", ["No block device", "Device-backed"])
    session.key("Escape")
    session.observe("08-return", ["a-processors", "c-filesystems", "notes.txt"])
    if (root / "d-modules").exists():
        session.open_preview_strip("08-return", "d-modules")
        modules = session.observe(
            "09-modules", ["Loaded kernel modules", "Explore kernel modules"],
            expected_any=["Most references", "No loaded modules reported"],
        )
        if "no loaded modules reported" in modules.lower():
            session.key("Escape")
            session.observe("10-folder", ["a-processors", "d-modules", "notes.txt"])
            return
        for caption in ["Modules shown", "Reported size", "Largest module"]:
            if caption.lower() not in " ".join(modules.lower().split()):
                raise RuntimeError(f"Missing module summary: {caption}")
        # Reference counts and the order of the rows can change between frames.
        # Keep the same observation for sorting, expansion and both links.
        session.click(*session.word("09-modules", "Pause"))
        session.observe("09-static", ["Resume", "Modules shown", "Most references"])
        x, y = session.word("09-static", "Most", tree=True, minimum_y=246)
        session.click(x + 4, y)
        session.observe("09a-references", ["Order", "Largest", "refs", "Live"])
        users = session.word("09a-references", "Users", required=False, minimum_y=350)
        if users:
            session.click(users[0] + 4, users[1])
            session.observe("09b-users", ["Used by", "Show fields"])
            x, y = session.word("09b-users", "Show", tree=True, minimum_y=350)
            session.click(x + 4, y)
            session.observe("09c-fields", ["Clear", "References", "Used by"])
            session.key("Escape")
            session.observe("09d-reset", ["Modules shown", "Order"])
            # The first column on the same row is its verified module link.
            order_x, _ = session.word("09d-reset", "Order", tree=True, minimum_y=240)
            session.click(order_x + 5, users[1])
            session.observe("09e-module", ["Kernel module object", "Back in inspector"])
            session.click(*session.word("09e-module", "Back", minimum_y=90))
            session.observe("09f-return", ["Loaded kernel modules", "Modules shown"])
        session.key("Escape")
        session.observe("10-folder", ["a-processors", "d-modules", "notes.txt"])


def main():
    args = application_arguments(__doc__, Path("target/release/clip-file-manager"))
    output, root = media_fixture_directory(args)
    (root / "a-processors").symlink_to("/proc/cpuinfo")
    (root / "b-devices").symlink_to("/proc/devices")
    (root / "c-filesystems").symlink_to("/proc/filesystems")
    if Path("/proc/modules").is_file():
        (root / "d-modules").symlink_to("/proc/modules")
    (root / "notes.txt").write_text("Ordinary file beside fixed kernel reports.\n")
    return run_application_acceptance(args, output, root, exercise, "kernel inventories")


if __name__ == "__main__":
    raise SystemExit(main())
