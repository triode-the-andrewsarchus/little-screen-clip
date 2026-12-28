#!/usr/bin/env python3
"""Explore fixed procfs reports in the private Weston/Niri desktop."""
from pathlib import Path

from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance,
)


def exercise(session, root):
    session.observe("01-reports", ["a-proc", "Available RAM", "Load"])
    session.hide_shelf()
    session.observe("02-mixed", ["a-proc", "c-memory", "d-load", "Runnable now"])
    session.open_preview_strip("02-mixed", "a-proc")
    session.observe("03-overview", ["Processes and kernel reports", "Total RAM",
                                    "Runnable tasks", "Memory and swap", "System load",
                                    "CPU and time", "Storage", "Kernel registrations", "Bar scale"])
    # The link goes to the actual report. The back stack should restore the index.
    session.click(*session.word("03-overview", "swap", tree=True, minimum_y=230))
    pressure = (root / "b-pressure").exists()
    expected = ["Available RAM", "Page cache", "Free swap", "Free RAM", "Memory categories", "In writeback"]
    if pressure:
        expected.extend(["Explore NUMA nodes", "Memory pressure"])
    session.observe("04-memory", expected)
    if pressure:
        # Follow an individual resource from the memory report, then restore
        # both layers of history after working with the selected field.
        location = (session.word("04-memory", "pressure", required=False)
                    or session.word("04-memory", "pressure", tree=True))
        session.click(*location)
        session.observe("04a-memory-stalls", ["Memory pressure", "All non-idle tasks",
                                              "Memory and swap", "Back in inspector"])
        session.click(*session.word("04a-memory-stalls", "Back", minimum_y=90))
        session.observe("04b-memory-return", ["Available RAM", "Memory categories", "Free swap"])
    session.filter_inspector("MemAvailable")
    session.observe("05-source", ["Available RAM", "procfs meminfo", "MemAvailable", "Raw"])
    session.key("Escape")
    session.observe("06-clear", ["Total RAM", "Page cache", "Free swap"])
    session.click(*session.word("06-clear", "Back", minimum_y=90))
    session.observe("07-back", ["Processes and kernel reports", "Runnable tasks"])
    session.key("Escape")
    session.observe("08-return", ["a-proc", "c-memory", "d-load"])
    x, y = session.word("08-return", "d-load")
    session.click(x + 32, y + 55)
    session.observe("09-load", ["System load", "Total tasks", "1 minute", "5 minutes", "15 minutes",
                                 "Running or ready at each reading"])
    session.click(*session.word("09-load", "Track"))
    session.observe("09a-readings", ["Choose a reading", "Runnable tasks"])
    session.click(*session.word("09a-readings", "Runnable", minimum_y=220))
    session.observe("09b-tracking", ["Stop tracking", "Runnable tasks", "readings", "Low", "High"])
    session.click(*session.word("09b-tracking", "Pause"))
    session.observe("09c-paused", ["Resume", "Paused", "Stop tracking"])
    session.click(*session.word("09c-paused", "Resume"))
    session.observe("09d-resumed", ["Pause", "Stop tracking", "Total tasks"])
    session.click(*session.word("09d-resumed", "Changes"))
    session.observe("10-compare", ["Compare from now", "fields compared"])
    session.click(*session.word("10-compare", "Stop", tree=True))
    session.observe("10a-stopped", ["Compare from now", "Track"])
    session.key("Escape")
    if pressure:
        session.observe("11-pressure", ["b-pressure", "CPU pressure", "Memory pressure"])
        x, y = session.word("11-pressure", "b-pressure")
        session.click(x + 32, y + 55)
        session.observe("12-pressure-index", ["Resource pressure", "CPU pressure", "Memory pressure"])
        session.click(*session.word("12-pressure-index", "Memory", tree=True, minimum_y=235))
        session.observe("12a-stalls", ["Memory pressure", "At least one task", "All non-idle tasks",
                                       "Recent pressure", "Cumulative stall time", "Bar scale",
                                       "Explore NUMA nodes"])
        session.click(*session.word("12a-stalls", "Back", minimum_y=90))
        session.observe("12b-index", ["Resource pressure", "CPU pressure", "Memory pressure",
                                      "Time with a stalled task"])
        session.key("Escape")
    session.observe("13-final", ["a-proc", "c-memory", "d-load"])


def main():
    args = application_arguments(__doc__, Path("target/release/clip-file-manager"))
    output, root = media_fixture_directory(args)
    (root / "a-proc").symlink_to("/proc", target_is_directory=True)
    if all((Path("/proc/pressure") / key).is_file() for key in ("cpu", "memory", "io")):
        (root / "b-pressure").symlink_to("/proc/pressure", target_is_directory=True)
    (root / "c-memory").symlink_to("/proc/meminfo")
    (root / "d-load").symlink_to("/proc/loadavg")
    return run_application_acceptance(args, output, root, exercise, "procfs report exploration")


if __name__ == "__main__":
    raise SystemExit(main())
