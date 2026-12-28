#!/usr/bin/env python3
"""Check state transitions and read-only event walks on the private Files desktop."""
from diagram_builder_acceptance import run_editor_cases, write_text
from diagram_timing_acceptance import round_trip
from diagram_wireviz_wiring_acceptance import held_drag, save_exact


def transition(session, path):
    source = path.read_bytes()
    session.click(600, 472)
    session.observe("01-save-event", ["Insert on this transition"])
    with held_drag(session, (463, 387), (470, 645)):
        session.observe("02-target", ["Insert on this transition"], preserve_pointer=True)
        session.key("Escape")
    save_exact(session, path, source, "a cancelled rewire never submits the transition")
    with held_drag(session, (463, 387), (470, 645)):
        session.observe("03-paused", ["Insert on this transition"], preserve_pointer=True)
        assert path.read_bytes() == source
    redirected = source.replace(b"Recording --> Idle : Save", b"Recording --> Paused : Save")
    round_trip(session, path, "04-redirected", redirected, ["Insert on this transition", "Paused"], ["Choice", "Walk"])

    session.click(600, 472)
    session.observe("05-insert", ["Insert on this transition"])
    session.click(896, 382)
    write_text(session, "Verify")
    session.observe("06-name", ["Verify", "Insert on this transition"])
    session.click(1015, 382)
    indent = b"\n    " if path.suffix == ".mermaid" else b"\n"
    split = indent.join([b"Recording --> Verify : Save", b'state "Verify" as Verify', b"Verify --> Idle"])
    expected = source.replace(b"Recording --> Idle : Save", split)
    round_trip(session, path, "07-split", expected, ["Verify", "Loop"], ["Choice", "Walk"])


def walk(session, path):
    source = path.read_bytes()
    session.click(495, 241)
    session.observe("01-start", ["Next event", "Continue"])
    session.click(471, 415)
    session.observe("02-idle", ["Next event", "Finish", "Start"])
    session.click(434, 533)
    session.observe("03-recording", ["Next event", "Pause", "Save", "2 steps"])
    session.click(471, 657)
    session.observe("04-paused", ["Next event", "Resume"])
    session.key("Left")
    session.observe("05-step-back", ["2 steps", "Next event"])
    session.key("Escape")
    session.observe("06-editing", ["Transitions", "Loop"])
    save_exact(session, path, source, "walking and stepping back leave the document unchanged")


CASES = {
    "mermaid": ("recorder.mermaid", transition),
    "plantuml": ("recorder.puml", transition),
    "walk": ("recorder.mermaid", walk),
}


if __name__ == "__main__":
    raise SystemExit(run_editor_cases(
        __doc__, "State diagram ·", CASES, ["Choice", "Walk", "New transition"],
        return_to_folder=False))
