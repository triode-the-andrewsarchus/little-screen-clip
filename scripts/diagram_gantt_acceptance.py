#!/usr/bin/env python3
"""Exercise the Mermaid planning grid in a private 1280×800 Files window."""

from datetime import datetime, timezone
from functools import partial

from diagram_builder_acceptance import find, run_editor_cases, write_text
from diagram_mermaid_acceptance import replace_field
from diagram_timing_acceptance import round_trip
from diagram_wireviz_wiring_acceptance import drag, held_drag, save_exact

verify = partial(round_trip, restored=("New task", "Schedule"))


def first(session, path):
    # The empty calendar opens at today's UTC date.
    date = datetime.now(timezone.utc).date().isoformat().encode()
    session.click(146, 239)
    write_text(session, "Start")
    session.key("Return")
    created = b"gantt\n    Start :work1, " + date + b", 2d\n"
    verify(session, path, "first", created, ["Details", "Length"])


def daily(session, path):
    source = path.read_bytes()
    with held_drag(session, (352, 372), (439, 372)):
        session.observe("forecast", ["Details", "Length", "Aug 6"], preserve_pointer=True)
        assert path.read_bytes() == source
        session.key("Escape")
    save_exact(session, path, source, "cancel without a partial date edit")
    drag(session, (352, 372), (439, 372))
    verify(session, path, "moved", source.replace(b"08-01", b"08-03"), ["Details", "Length"])

    session.click(510, 423)
    session.key("Right", "shift")
    verify(session, path, "lengthened", source.replace(b"5d", b"6d"), ["Length"])
    drag(session, (333, 611), (409, 611))
    created = source + b"    New task :work5, 2026-08-02, 2d\n"
    verify(session, path, "drawn", created, ["Length"])


def shift(session, path):
    source = path.read_bytes()
    with held_drag(session, (339, 370), (386, 370)):
        # Wait for the downstream task's new start. Its row and the original
        # on-disk bytes must coexist until the held drag is released.
        session.observe("forecast", ["Length", "18:30", "19:30"], preserve_pointer=True)
        assert path.read_bytes() == source
    verify(session, path, "half-hour", source.replace(b"18:00", b"18:30"), ["Length"])

    # The left grip fixes the end, the right grip adjusts the length.
    drag(session, (291, 370), (315, 370))
    trimmed = source.replace(b"18:00, 1h", b"18:15, 45m")
    verify(session, path, "trimmed", trimmed, ["Length"])
    drag(session, (519, 423), (566, 423))
    verify(session, path, "resized", source.replace(b"90m", b"120m"), ["Length"])


def links(session, path):
    source = path.read_bytes()
    with held_drag(session, (725, 558), (332, 370)):
        session.observe("invalid", ["Details"], preserve_pointer=True)
    save_exact(session, path, source, "reject a cycle including an indirect dependency")
    with held_drag(session, (555, 504), (520, 423)):
        session.observe("linking", ["Details"], preserve_pointer=True)
    verify(session, path, "joined", source.replace(b"after pins", b"after pins case"), ["Length"])

    session.click(510, 423)
    session.key("Insert")
    next_task = source.replace(
        b"    section Enclosure",
        b"    Next task :work5, after board, 2d\n    section Enclosure")
    verify(session, path, "successor", next_task, ["Length"])
    session.click(337, 371)
    session.key("l")
    session.click(977, 335)  # End at task start
    session.click(922, 372)  # Design is the only independent candidate.
    boundary = source.replace(b"08-01, 3d", b"08-01, until case")
    verify(session, path, "until", boundary, ["Detach", "Used by"])


def tasks(session, path):
    source = path.read_bytes()
    with held_drag(session, (154, 505), (163, 443)):
        session.observe("reordering", ["Details"], preserve_pointer=True)
    heading = b"    section Enclosure\n"
    moved = source.replace(heading, b"").replace(b"    Fit check", heading + b"    Fit check")
    verify(session, path, "reordered", moved, ["Length"])

    session.click(510, 423)
    session.key("F2")
    write_text(session, "Routing")
    session.key("Return")
    verify(session, path, "renamed", source.replace(b"Route board", b"Routing"), ["Details"])
    session.click(510, 423)
    session.click(1024, 239)
    session.observe("identity", ["Add successor", "Move to"])
    replace_field(session, 917, 300, "pcb")
    session.key("Return")
    updated = source.replace(b"board,", b"pcb,").replace(b"after board ", b"after pcb ")
    verify(session, path, "references", updated, ["Details"])


def calendar(session, path):
    source = path.read_bytes()
    session.click(350, 371)
    session.click(1042, 348)
    session.observe("calendar", ["Prev", "Next"])
    session.click(786, 485)
    verify(session, path, "picked", source.replace(b"08-01", b"08-03"), ["Length"])

    session.click(350, 371)
    session.key("d")
    verify(session, path, "planned", source.replace(b"done, ", b""), ["Length"])
    session.click(338, 371)
    replace_field(session, 900, 381, "7")
    session.key("Return")
    session.observe("length-draft", ["Length", "Set"])
    assert path.read_bytes() == source
    session.click(1091, 382)
    verify(session, path, "typed-length", source.replace(b"08-01, 3d", b"08-01, 7d"), ["Length"])


def workdays(session, path):
    source = path.read_bytes()
    session.click(521, 205)
    session.observe("work-calendar", ["Exclude weekends", "Additional days off"])
    session.click(564, 261)
    weekends = source.replace(b"YYYY-MM-DD\n", b"YYYY-MM-DD\n    excludes weekends\n")
    verify(session, path, "weekends", weekends, ["Excludes weekends"])
    session.click(350, 371)
    session.click(1097, 311)
    marker = source.replace(b"done, pins", b"vert, done, pins")
    verify(session, path, "marker", marker, ["Details"])


def release(session, path):
    source = path.read_bytes()
    session.click(331, 373)
    session.key("End")
    session.key("l")
    session.observe("pinned-header", ["End at task start", "Detach", "Rollout"])
    session.click(1016, 335)
    next_text = source.replace(b"after docs canary", b"after canary")
    verify(session, path, "detached", next_text, ["Detach"])
    find(session, "audit")
    session.observe("found", ["Working calendar", "Details"])
    session.key("d")
    verify(session, path, "finished", source.replace(b"active, audit", b"done, audit"), ["Details"])
    session.click(331, 373)
    session.key("End")
    session.key("z")
    session.key("l")
    session.observe("zoomed", ["Zoom task", "Detach"])
    session.key("F2")
    write_text(session, "Final")
    session.key("Return")
    verify(session, path, "from-links", source.replace(b"Launch", b"Final"), ["Details"])


CASES = {
    "first": ("build.mermaid", first),
    "daily": ("build.mermaid", daily),
    "shift": ("shift-handoff.mermaid", shift),
    "links": ("build.mermaid", links),
    "tasks": ("build.mermaid", tasks),
    "calendar": ("build.mermaid", calendar),
    "workdays": ("build.mermaid", workdays),
    "release": ("spring-release.mermaid", release),
}


if __name__ == "__main__":
    raise SystemExit(run_editor_cases(
        __doc__, "Gantt ·", CASES, ["Schedule", "New task"],
        prepare=lambda name, src: b"gantt\n" if name == "first" else src))
