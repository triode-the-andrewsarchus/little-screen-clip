#!/usr/bin/env python3
"""Exercise character link handles, direction and stroke style on a private Files desktop."""
from pathlib import Path

from PIL import Image, ImageChops

from diagram_builder_acceptance import EXAMPLES
from diagram_timing_acceptance import round_trip
from diagram_wireviz_wiring_acceptance import held_drag, save_exact
from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance, wait_for,
)


def select_link(session, name, point):
    session.click(*point)
    session.observe(name, ["Connection", "Delete"])


def artwork(session, name, previous=None):
    # The right pane holds only the rendered version. The current character
    # grid and an older preview can legitimately be visible together.
    image = None

    def ready():
        nonlocal image
        session.observe(name, ["Overwrite", "Rendered"])
        with Image.open(session.output / f"{name}.png") as shot:
            image = shot.crop((770, 383, 1109, 547)).convert("L")
        ink = sum(image.histogram()[:150])
        if not 350 < ink < 20000:
            return False
        if previous is None:
            return True
        delta = ImageChops.difference(previous, image)
        return sum(delta.histogram()[50:]) > 10

    wait_for(ready, "canonical drawing updated after the gesture")
    return image


def reroute(session, path, original):
    source = path.read_bytes()
    select_link(session, "01-link", (283, 313))
    session.key("r")
    round_trip(session, path, "02-reversed",
               source.replace(b"+----->|", b"|<-----+", 1), ["Connection"])
    select_link(session, "03-select", (283, 313))
    with held_drag(session, (305, 314), (606, 315)):
        session.observe("04-proposal", ["Connection"], preserve_pointer=True)
        session.key("Escape")
        session.observe("05-cancel", ["Overwrite"], preserve_pointer=True)
    save_exact(session, path, source, "Escape discards a proposed route")
    with held_drag(session, (305, 314), (606, 315)):
        session.observe("06-held", ["Connection"], preserve_pointer=True)
        assert path.read_bytes() == source
    expected = source.replace(b"----->", b"-----+", 1)
    expected = expected.replace(b"\n+----------+      +", b"\n+----------+     |+", 1)
    expected += (b" " * 17 + b"|" + b" " * 30 + b"^\n"
                 + b" " * 17 + b"|" + b" " * 30 + b"|\n"
                 + b" " * 17 + b"+" + b"-" * 30 + b"+\n")
    artwork(session, "07-bypass", original)
    round_trip(session, path, "08-saved", expected, ["Connection"])


def unicode_arrows(session, path, original):
    source = path.read_text()
    select_link(session, "01-link", (318, 316))
    session.key("r")
    artwork(session, "02-reverse", original)
    round_trip(session, path, "03-reversed",
               source.replace("├────►│", "│◄────┤", 1).encode(), ["Connection"])
    select_link(session, "04-pick", (318, 316))
    session.key("Delete")
    round_trip(session, path, "05-detached",
               source.replace("├────►│", "│     │", 1).encode(), ["Overwrite"])


def dashes(session, path, original):
    source = path.read_bytes()
    select_link(session, "01-link", (318, 315))
    session.click(453, 245)
    artwork(session, "02-dashed", original)
    round_trip(session, path, "03-saved",
               source.replace(b"---->", b"====>", 1), ["Connection"])


CASES = {
    "svgbob": reroute,
    "goat": unicode_arrows,
    "ditaa": dashes,
}


def main():
    args = application_arguments(
        __doc__, Path("target/debug/clip-file-manager"),
        lambda p: p.add_argument("--example", choices=CASES, required=True))
    out, root = media_fixture_directory(args)
    path = root / f"pipeline.{args.example}"
    fixture = "unicode.goat" if args.example == "goat" else path.name
    path.write_bytes((EXAMPLES / fixture).read_bytes())

    def exercise(session, _):
        session.observe("folder", [])
        session.click(434, 269)
        session.key("Home")
        session.key("Return")
        original = artwork(session, "00-open")
        CASES[args.example](session, path, original)

    return run_application_acceptance(args, out, root, exercise, f"Character links · {args.example}")


if __name__ == "__main__":
    raise SystemExit(main())
