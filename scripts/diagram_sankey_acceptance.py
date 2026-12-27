#!/usr/bin/env python3
"""Exercise Sankey gestures and exact-source saves on the private Files desktop."""
from pathlib import Path

from diagram_builder_acceptance import EXAMPLES
from diagram_mermaid_acceptance import replace_field, start_example
from diagram_timing_acceptance import round_trip
from diagram_wireviz_wiring_acceptance import drag, held_drag, save_exact
from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance,
)

ENERGY = (EXAMPLES / "energy.mermaid").read_bytes()


def starter(session, path):
    start_example(session, "01-blank", "Energy flows")
    save_exact(session, path, ENERGY, "Energy flows produces the repository example")
    # The native Sankey render exposes the Notes control after replacing
    # the starter gallery's previous preview.
    session.observe("started", ["Rendered", "Inverter", "Balanced", "Notes"])
    session.key("z", "ctrl")
    save_exact(session, path, b"", "Undo starter restores an empty file")
    session.observe("empty-again", ["Mermaid"])


def balance(session, path):
    session.click(583, 203)  # Find the flow by its amount.
    session.key("4")
    session.key("8")
    session.observe("filtered", ["Solar", "result"])
    session.key("Return")
    session.observe("found", ["Solar", "Amount", "output"])
    replace_field(session, 928, 313, "108")
    session.key("Return")
    changed = ENERGY.replace(b"Solar,Inverter,48", b"Solar,Inverter,108")
    save_exact(session, path, changed, "Set the exact input amount")
    session.observe("specified", ["Amount", "Inverter"])
    session.click(859, 277)  # To
    session.observe("unbalanced", ["Inverter", "Balance outputs"])
    session.click(880, 309)
    scaled = changed.replace(b"Inverter,Losses,5", b"Inverter,Losses,10")
    scaled = scaled.replace(b"Inverter,Panel,55", b"Inverter,Panel,110")
    round_trip(session, path, "balanced", scaled, ["Balanced", "Inverter"])
    session.key("z", "ctrl")
    save_exact(session, path, ENERGY, "The second Undo restores the original input")


def flows(session, path):
    session.observe("opened", ["Rendered", "Inverter", "Balanced"], timeout_seconds=45)
    session.click(310, 393)
    session.observe("flow", ["Solar", "Amount", "output"])
    with held_drag(session, (310, 393), (310, 415)):
        session.key("Escape")
        session.observe("cancelled", ["Solar", "Amount", "output"], preserve_pointer=True)
    save_exact(session, path, ENERGY, "Cancelling a drag leaves the original file alone")
    with held_drag(session, (310, 393), (310, 365)):
        session.observe("held", ["Amount", "Release"], preserve_pointer=True)
        assert path.read_bytes() == ENERGY
    resized = ENERGY.replace(b"Solar,Inverter,48", b"Solar,Inverter,58")
    round_trip(session, path, "resized", resized, ["Amount", "Solar"])

    session.click(310, 393)
    session.key("Right")
    session.observe("endpoint", ["Inverter", "Balanced"])
    session.key("Left")
    session.key("Down")
    session.key("minus")
    smaller = ENERGY.replace(b"Battery,Inverter,12", b"Battery,Inverter,11")
    round_trip(session, path, "keyboard", smaller, ["Amount", "Battery"])

    session.click(310, 393)
    drag(session, (339, 396), (181, 598))
    moved = ENERGY.replace(b"Solar,Inverter,48", b"Solar,Grid,48")
    round_trip(session, path, "rewired", moved, ["Amount", "Grid"])

    drag(session, (180, 379), (180, 601))
    round_trip(session, path, "connected", ENERGY + b"Solar,Grid,1\n", ["Amount", "Grid"])

    session.click(385, 416)
    replace_field(session, 912, 240, "Panel, east")
    session.key("Return")
    renamed = ENERGY.replace(b"Inverter", b'"Panel, east"')
    round_trip(session, path, "renamed", renamed, ["Balanced", "Panel"])

    session.click(310, 393)
    replace_field(session, 902, 379, "Meter")
    session.click(1025, 378)
    split = ENERGY.replace(b"Solar,Inverter,48", b"Solar,Meter,48\nMeter,Inverter,48")
    round_trip(session, path, "split", split, ["Amount", "Meter"])

    session.click(283, 205)  # + Flow
    replace_field(session, 922, 241, "Turbine")
    replace_field(session, 925, 275, "Panel")
    replace_field(session, 920, 314, "16.25")
    session.key("Return")
    added = ENERGY + b"Turbine,Panel,16.25\n"
    round_trip(session, path, "added", added, ["Amount", "Turbine"])
    balance(session, path)


def main():
    args = application_arguments(
        __doc__, Path("target/debug/clip-file-manager"),
        lambda parser: parser.add_argument("--starter", action="store_true"),
    )
    output, root = media_fixture_directory(args)
    path = root / "transfer.mermaid"
    path.write_bytes(b"" if args.starter else ENERGY)

    def exercise(session, _):
        session.observe("folder", [])
        session.click(430, 265)
        session.key("Home")
        session.key("Return")
        (starter if args.starter else flows)(session, path)
        session.key("Escape")
        session.observe("folder-return", ["Folder previews"])

    return run_application_acceptance(args, output, root, exercise, "Mermaid Sankey flows")


if __name__ == "__main__":
    raise SystemExit(main())
