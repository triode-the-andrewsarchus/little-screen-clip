#!/usr/bin/env python3
"""Exercise mixed Mermaid packet addresses on a private 1280×800 Files desktop."""
from diagram_builder_acceptance import EXAMPLES
from diagram_mermaid_acceptance import replace_field, run_example_acceptance
from diagram_timing_acceptance import round_trip
from diagram_wireviz_wiring_acceptance import drag, held_drag, save_exact

DATA = (EXAMPLES / "datagram.mermaid").read_bytes()
VISIBLE = ["Sensor datagram", "Descending", "Name", "Device ID"]
TYPE = (365, 326)
CHANNEL = (205, 437)
WRAPPED = (176, 548)


def exact(session, path, name, expected, *visible):
    round_trip(session, path, name, expected, ["Name", *visible])
    assert path.read_bytes() == DATA


def direct(session, path):
    grip = (463, 327)
    with held_drag(session, grip, (419, 327)):
        session.key("Escape")
        session.observe("cancelled", ["Name", "Split"], preserve_pointer=True)
    save_exact(session, path, DATA, "Escape discards the provisional boundary")
    with held_drag(session, grip, (549, 327)):
        session.observe("boundary", ["Boundary", "Release"], preserve_pointer=True)
        assert path.read_bytes() == DATA
    edited = DATA.replace(b"8-15:", b"8-19:").replace(b'+16: "Length"', b'+12: "Length"')
    exact(session, path, "resized", edited, "Type")

    with held_drag(session, CHANNEL, TYPE):
        session.observe("moving", ["Move Channel before Type"], preserve_pointer=True)
    moved = DATA.replace(b'    32-39: "Channel"\n', b"")
    moved = moved.replace(b'8-15: "Type"', b'8-15: "Channel"\n    16-23: "Type"')
    exact(session, path, "reordered", moved, "Channel")

    # Pick the smaller, second fragment of Device ID. Both fragments have
    # the same owner and editing changes exactly one declaration.
    session.click(*WRAPPED, delay=0.04)
    session.click(*WRAPPED)
    for key in (*"counter", "Return"):
        session.key(key)
    exact(session, path, "wrapped", DATA.replace(b"Device ID", b"counter"), "counter")


def controls(session, path):
    session.click(*TYPE)
    for key in ("Right", "Right", "Down"):
        session.key(key)
    session.observe("keyboard", ["Device ID", "Split"])
    session.key("minus")
    changed = DATA.replace(b"+32:", b"+31:").replace(b"72-79:", b"71-78:")
    changed = changed.replace(b"96-111:", b"95-110:").replace(b"112-127:", b"111-126:")
    exact(session, path, "narrowed", changed, "Device ID")

    session.click(*TYPE)
    session.click(932, 332)  # Change the source notation to +Width.
    session.click(962, 295)  # Four bits.
    replace_field(session, 929, 260, "Kind")
    session.key("Return")
    changed = DATA.replace(b'8-15: "Type"', b'+4: "Kind"')
    changed = changed.replace(b"32-39:", b"28-35:").replace(b"72-79:", b"68-75:")
    changed = changed.replace(b"96-111:", b"92-107:").replace(b"112-127:", b"108-123:")
    exact(session, path, "applied", changed, "Kind")

    session.click(617, 659)  # Checksum
    session.key("Delete")
    exact(session, path, "removed", DATA.replace(b'    112-127: "Checksum"\n', b""), "Reading")


def building(session, path):
    session.click(*TYPE)
    session.click(865, 381)  # Split
    drag(session, (376, 327), (332, 327))
    replace_field(session, 940, 260, "Tag")
    session.observe("splitting", ["Split field", "Cancel"])
    session.key("Return")
    split = DATA.replace(b'8-15: "Type"', b'8-9: "Type"\n    10-15: "Tag"')
    exact(session, path, "split", split, "Tag")

    session.click(*TYPE)
    session.click(1041, 381)  # Join next
    session.observe("joining", ["Keep Type", "Join"])
    session.click(1064, 458)
    joined = DATA.replace(b'8-15: "Type"\n    +16: "Length"', b'8-31: "Type"')
    exact(session, path, "joined", joined, "Type")

    session.click(*TYPE)
    session.click(945, 381)  # Insert after
    replace_field(session, 946, 260, "Sub")
    session.key("Return")
    inserted = DATA.replace(b'+16: "Length"', b'16-23: "Sub"\n    +16: "Length"')
    inserted = inserted.replace(b"32-39:", b"40-47:").replace(b"72-79:", b"80-87:")
    inserted = inserted.replace(b"96-111:", b"104-119:").replace(b"112-127:", b"120-135:")
    exact(session, path, "inserted", inserted, "Sub")

    session.click(*TYPE)
    session.click(392, 203)  # + Field
    replace_field(session, 942, 260, "Trailer")
    session.key("Return")
    exact(session, path, "appended", DATA + b'    128-135: "Trailer"\n', "Trailer")


def layout(session, path):
    def header(setting):
        return b"---\nconfig:\n  packet:\n    " + setting + b"\n---\n" + DATA

    session.click(413, 239)
    exact(session, path, "descending", header(b"bitOrder: descending"), "Descending")
    session.click(512, 239)
    exact(session, path, "numbers", header(b"showBits: false"), "Descending")
    session.click(282, 239)
    exact(session, path, "columns", header(b"bitsPerRow: 16"), "Descending")

    session.click(455, 202)  # List
    session.observe("fields", ["Bit range", "Device ID", "Checksum"])
    replace_field(session, 210, 240, "67")
    session.observe("filtered", ["Device ID", "Find"])
    session.click(250, 307)
    replace_field(session, 945, 260, "Sensor ID")
    session.key("Return")
    exact(session, path, "found", DATA.replace(b"Device ID", b"Sensor ID"), "Sensor ID")


def packet(session, path):
    session.observe("opened", VISIBLE, timeout_seconds=45)
    direct(session, path)
    controls(session, path)
    building(session, path)
    layout(session, path)


if __name__ == "__main__":
    raise SystemExit(run_example_acceptance(
        __doc__, "Datagram", DATA, packet, VISIBLE,
    ))
