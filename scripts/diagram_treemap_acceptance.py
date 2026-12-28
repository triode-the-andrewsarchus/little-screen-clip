#!/usr/bin/env python3
"""Exercise the Mermaid treemap on a private 1280×800 Files desktop."""
from diagram_builder_acceptance import EXAMPLES
from diagram_mermaid_acceptance import replace_field, run_example_acceptance
from diagram_timing_acceptance import round_trip
from diagram_wireviz_wiring_acceptance import drag, held_drag, save_exact

STORAGE = (EXAMPLES / "storage.mermaid").read_bytes()
VISIBLE = ["Disk usage", "Outline", "Video", "Value"]
MEDIA = (145, 282)
VIDEO = (315, 400)
AUDIO = (445, 617)
PHOTOS = (229, 617)
WORKSPACE = (728, 311)


def redistribute(session, path):
    grip = (359, 617)
    with held_drag(session, grip, (390, 617)):
        session.key("Escape")
        session.observe("cancelled", ["Value", "Split", "Video"], preserve_pointer=True)
    save_exact(session, path, STORAGE, "Escape leaves all original amounts intact")

    with held_drag(session, grip, (317, 617)):
        session.observe("balanced", ["Release", "Esc"], preserve_pointer=True)
        assert path.read_bytes() == STORAGE
    pair = STORAGE.replace(b'"Photos": 18', b'"Photos": 15').replace(b'"Audio": 12', b'"Audio": 15')
    round_trip(session, path, "redistributed", pair, ["Disk usage", "Value"])

    drag(session, (535, 498), (462, 498))
    # Share a 100 GB total across two halves with eight descendant items.
    changed = STORAGE
    for name, old, new in [
        ("Video", 30, 25), ("Photos", 18, 15), ("Audio", 12, 10),
        ("Builds", 12, 15), ("Design", 8, 10), ("Code", 6, 8),
        ("Tools", 9, 11), ("Logs", 5, 6),
    ]:
        changed = changed.replace(f'"{name}": {old}'.encode(), f'"{name}": {new}'.encode())
    round_trip(session, path, "halves", changed, ["Media", "Projects"])

    session.click(*MEDIA)
    replace_field(session, 945, 276, "30")
    session.key("Return")
    scaled = STORAGE.replace(b'"Video": 30', b'"Video": 15').replace(b'"Photos": 18', b'"Photos": 9')
    scaled = scaled.replace(b'"Audio": 12', b'"Audio": 6')
    round_trip(session, path, "scaled", scaled, ["Scale", "Media"])


def navigate(session, path):
    session.click(*WORKSPACE, delay=0.04)
    session.click(*WORKSPACE)
    session.observe("nested", ["Design", "Code", "Value"])
    session.key("BackSpace")
    session.observe("projects", ["Builds", "Workspace", "Name"])
    session.key("BackSpace")
    session.observe("top", ["Video", "Media"])
    session.click(*VIDEO, delay=0.04)
    session.click(*VIDEO)
    for key in ("2", "7", "Return"):
        session.key(key)
    exact = STORAGE.replace(b'"Video": 30', b'"Video": 27')
    round_trip(session, path, "exact", exact, ["Video", "Value"])

    session.click(*VIDEO)
    session.key("Down")
    session.key("minus")
    step = STORAGE.replace(b'"Photos": 18', b'"Photos": 17')
    round_trip(session, path, "key-step", step, ["Photos", "Value"])


def reorganize(session, path):
    with held_drag(session, AUDIO, (581, 586)):
        session.observe("moving", ["Move into System"], preserve_pointer=True)
    line = b'        "Audio": 12\n'
    logs = b'        "Logs": 5:::cache\n'
    moved = STORAGE.replace(line, b"").replace(logs, logs + line)
    round_trip(session, path, "moved", moved, ["Audio", "Value"])

    drag(session, PHOTOS, AUDIO)
    photos = b'        "Photos": 18\n'
    swapped = STORAGE.replace(photos + line, line + photos)
    round_trip(session, path, "exchanged", swapped, ["Photos", "Value"])

    drag(session, WORKSPACE, MEDIA)
    group = b'        "Workspace"\n            "Design": 8\n            "Code": 6\n'
    branch = STORAGE.replace(group, b"").replace(line, line + group)
    round_trip(session, path, "branch", branch, ["Workspace", "Scale"])


def create(session, path):
    session.click(*MEDIA, delay=0.04)
    session.click(*MEDIA)
    session.observe("media", ["Photos", "Audio", "Video"])
    session.click(250, 203)  # + Item in Media
    replace_field(session, 280, 259, "Movies")
    session.key("Return")
    item = STORAGE.replace(b'    "Projects"', b'        "Movies": 1\n    "Projects"')
    round_trip(session, path, "item", item, ["Movies", "Name"])

    session.click(331, 203)  # + Group at top level
    replace_field(session, 365, 259, "Documents")
    replace_field(session, 365, 295, "Invoices")
    session.key("Return")
    new = b'    "Documents"\n        "Invoices": 1\n'
    group = STORAGE.replace(b"\n    classDef", new + b"\n    classDef")
    round_trip(session, path, "group", group, ["Documents", "Name"])

    session.click(*VIDEO)
    session.click(866, 325)  # Split Video
    replace_field(session, 903, 380, "Clips")
    session.key("Return")
    split = STORAGE.replace(b'"Video": 30', b'"Video": 15\n        "Clips": 15')
    round_trip(session, path, "split", split, ["Clips", "Value"])


def outline(session, path):
    session.click(*VIDEO)
    session.click(1033, 324)
    session.click(1044, 417)  # cache
    styled = STORAGE.replace(b'"Video": 30', b'"Video": 30:::cache')
    round_trip(session, path, "styled", styled, ["Video", "Value"])

    session.click(409, 203)
    session.observe("outline", ["Media", "Audio", "Code"])
    session.click(172, 380)  # Audio
    replace_field(session, 946, 238, "Podcasts")
    session.key("Return")
    renamed = STORAGE.replace(b'"Audio"', b'"Podcasts"')
    round_trip(session, path, "renamed", renamed, ["Podcasts", "Value"])
    session.click(172, 380)
    session.click(980, 360)  # Remove just this item.
    removed = STORAGE.replace(b'        "Audio": 12\n', b"")
    round_trip(session, path, "removed", removed, ["Media", "Name"])


def storage(session, path):
    session.observe("opened", VISIBLE, timeout_seconds=45)
    redistribute(session, path)
    navigate(session, path)
    reorganize(session, path)
    create(session, path)
    outline(session, path)


if __name__ == "__main__":
    raise SystemExit(run_example_acceptance(
        __doc__, "Disk usage", STORAGE, storage, VISIBLE,
    ))
