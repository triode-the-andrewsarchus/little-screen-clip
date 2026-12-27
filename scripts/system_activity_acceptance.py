#!/usr/bin/env python3
"""Check live, bounded activity reports in the private Files desktop."""
from pathlib import Path

from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance,
)


def inspect(session, observation, name):
    x, y = session.word(observation, name)
    session.click(x + 32, y + 55)


def exercise(session, root):
    session.observe("01-strips", ["a-stat", "CPU busy", "Runnable tasks"])
    session.hide_shelf()
    session.observe("02-mixed", ["a-stat", "notes.txt", "CPU activity"])
    inspect(session, "02-mixed", "a-stat")
    session.observe("03-scheduler", ["CPU busy", "Logical CPUs", "Runnable tasks", "Waiting for"])
    session.observe("04-interval", ["Last interval", "Logical CPUs", "Tasks created"])
    session.filter_inspector("CPU 0")
    session.observe("05-ticks", ["CPU 0", "Clock ticks since boot", "procfs CPU ticks", "Raw", "Soft interrupts"])
    session.key("Escape")
    session.observe("06-reset", ["Logical CPUs", "CPU busy"])
    session.key("Escape")
    session.observe("07-back", ["a-stat", "b-disks", "c-sizes", "notes.txt"])
    inspect(session, "07-back", "b-disks")
    session.observe("08-disk-activity", ["Disk activity", "Throughput", "Counter totals",
                                          "device rows", "Busiest first", "in flight"])
    session.observe("09-rates", ["Read and write rates", "last interval", "Explore block devices",
                                  "Top read rate", "Top write rate"])
    session.click(*session.word("09-rates", "Counter", tree=True, minimum_y=220))
    session.observe("10-counters", ["Cumulative bytes", "Counter totals", "Fields"])
    session.click(*session.word("10-counters", "Fields", minimum_y=295))
    session.observe("11-disk-row", ["Completed requests", "Reads", "Writes", "procfs diskstats", "Raw"])
    session.key("Escape")
    session.observe("12-unfiltered", ["Busiest first", "Throughput"])
    session.key("Escape")
    session.observe("13-devices", ["b-disks", "c-sizes"])
    inspect(session, "13-devices", "c-sizes")
    session.observe("14-sizes", ["Reported capacity", "Largest first", "Largest row", "Explore block devices"])
    session.key("Escape")
    session.observe("15-final", ["a-stat", "b-disks", "c-sizes", "notes.txt"])


def main():
    args = application_arguments(__doc__, Path("target/release/clip-file-manager"))
    output, root = media_fixture_directory(args)
    (root / "a-stat").symlink_to("/proc/stat")
    (root / "b-disks").symlink_to("/proc/diskstats")
    (root / "c-sizes").symlink_to("/proc/partitions")
    (root / "notes.txt").write_text("Ordinary file beside kernel reports.\n")
    return run_application_acceptance(args, output, root, exercise, "live procfs reports")


if __name__ == "__main__":
    raise SystemExit(main())
