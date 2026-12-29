#!/usr/bin/env python3
"""Verify rendered diagram list strips and enlarged hover on the private desktop."""
import hashlib
from pathlib import Path
from PIL import Image

from file_manager_acceptance import application_arguments, media_fixture_directory, run_application_acceptance, wait_for
from text_strip_acceptance import hover_observation


def fixtures(root):
    (root / "a-timing.wavejson").write_text("""{
      head: {text: 'HiddenPreviewHeading', tick: 0},
      signal: [
        {name:'CLOCK', wave:'p.......'},
        {name:'DATA', wave:'x.345x..', data:['Read','Write','Done']},
        {name:'READY', wave:'0.1..0..'}
      ]
    }""")
    (root / "b-flow.mermaid").write_text("flowchart LR\n Start --> Inspect --> Done\n")
    (root / "c-invalid.wavejson").write_text("{signal: [")


def exercise(session, root):
    before = {path.name: hashlib.sha256(path.read_bytes()).hexdigest() for path in root.iterdir() if path.is_file()}
    session.observe("00-files", ["a-timing.wavejson", "b-flow.mermaid"])
    session.click(647, 160)  # Close Shelf so all three previews are visible.

    def ready():
        session.observe("01-rendered-rows", ["a-timing.wavejson", "b-flow.mermaid", "c-invalid.wavejson"])
        _, y = session.word("01-rendered-rows", "a-timing.wavejson")
        with Image.open(session.output / "01-rendered-rows.png") as image:
            # A wide waveform fits as one centered overview. Locate the white
            # paper first so the dark row margins cannot count as strokes.
            strip = image.convert("L").crop((416, y + 22, 1176, y + 80))
            bounds = strip.point(lambda v: 255 if v >= 246 else 0).getbbox()
            if not bounds or abs(bounds[0] + bounds[2] - strip.width) > 8:
                return False
            paper = strip.crop(bounds)
            if paper.width < 220 or paper.height < 50:
                return False
            signals = paper.crop((40, 0, paper.width - 6, paper.height))
            columns, rows = signals.point(lambda v: 255 if v < 160 else 0).getprojection()
            return (sum(paper.histogram()[246:]) > paper.width * paper.height * .6
                    and sum(columns) > signals.width * .8 and sum(rows) > 26)

    wait_for(ready, "white timing paper with visible signal geometry", timeout_seconds=45)
    text = (session.output / "01-rendered-rows.txt").read_text()
    assert "HiddenPreviewHeading" not in text
    _, first_y = session.word("01-rendered-rows", "a-timing.wavejson")
    _, second_y = session.word("01-rendered-rows", "b-flow.mermaid")
    assert second_y - first_y < 160, "rendered diagrams must not increase normal row height"
    hover_observation(session, "02-waveform-popout", 700, first_y + 42, ["WaveDrom", "CLOCK", "DATA", "READY"])
    hover_observation(session, "03-graph-popout", 700, second_y + 42, ["Mermaid", "Start", "Inspect", "Done"])
    _, third_y = session.word("01-rendered-rows", "c-invalid.wavejson")
    hover_observation(session, "04-invalid-fallback", 700, third_y + 42, ["Rendered preview unavailable"])
    after = {path.name: hashlib.sha256(path.read_bytes()).hexdigest() for path in root.iterdir() if path.is_file()}
    assert before == after, "passive rendering must not rewrite diagram source"


if __name__ == "__main__":
    args = application_arguments(__doc__, Path("target/debug/clip-file-manager"))
    output, root = media_fixture_directory(args)
    fixtures(root)
    raise SystemExit(run_application_acceptance(args, output, root, exercise, "rendered diagram strips and popouts"))
