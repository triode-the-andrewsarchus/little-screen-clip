#!/usr/bin/env python3
"""Exercise Symbolator in a private 1280×800 Files window."""

from functools import partial

from diagram_builder_acceptance import find, run_editor_cases, write_text
from diagram_mermaid_acceptance import replace_field
from diagram_timing_acceptance import round_trip
from diagram_wireviz_wiring_acceptance import held_drag, save_exact

verify = partial(round_trip, restored=("Find a pin", "Drag across"))


def widths(session, path):
    source = path.read_bytes()
    session.click(536, 617)  # bus_io
    session.observe("bus", ["Bus width", "Flip range"])
    with held_drag(session, (723, 617), (755, 617)):
        session.observe("resizing", ["8 bits"], preserve_pointer=True)
        assert path.read_bytes() == source
    verify(session, path, "resized", source.replace(b"[3:0]", b"[7:0]"), ["Bus width"])

    session.click(536, 617)
    session.click(869, 553)
    verify(session, path, "flipped", source.replace(b"[3:0]", b"[0:3]"), ["Flip range"])

    session.click(536, 617)
    session.click(472, 203)  # Create a parameter for the selected bus.
    session.observe("new-width", ["New parameter", "Drive a port"])
    write_text(session, "ADDR_BITS")
    session.key("Return")
    linked = source.replace(b"WIDTH = 8)", b"WIDTH = 8,\n  parameter ADDR_BITS = 4)")
    linked = linked.replace(b"[3:0]", b"[ADDR_BITS-1:0]")
    verify(session, path, "created", linked, ["Default value", "Drives"])


def stream(session, path):
    source = path.read_bytes()
    session.click(401, 349)
    session.observe("dependencies", ["Drives 2 ports", "16 bits"])
    replace_field(session, 869, 321, "32")
    session.observe("proposal", ["Preview with a default of 32", "32 bits"])
    assert path.read_bytes() == source
    session.key("Return")
    verify(session, path, "new-default", source.replace(b"= 16", b"= 32"), ["32 bits"])

    with held_drag(session, (415, 370), (398, 501)):
        session.observe("connecting", ["Default value"], preserve_pointer=True)
        session.key("Escape")
    save_exact(session, path, source, "cancel a held parameter drag")
    with held_drag(session, (415, 370), (398, 501)):
        session.observe("linking", ["Drives 2 ports"], preserve_pointer=True)
    next_source = source.replace(b"[DATA_WIDTH-1:0] rx_data", b"[TAG_BITS-1:0] rx_data")
    verify(session, path, "linked", next_source, ["Use 4 bits"])

    find(session, "tx_tag")
    session.observe("found", ["Use 4 bits", "Bus width"])
    session.key("Left")  # Nearest pin in the opposite column is tx_ready.
    session.key("F2")
    write_text(session, "ack_tx")
    session.key("Return")
    verify(session, path, "renamed", source.replace(b"tx_ready", b"ack_tx"), ["Bus width"])


def groups(session, path):
    source = path.read_bytes()
    with held_drag(session, (456, 483), (462, 581)):
        session.observe("moving", ["Port section"], preserve_pointer=True)
        assert path.read_bytes() == source
    a = source.index(b"//# {{control")
    b = source.index(b"//# {{data")
    c = source.index(b"\n);")
    gap = b",\n  "
    expected = source[:a] + source[b:c] + gap + source[a:b - len(gap)] + source[c:]
    verify(session, path, "exchanged", expected, ["Port section", "Remove heading"])

    session.click(379, 204)  # Ready and valid bundle
    write_text(session, "aux")
    session.observe("bundle", ["New bundle", "Receiver", "Bus width"])
    session.key("Return")
    added = b""",
  //# {{data|Ready and valid}}
  input wire [7:0] aux_data,
  input wire aux_valid,
  output wire aux_ready"""
    verify(session, path, "grouped", source[:c] + added + source[c:], ["Port section"])


def codec(session, path):
    source = path.read_bytes()
    session.click(425, 424)  # One generic controls three pins in two declarations.
    session.observe("samples", ["Drives 3 ports", "17 bits"])
    session.key("F2")
    write_text(session, "FRAME_BITS")
    session.key("Return")
    next_source = source.replace(b"SAMPLE_BITS", b"FRAME_BITS", 3)
    verify(session, path, "scoped", next_source, ["Drives 3 ports", "17 bits"])

    session.click(220, 205)
    session.observe("pages", ["formatter"])
    x, y = session.word("pages", "formatter", tree=True)
    session.click(x + 4, y)
    session.observe("second", ["formatter", "Packed output"])
    find(session, "packet")
    session.observe("ascending", ["Flip range", "Bus width"])
    x, y = session.word("ascending", "Flip")
    session.click(x + 4, y)
    flipped = source.replace(b"0 to SAMPLE_BITS-1", b"SAMPLE_BITS-1 downto 0")
    verify(session, path, "descending", flipped, ["formatter", "Flip range"])


CASES = {
    "widths": ("module.symbolator.v", widths),
    "stream": ("stream.symbolator.v", stream),
    "groups": ("stream.symbolator.v", groups),
    "codec": ("codec.symbolator.vhdl", codec),
}


if __name__ == "__main__":
    raise SystemExit(run_editor_cases(__doc__, "Symbolator ·", CASES, ["Find a pin", "Drag across"]))
