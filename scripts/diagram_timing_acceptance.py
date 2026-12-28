#!/usr/bin/env python3
"""Check WaveDrom gestures and lossless Undo in a private 1280×800 Files window."""
from pathlib import Path

from diagram_builder_acceptance import EXAMPLES
from diagram_mermaid_acceptance import replace_field, start_example
from diagram_wireviz_wiring_acceptance import drag, held_drag, save_exact
from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance,
)


def round_trip(session, path, name, expected, visible, restored=("Rendered", "Source")):
    source = path.read_bytes()
    assert expected != source, name
    # Save may be requested while worker-side validation is outstanding.
    save_exact(session, path, expected, f"save the exact source spans for {name}")
    session.observe(name, visible)
    session.key("z", "ctrl")
    save_exact(session, path, source, f"one Undo restores every original byte after {name}")
    session.observe(f"{name}-undone", restored)


def timing(session, path):
    source = path.read_bytes()
    session.click(740, 202)  # Show source codes along the traces.
    session.observe("codes", ["Controller", "Phase", "Rendered"])
    with held_drag(session, (535, 574), (466, 574)):
        session.observe("retiming", ["Interval"], preserve_pointer=True)
        assert path.read_bytes() == source
    round_trip(session, path, "retimed", source.replace(b"0...1.0.", b"0..1..0."), ["Interval"])

    session.click(283, 203)  # High
    drag(session, (337, 577), (433, 577))
    round_trip(session, path, "painted", source.replace(b"0...1.0.", b"01.01.0."), ["Interval"])

    session.click(126, 203)  # Select
    session.click(585, 492)
    session.observe("bus", ["Data", "Interval"])
    replace_field(session, 903, 280, "Read data")
    session.key("Return")
    round_trip(session, path, "named", source.replace(b"Payload", b"Read data"), ["Read data"])

    drag(session, (340, 440), (411, 293))
    moved = source.replace(b"'.a....b.'", b"'......b.'").replace(
        b"'p.......'", b"'p.......', \"node\": \"..a\"")
    round_trip(session, path, "marker", moved, ["Marker"])

    session.click(215, 204)  # Link
    drag(session, (299, 301), (650, 574))
    linked = source.replace(b"'p.......'", b"'p.......', \"node\": \"c\"").replace(
        b"'0...1.0.'", b"'0...1.0.', \"node\": \".....d\"").replace(
        b"'a~>b Transfer'", b"'a~>b Transfer', \"c~>d\"")
    round_trip(session, path, "linked", linked, ["Transfer"])


def register(session, path):
    source = path.read_bytes()
    with held_drag(session, (462, 575), (376, 575)):
        session.observe("resizing", ["Field", "Attribute"], preserve_pointer=True)
        assert path.read_bytes() == source
    resized = source.replace(b"3, name: 'MODE'", b"4, name: 'MODE'").replace(
        b"4, name: 'DIV'", b"3, name: 'DIV'")
    round_trip(session, path, "resized", resized, ["Field", "Resize"])

    drag(session, (286, 575), (576, 575))
    lines = source.splitlines(keepends=True)
    left = next(i for i, line in enumerate(lines) if b"'MODE'" in line)
    lines[left], lines[left + 1] = lines[left + 1], lines[left]
    round_trip(session, path, "reordered", b"".join(lines), ["DIV"])

    session.click(200, 241)  # Split
    replace_field(session, 298, 239, "Delay")
    session.click(291, 577)
    split = source.replace(b"4, name: 'DIV'", b"2, name: 'DIV'").replace(
        b"'Clock divider'}", b"""'Clock divider'}, {"name":"Delay","bits":2}""")
    round_trip(session, path, "split", split, ["Delay"])


def logic(session, path):
    source = path.read_bytes()
    session.click(255, 240)
    session.observe("probe", ["Probe", "request", "Output"])
    session.key("s", "ctrl")
    assert path.read_bytes() == source, "Probing inputs must leave the file alone"
    drag(session, (201, 655), (191, 469))
    round_trip(session, path, "rewired", source.replace(b"'busy'", b"'retry'"), ["Probe"])

    replace_field(session, 490, 203, "mask")
    session.click(576, 206)  # Insert an AND around the selected gate.
    old = b"['&', 'request', ['~', 'busy']]"
    wrapped = source.replace(old, b'["&", ' + old + b', "mask"]')
    round_trip(session, path, "wrapped", wrapped, ["mask", "Probe"])


CASES = {
    "timing": ("Serial transfer", "spi.json5", ["Controller", "Phase"], timing),
    "register": ("Control register", "control-register.wavejson", ["Register", "Attribute"], register),
    "logic": ("Logic gates", "read-enable.wavejson", ["Probe", "request"], logic),
}


def main():
    def configure(parser):
        parser.add_argument("--figure", choices=CASES, default="timing")
        parser.add_argument("--starter", action="store_true")

    args = application_arguments(__doc__, Path("target/debug/clip-file-manager"), configure)
    output, root = media_fixture_directory(args)
    title, filename, visible, gestures = CASES[args.figure]
    source = (EXAMPLES / filename).read_bytes()
    # The ordinary timing example is detected from its JSON5 contents.
    # A blank file needs the explicit WaveDrom suffix.
    path = root / ("empty.wavejson" if args.starter else filename)
    path.write_bytes(b"" if args.starter else source)

    def exercise(session, _):
        session.observe("folder", [])
        session.click(430, 265)
        session.key("Home")
        session.key("Return")
        if args.starter:
            gallery = "New WaveDrom"
            start_example(session, "blank", title, gallery)
            round_trip(session, path, "started", source, ["Rendered", *visible], [gallery])
        else:
            session.observe("opened", ["Rendered", *visible], timeout_seconds=45)
            gestures(session, path)
        session.key("Escape")
        session.observe("folder-return", ["Folder previews"])

    return run_application_acceptance(args, output, root, exercise, f"WaveDrom {args.figure} editor")


if __name__ == "__main__":
    raise SystemExit(main())
