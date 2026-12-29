#!/usr/bin/env python3
"""Check Mermaid boards, journeys and timelines on private 1280×800 Files."""
from pathlib import Path

from diagram_builder_acceptance import EXAMPLES
from diagram_chart_acceptance import checked, double_click
from diagram_history_acceptance import saved
from diagram_requirements_acceptance import enter
from diagram_wireviz_wiring_acceptance import drag, held_drag, save_exact
from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance,
)
from file_manager_columns_acceptance import resize


def kanban(session, path, source):
    # The first card is selected. Use the local action in another column.
    session.click(447, 388)
    session.observe("02-card", ["in review", "Cancel"])
    enter(session, "Polish UI")
    added = source.replace(b"  done", b"    card1[Polish UI]\n  done")
    checked(session, path, "03-card", added, "Polish UI")

    double_click(session, 201, 319)
    session.observe("04-rename", ["Rename card", "Cancel"])
    enter(session, "Final text")
    checked(session, path, "05-caption", source.replace(b"Write guide", b"Final text"), "Final text", "Ada")

    with held_drag(session, (199, 320), (455, 423)):
        session.observe("06-destination", ["position 2"], preserve_pointer=True)
        session.key("Escape")
    drag(session, (150, 256), (759, 256))
    start = source.index(b"  backlog")
    end = source.index(b"  review")
    reordered = source[:start] + source[end:] + source[start:end]
    checked(session, path, "07-columns", reordered, "Backlog")

    session.click(201, 319)
    session.click(958, 348)
    session.observe("08-priority", ["Medium", "Very Low"])
    session.click(931, 493)
    checked(session, path, "09-medium", source.replace(b"'High'", b"'Medium'"), "Medium")

    session.click(936, 309)
    enter(session, "UI-82")
    ticket = source.replace(b"'High' }", b"'High', ticket: 'UI-82' }")
    checked(session, path, "10-ticket", ticket, "Ada", "Priority")


def journey(session, path, source):
    session.click(769, 292)
    session.observe("02-step", ["Share", "Score", "Cancel"])
    enter(session, "Confirm", submit=False)
    session.click(978, 392)  # 5
    session.click(772, 425)  # Add step
    checked(session, path, "03-created", source + b"      Confirm: 5\n", "Confirm")

    with held_drag(session, (475, 551), (475, 452)):
        session.observe("04-rating", ["Score 5"], preserve_pointer=True)
    checked(session, path, "05-rated", source.replace(b"Read diff: 3", b"Read diff: 5"), "Reviewer")

    drag(session, (461, 343), (778, 356))
    item = b"      Read diff: 3: Reviewer\n"
    checked(session, path, "06-moved", source.replace(item, b"") + item, "Read diff", "Share")

    resize(session, 645, 605)
    session.observe("07-compact", ["Review design", "Open file"])
    session.click(224, 540)  # The whole 0–5 scale fits the compact canvas.
    checked(session, path, "08-zero", source.replace(b"Open file: 5", b"Open file: 0"), "Open file")

    # The wide split inspector leaves a narrower, horizontally scrolling plot.
    resize(session, 816, 605)
    session.observe("08-split", ["People", "Open file", "Score"])
    session.click(177, 339)
    session.key("Right")
    session.key("Right")
    session.observe("09-scroll", ["Post comment"])
    session.click(119, 541)  # The pinned scale covers a different task.
    session.click(442, 434)  # Lower edge of the visible face at 4.
    session.key("Insert")
    session.observe("10-append", ["Share", "Cancel"])
    enter(session, "Close")
    checked(session, path, "11-unchanged-scores", source + b"      Close: 3\n", "Close")


def timeline(session, path, source):
    session.click(462, 502)
    session.observe("02-event", ["June", "Cancel"])
    enter(session, "Inspect")
    checked(session, path, "03-added", source.replace(b"Assemble", b"Assemble : Inspect"), "Inspect")

    with held_drag(session, (212, 511), (439, 539)):
        session.observe("04-target", ["event 2"], preserve_pointer=True)
    moved = source.replace(b" : Order parts", b"").replace(b"Assemble", b"Assemble : Order parts")
    checked(session, path, "05-moved", moved, "June")

    session.click(773, 294)
    session.observe("06-period", ["Delivery", "Cancel"])
    enter(session, "August")
    checked(session, path, "07-period", source + b"        August\n", "August")

    session.click(187, 455)
    session.key("Right")
    session.key("Insert")
    session.observe("08-keyboard", ["June", "Cancel"])
    enter(session, "Test")
    checked(session, path, "09-confirmed", source.replace(b"Assemble", b"Assemble : Test"), "Test")


def blank(session, path, source):
    session.click(148, 252)
    enter(session, "Ideas")
    column = source + b"    column1[Ideas]\n"
    saved(session, path, "02-column", column, ["Ideas", "Add card"])
    session.click(350, 298)
    session.observe("03-prompt", ["Ideas", "Cancel"])
    enter(session, "First")
    saved(session, path, "04-card", column + b"      card1[First]\n", ["First", "Priority"])
    for revision in [column, source]:
        session.key("z", "ctrl")
        save_exact(session, path, revision, "undo one insertion")


def narrow(session, path, source):
    resize(session, 645, 605)
    session.observe("02-narrow", ["Add card", "Inspect", "Backlog"])
    session.click(287, 196)
    session.observe("02-inspect", ["Write guide", "Priority"])
    session.click(215, 196)
    session.observe("02-canvas", ["Add card", "Backlog"])
    session.click(147, 238)
    session.observe("03-compact", ["Backlog", "Cancel"])
    enter(session, "Test")
    checked(session, path, "04-created", source.replace(
        b"  review", b"    card1[Test]\n  review"), "Test")

    session.click(165, 347)
    session.key("Right")
    session.key("Right")
    session.observe("05-traverse", ["Parser", "Done"])
    session.key("F2")
    session.observe("06-rename", ["Cancel", "Parser"])
    enter(session, "Finished")
    checked(session, path, "07-edited", source.replace(b"[Parser]", b"[Finished]"), "Finished")


CASES = {
    "kanban": ("sprint.mermaid", "Card title", kanban),
    "journey": ("review.mermaid", "New person", journey),
    "timeline": ("release.mermaid", "Event name", timeline),
    "blank": ("ideas.mermaid", "first column", blank),
    "narrow": ("sprint.mermaid", "Card title", narrow),
}


def main():
    args = application_arguments(
        __doc__, Path("target/debug/clip-file-manager"),
        lambda p: p.add_argument("--case", choices=CASES, default="kanban"))
    out, root = media_fixture_directory(args)
    name, marker, check = CASES[args.case]
    path = root / name
    source = b"kanban\n" if args.case == "blank" else (EXAMPLES / name).read_bytes()
    path.write_bytes(source)

    def exercise(session, _):
        session.observe("folder", [])
        session.click(434, 269)
        session.key("Home")
        session.key("Return")
        session.observe("01-opened", [marker, "Rendered"])
        check(session, path, source)
        assert path.read_bytes() == source

    return run_application_acceptance(args, out, root, exercise, "Mermaid storyboard editor")


if __name__ == "__main__":
    raise SystemExit(main())
