#!/usr/bin/env python3
"""Review sticky family headers and the single-family header on a private compositor."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import re
import ui_acceptance_capture as private
from PIL import Image
from file_manager_acceptance import application_arguments, media_fixture_directory, run_application_acceptance
from file_manager_columns_acceptance import resize


def fixtures(root):
    single = root / "audio-only"
    single.mkdir()
    with tempfile.TemporaryDirectory() as scratch:
        sources = []
        for index, artist in enumerate(["Alpha", "Zulu", "Birch"]):
            source = Path(scratch) / f"source-{index}.wav"
            subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", f"sine=frequency=220:duration={0.2 * (index + 1)}",
                "-metadata", f"artist={artist}", "-metadata", "album=Preview", "-metadata", "genre=Jazz", str(source)], check=True, timeout=10)
            sources.append(source)
        for index in range(20):
            for folder in [root, single]:
                shutil.copyfile(sources[index % 3], folder / f"track-{index:02}.wav")
            Image.new("RGB", (40, 30), (80, 120, 160)).save(root / f"picture-{index:02}.png")


def exercise(session, root):
    resize(session, 1120, 760)
    session.observe("initial", ["List", "Columns", "Type"])
    session.hide_shelf()
    session.observe("list-start", ["Type", "Name", "Size", "Modified"])
    session.click(*session.word("list-start", "Type", minimum_y=165))
    session.observe("grouped", ["Audio", "Artist", "Album", "Duration", "Size", "Modified"])
    # Check the pinned header against two distinct sets of rows. The labels
    # alone also match the very first frame, before scrolling has taken effect.
    columns = ["Audio", "Artist", "Album", "Genre", "Duration", "Size", "Modified"]
    session.scroll_to_visible("pinned-audio", [*columns, "track-05.wav"], step=350, attempts=6)
    _, first_y = session.word("pinned-audio", "Artist", minimum_y=200)
    session.scroll_to_visible("pinned-audio-deeper", [*columns, "track-10.wav"], step=350, attempts=6)
    _, next_y = session.word("pinned-audio-deeper", "Artist", minimum_y=200)
    assert abs(first_y - next_y) < 3, "Family headings must stay pinned while scrolling their rows"
    x, y = session.word("pinned-audio-deeper", "Duration", minimum_y=200)
    session.click(x + 8, y)
    text = session.observe("pinned-duration-sort", ["Audio", "Duration", "Size", "Modified"])
    # The fixture cycles through three lengths. Ties retain filename order.
    tracks = [int(n) for n in re.findall(r"track-(\d+)\.wav", text.lower())]
    assert len(tracks) >= 3 and tracks == sorted(tracks, key=lambda n: (n % 3, n)), tracks
    for _ in range(6):
        session.scroll(1050, 550, 900)
    session.observe("pinned-images", ["Images", "Width", "Height", "Megapixels", "Size", "Modified"])
    session.address(root / "audio-only")
    session.observe("single-family", ["Audio", "Artist", "Album", "Genre", "Duration", "Size", "Modified"])
    assert session.word("single-family", "Type", required=False, minimum_y=190) is None
    session.scroll(1050, 550, 900)
    session.observe("single-family-scrolled", ["Audio", "Duration", "Size", "Modified"])
    x, y = session.word("single-family-scrolled", "Duration", minimum_y=190)
    session.click(x + 8, y)
    session.observe("single-family-sort", ["Audio", "Duration", "Size", "Modified"])
    reset_names = None
    for attempt in range(2):
        private.run_checked([str(session.pointer), "right-click", *map(str, session.logical_size), str(x + 8), str(y)], env=session.env)
        shot = f"filename-menu-{attempt}"
        session.observe(shot, ["Filename order"])
        mx, my = session.word(shot, "Filename", minimum_y=190)
        session.click(mx + 8, my)
        text = session.observe(f"filename-reset-{attempt}", ["Audio", "Name", "Duration", "Size", "Modified"])
        names = re.findall(r"track-\d+\.wav", text.lower())
        assert names, "Filename reset must retain visible file rows"
        if reset_names is not None:
            assert names == reset_names, "Repeating Filename order reversed or displaced the rows"
        reset_names = names
    resize(session, 1560, 900)
    session.observe("wide-list", ["Columns", "Audio", "Duration"])
    x, y = session.word("wide-list", "Columns", tree=True, minimum_y=100)
    session.click(x + 20, y)
    # The narrower active pane fits three metadata headings. Page through
    # the rest using the arrow immediately to the left of the Columns menu.
    common = ["Audio", "Size", "Modified", "picture-00.png"]
    session.observe("single-family-columns", [*common, "Artist", "Album", "Genre"])
    assert session.word("single-family-columns", "Type", required=False, minimum_y=190) is None
    x, y = session.word("single-family-columns", "Columns", minimum_y=165)
    session.click(x - 44, y)
    session.observe("next-columns", [*common, "Duration", "200 ms", "400 ms"])
    session.key("q", "ctrl")


if __name__ == "__main__":
    args = application_arguments(__doc__, Path("target/debug/clip-file-manager"))
    args.output_size = (1760, 1000)
    output, root = media_fixture_directory(args)
    fixtures(root)
    raise SystemExit(run_application_acceptance(args, output, root, exercise,
        "Pinned family headers, live duration sorting after scrolling, common columns and a single header for homogeneous folders"))
