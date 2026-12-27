#!/usr/bin/env python3
"""Check bounded kernel inventory views on the private Files desktop."""
from pathlib import Path

from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance,
)


def inspect(session, observation, name):
    x, y = session.word(observation, name)
    session.click(x + 32, y + 55)


def exercise(session, root):
    session.observe("01-strips", ["a-processors", "Logical CPUs shown"])
    session.hide_shelf()
    session.observe("02-mixed", ["a-processors", "notes.txt"])
    inspect(session, "02-mixed", "a-processors")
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
    session.observe("04-return", ["a-processors", "notes.txt"])


def main():
    args = application_arguments(__doc__, Path("target/release/clip-file-manager"))
    output, root = media_fixture_directory(args)
    (root / "a-processors").symlink_to("/proc/cpuinfo")
    (root / "notes.txt").write_text("Ordinary file beside fixed kernel reports.\n")
    return run_application_acceptance(args, output, root, exercise, "kernel inventories")


if __name__ == "__main__":
    raise SystemExit(main())
