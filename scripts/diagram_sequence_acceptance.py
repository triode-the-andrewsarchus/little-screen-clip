#!/usr/bin/env python3
"""Exercise timeline gestures on disposable sequence files in private Files.

Use a fresh --output-dir per example and appearance. The shared smoke suite
also checks fragment wrapping, declaration order, Mermaid and PlantUML.
"""

from diagram_builder_acceptance import EXAMPLES, run_editor_cases
from diagram_history_acceptance import saved
from diagram_mermaid_acceptance import replace_field
from diagram_schema_acceptance import artwork
from diagram_wireviz_wiring_acceptance import held_drag, save_exact
from file_manager_acceptance import private, wait_for


def timeline(session, name):
    # The editable timeline can be ready before the bundled renderer.
    # Check the browser's fill only in the actual preview pane.
    def ready():
        session.observe(name, ["Rendered", "Participant", "Find source"])
        return artwork(session.output / f"{name}.png", (217, 232, 251), 80,
                       (850, 534, 1160, 752))
    wait_for(ready, "sequence timeline and rendered browser header")


def checked(session, path, shot, expected, *words):
    saved(session, path, shot, expected, words)
    session.key("z", "ctrl")
    original = (EXAMPLES / path.name).read_bytes()
    save_exact(session, path, original, "one Undo restores every original byte")
    timeline(session, shot + "-undo")


def orders(session, path):
    source = path.read_bytes()
    timeline(session, "01-timeline")
    replace_field(session, 938, 228, "Hit")
    session.observe("01-search", ["Hit", "Outline"])
    session.click(882, 258)
    session.observe("01-jump", ["Message 3", "Return", "Call"])
    # The call and return share a statement but have distinct rows and labels.
    session.click(372, 360)
    session.observe("02-call", ["Message 1", "Return", "Inside"])
    session.key("p")
    session.observe("03-return", ["Message 4", "Call", "HTML"])
    session.key("Up")
    session.key("p")
    session.observe("04-nested", ["Message 2", "Find source", "Return"])
    session.key("Insert")
    session.observe("05-inside", ["Inside", "receiver", "Esc"])
    session.key("Left")
    session.key("Return")
    nested = source.replace(b'return="Hit"];',
                            b'return="Hit"] {\n      cache -> api [label = "Message"];\n    }')
    checked(session, path, "06-nested", nested, "Message 3", "Side note")

    session.click(594, 405)
    session.observe("07-pair", ["Message 2", "Return"])
    with held_drag(session, (709, 410), (245, 408)):
        session.key("Escape")
    session.observe("07-cancel-drag", ["Message 2", "Return", "cache"])
    session.key("s", "ctrl")
    assert path.read_bytes() == source
    with held_drag(session, (709, 410), (245, 408)):
        session.observe("08-reconnecting", ["Message 2", "Return"], preserve_pointer=True)
    checked(session, path, "09-redirect", source.replace(b"api => cache", b"api => client"),
            "Message 2", "Browser")

    session.click(594, 405)
    session.click(806, 403)
    session.observe("10-continue", ["Inside", "receiver", "Esc"])
    session.key("Escape")
    session.click(245, 310)
    session.observe("11-cancel", ["Participant", "Browser", "Send from here"])

    session.key("f", "ctrl")
    session.key("a", "ctrl")
    private.run_checked(["wtype", "-d", "25", "Missing", "-s", "180"], env=session.env)
    session.observe("12-empty", ["No matching", "notes"])
    session.key("a", "ctrl")
    private.run_checked(["wtype", "-d", "25", "Hit", "-s", "180"], env=session.env)
    session.key("Return")
    session.observe("13-jump", ["Message 3", "Return"])
    session.key("p")
    session.observe("14-back", ["Message 2", "Find source", "Return"])
    session.key("s", "ctrl")
    assert path.read_bytes() == source


def request(session, path):
    source = path.read_bytes()
    timeline(session, "01-timeline")
    # Before explicit arming, these two clicks appended an unintended message.
    session.click(245, 295)
    session.click(480, 295)
    session.observe("02-inspect", ["Participant", "service", "Send from here"])
    session.key("s", "ctrl")
    assert path.read_bytes() == source

    session.key("c")
    session.key("Right")
    session.observe("03-receiver", ["From service", "Esc", "cache"])
    session.key("Return")
    added = source.replace(b"\n}\n", b'\n  service -> cache [label = "Message"];\n}\n')
    checked(session, path, "04-sent", added, "Message 5", "Wrap")

    session.click(594, 410)
    session.key("F2")
    session.key("a", "ctrl")
    private.run_checked(["wtype", "-d", "25", "Find diagram", "-s", "180"], env=session.env)
    session.key("Return")
    checked(session, path, "05-renamed", source.replace(b"Find source", b"Find diagram"),
            "Find diagram", "Message 2")

    session.click(594, 410)
    session.click(501, 239)
    replace_field(session, 144, 238, "Load")
    replace_field(session, 278, 238, "Loaded")
    session.click(806, 407)
    session.observe("06-continue", ["After", "receiver", "Esc"])
    session.click(478, 293)
    added = source.replace(b"  service <-- cache",
                           b'  cache => service [label = "Load", return = "Loaded"];\n  service <-- cache')
    checked(session, path, "07-pair", added, "Message 3", "Loaded")


CASES = {
    "orders": ("orders.seqdiag", orders),
    "request": ("request.seqdiag", request),
}


if __name__ == "__main__":
    raise SystemExit(run_editor_cases(__doc__, "Sequence", CASES, ["Participant", "Rendered"],
                                      return_to_folder=False))
