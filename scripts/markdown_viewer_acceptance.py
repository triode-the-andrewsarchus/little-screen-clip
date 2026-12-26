#!/usr/bin/env python3
"""Follow tabs, headings and Hugo links in a private Files viewer."""
from pathlib import Path

from file_manager_acceptance import application_arguments, media_fixture_directory, run_application_acceptance


def exercise(session, source):
    original = source.read_bytes()

    def click_word(shot, word, *, left=False):
        # The reader's left margin falls in the region used by the folder tree.
        x, y = session.word(shot, word, tree=left)
        session.click(x + 12, y)

    session.observe("first", ["Harbor", "boarding"])
    click_word("first", "Return")
    session.observe("return", ["lighthouse"])
    click_word("return", "departures")
    session.observe("anchor", ["Weekdays", "Reservations", "Back to document"])
    click_word("anchor", "Reservations", left=True)
    session.observe("other", ["Check the date", "Back to document"])
    session.key("Left", "alt")
    session.observe("back", ["Weekdays", "Reservations"])
    session.key("Left", "alt")
    session.observe("top", ["Harbor guide", "Before boarding"])
    session.key("f", "ctrl")
    session.observe("find", ["Find in text", "Next"])
    assert source.read_bytes() == original, "reading a guide must preserve its source"


if __name__ == "__main__":
    args = application_arguments(__doc__, Path("target/debug/clip-file-manager"))
    output, root = media_fixture_directory(args)
    source = root / "content" / "harbor.md"
    source.parent.mkdir()
    guide = Path("crates/clip-file-manager/tests/fixtures/markdown/harbor.md").read_text()
    # Leave a full viewport below the anchor so Back must restore the offset.
    source.write_text(guide + "\n[Reservations](/booking)\n\n" + "Extra text.\n\n" * 35)
    source.with_name("booking.md").write_text("# Reservations\n\nCheck the date on your ticket.\n")
    raise SystemExit(run_application_acceptance(args, output, source, exercise, "Markdown navigation"))
