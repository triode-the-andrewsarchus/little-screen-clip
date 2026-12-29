#!/usr/bin/env python3
"""Exercise native harness strips, source preview and Markdown embedding."""
import hashlib
from pathlib import Path
from statistics import mean

from PIL import Image

from diagram_schema_acceptance import artwork, channel_difference
from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance, wait_for, write_text,
)
from text_strip_acceptance import hover_observation


SOURCE = (Path(__file__).resolve().parents[1] / "docs/examples/diagrams/harness.wireviz").read_text()
CANVAS = (100, 280, 915, 690)
INSPECTOR = (900, 280, 1180, 690)


def conductor_band(session, shot, color, bounds=CANVAS):
    """Find the largest contiguous swatch in the requested area, independent of text recognition."""
    with Image.open(session.output / f"{shot}.png") as screen:
        image = screen.crop(bounds).convert("RGB")
    distance = channel_difference(image, Image.new("RGB", image.size, color))
    pending = {(i % image.width, i // image.width)
               for i, delta in enumerate(distance.tobytes()) if delta <= 2}
    largest = []
    while pending:
        frontier, component = [pending.pop()], []
        while frontier:
            x, y = frontier.pop()
            component.append((x, y))
            neighbors = pending.intersection(((x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)))
            pending.difference_update(neighbors)
            frontier.extend(neighbors)
        largest = max(largest, component, key=len)
    assert len(largest) > 80, f"no substantial swatch for {color} in {bounds}"
    xs, ys = zip(*largest)
    return bounds[0] + round(mean(xs)), bounds[1] + round(mean(ys))


def fixtures(root):
    (root / "a-harness.wireviz").write_text(SOURCE)
    (root / "b-harness.yaml").write_text(SOURCE)
    (root / "c-ordinary.yaml").write_text("title: Ordinary configuration\nconnections: database\ndraft: false\n")
    (root / "d-harness.md").write_text("# Harness overview\n\n```wireviz\n" + SOURCE + "```\n")


def has_rendered_headers(path):
    with Image.open(path).convert("RGB") as image:
        pixels = iter(image.tobytes())
        return sum(30 <= r <= 39 and 50 <= g <= 61 and 70 <= b <= 83
                   for r, g, b in zip(pixels, pixels, pixels)) > 800


def rendered_observation(session, name, expected, *, wire_color=None):
    path = session.output / f"{name}.png"
    def ready():
        session.observe(name, expected, timeout_seconds=45)
        return has_rendered_headers(path) and (wire_color is None or artwork(path, wire_color, bounds=CANVAS))
    wait_for(ready, "rendered harness tables rather than matching source text")


def graphical_edits(session, root):
    path = root / "a-harness.wireviz"
    x, y = session.word("04-source-preview", "RETURN", tree=True, minimum_y=300)
    session.click(x + 8, y)
    session.observe("07-selected-pin", ["Pin label", "Electrical path"])
    # The editable value in the inspector precedes the harness artwork.
    x, y = session.word("07-selected-pin", "RETURN", minimum_y=200)
    session.click(x + 8, y)
    session.key("a", "ctrl")
    write_text(session, "GROUND")
    session.key("Return")
    session.key("s", "ctrl")
    changed = SOURCE.replace("pinlabels: [RETURN, POWER, DATA]", "pinlabels: [GROUND, POWER, DATA]", 1).replace("INPUT: RETURN", "INPUT: '01'")
    wait_for(lambda: path.read_text() == changed, "native pin label edit and repaired shield reference save")
    rendered_observation(session, "08-label-saved", ["GROUND", "Electrical path"])
    session.key("z", "ctrl")
    session.key("s", "ctrl")
    wait_for(lambda: path.read_text() == SOURCE, "pin edit undo restores exact source bytes")
    rendered_observation(session, "09-label-undo", ["Harness explorer", "RETURN", "Supply"])
    x, y = session.word("09-label-undo", "Supply", minimum_y=300)
    session.click(x + 8, y)
    session.observe("10-selected-wire", ["Wire color", "Electrical path"])
    blue = (0, 102, 255)  # WireViz BU
    session.click(*conductor_band(session, "10-selected-wire", blue, INSPECTOR))
    session.key("s", "ctrl")
    changed = SOURCE.replace("colors: [BK, RD, GNYE]", "colors: [BK, BU, GNYE]")
    wait_for(lambda: path.read_text() == changed, "native conductor color edit save")
    # The inspector always contains blue. Require the saved color on the loom.
    rendered_observation(session, "11-color-saved", ["Wire color", "Electrical path"], wire_color=blue)
    session.key("z", "ctrl")
    session.key("s", "ctrl")
    wait_for(lambda: path.read_text() == SOURCE, "conductor edit undo restores exact source bytes")
    session.scroll(500, 450, -1000)
    session.observe("12-native-zoom", ["1600%", "Harness explorer"])
    x, y = session.word("12-native-zoom", "Fit", tree=True)
    session.click(x + 6, y)
    rendered_observation(session, "13-fit", ["RETURN", "Supply", "Signal"], wire_color=(255, 0, 0))


def exercise(session, root):
    before = {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in root.iterdir() if p.is_file()}
    session.observe("00-folder", ["a-harness.wireviz", "b-harness.yaml"], timeout_seconds=45)
    session.click(647, 160)  # Collapse Shelf so all four normal rows are visible.
    session.observe("01-folder", ["a-harness.wireviz", "b-harness.yaml", "c-ordinary.yaml", "d-harness.md"], timeout_seconds=45)
    _, first_y = session.word("01-folder", "a-harness.wireviz")
    hover_observation(session, "02-harness-strip", 700, first_y + 42,
                      ["WireViz", "RETURN", "POWER", "DATA", "Ground", "Supply", "Signal"],
                      forbidden=["Rendered preview unavailable"])
    assert has_rendered_headers(session.output / "02-harness-strip.png")
    _, second_y = session.word("01-folder", "b-harness.yaml")
    hover_observation(session, "03-generic-yaml", 700, second_y + 42,
                      ["WireViz", "RETURN", "POWER", "Ground", "Supply", "Signal"],
                      forbidden=["Rendered preview unavailable"])
    assert has_rendered_headers(session.output / "03-generic-yaml.png")
    x, y = session.word("01-folder", "a-harness.wireviz")
    session.click(x + 20, y)
    session.key("Return")
    rendered_observation(session, "04-source-preview", ["WireViz", "RETURN", "POWER", "DATA", "Supply", "Signal"])
    graphical_edits(session, root)
    session.click(1120, 71)  # Use the visible Back to folder action from source editing.
    session.observe("05-folder-return", ["d-harness.md"])
    x, y = session.word("05-folder-return", "d-harness.md")
    session.click(x + 20, y)
    session.key("Return")
    # Lines cross the full-window OCR runs. Isolate the middle column
    # in the fixed Markdown viewport so the conductor names remain legible.
    session.ocr_regions = [("loom-ocr.png", (623, 375, 722, 602))]
    rendered_observation(session, "06-markdown-preview", ["Harness overview", "RETURN", "POWER", "DATA", "Ground", "Supply", "Signal"])
    after = {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in root.iterdir() if p.is_file()}
    assert before == after, "passive rendering must not rewrite harness source"


if __name__ == "__main__":
    args = application_arguments(__doc__, Path("target/debug/clip-file-manager"))
    output, root = media_fixture_directory(args)
    fixtures(root)
    raise SystemExit(run_application_acceptance(args, output, root, exercise, "native WireViz harness previews"))
