#!/usr/bin/env python3
"""Exercise workspace views and PlantUML authoring in the private 1280 × 800 Files harness."""
from pathlib import Path

from diagram_builder_acceptance import EXAMPLES
from diagram_chart_acceptance import checked, double_click
from diagram_history_acceptance import saved
from diagram_mermaid_acceptance import replace_field
from diagram_wireviz_wiring_acceptance import drag, held_drag, save_exact
from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance,
)


def requests(session, path, source):
    sender = (298, 342)
    receiver = (640, 342)
    with held_drag(session, sender, receiver):
        session.observe("02-sending", ["Interactions"], preserve_pointer=True)
        session.key("Escape")
    session.observe("03-cancelled", ["Interactions", "Show preview"])
    assert path.read_bytes() == source
    replace_field(session, 490, 284, "Final report")
    drag(session, receiver, sender)
    sent = source.replace(b'            app -> user "Show preview"',
                          b'            app -> user "Show preview"\n            app -> user "Final report"')
    saved(session, path, "04-reply", sent, ["Final report", "Earlier"])
    drag(session, (467, 553), (467, 462))
    reordered = source.replace(b'            app -> user "Show preview"',
                               b'            app -> user "Final report"\n            app -> user "Show preview"')
    checked(session, path, "05-earlier", reordered, "Final report")
    session.key("z", "ctrl")
    save_exact(session, path, source, "a second Undo restores the original request and reply")
    session.observe("06-restored", ["Show preview", "Requests"])
    double_click(session, 465, 466)
    session.observe("07-step", ["Earlier", "Interactions"])
    replace_field(session, 948, 313, "View details")
    session.key("Return")
    checked(session, path, "08-rename", source.replace(b"Show preview", b"View details"), "View details")


def pipeline(session, path, source):
    session.click(277, 203)
    session.observe("02-pipeline", ["Members", "Browser", "Preview worker"])
    session.click(850, 364)
    edited = source.replace(b"autoLayout lr", b"autoLayout lr\n            exclude previews")
    checked(session, path, "03-exclude", edited, "Members", "Browser")
    session.click(349, 204)
    session.observe("04-choose-view", ["System landscape", "Components", "Dynamic"])
    session.click(371, 242)
    page = (b'        systemLandscape "View1" {\n'
            b'            include *\n'
            b'            autoLayout lr\n        }\n')
    added = source.removesuffix(b"    }\n}\n") + page + b"    }\n}\n"
    checked(session, path, "05-landscape", added, "Landscape", "Members")


def deployment(session, path, source):
    session.click(850, 333)
    hidden = source.replace(b'include * autoLayout lr }', b'include * autoLayout lr \n            exclude gateway\n        }')
    checked(session, path, "02-exclude", hidden, "Members", "Gateway")
    double_click(session, 372, 513)
    session.observe("03-placement", ["Container instance", "Host A", "Instance of"])
    session.click(1027, 240)
    session.observe("04-references", ["Instance of", "Database"])
    session.click(953, 311)
    changed = source.replace(b"apiA = containerInstance api", b"apiA = containerInstance db")
    checked(session, path, "05-repointed", changed, "Instance of", "Database")
    session.click(203, 204)
    session.observe("06-model", ["Matrix", "Cloud region"])
    session.click(206, 244)
    session.observe("07-roles", ["Deployment node", "Infrastructure", "Container instance"])
    session.click(174, 604)
    session.observe("08-choice", ["API", "Cloud", "Add linked"])
    session.click(530, 243)
    inserted = source.replace(b"gateway -> apiA", b"item1 = containerInstance api\n                gateway -> apiA")
    checked(session, path, "09-placed", inserted, "Container instance", "Instance of")


def components(session, path, source):
    session.click(462, 513)
    with held_drag(session, (462, 544), (730, 510)):
        session.observe("01-reconnect", ["Renders"], preserve_pointer=True)
        assert path.read_bytes() == source
    relink = source.replace(b"browser --> preview : Renders", b"browser --> index : Renders")
    checked(session, path, "01-index", relink, "Renders", "Index")

    session.click(460, 580)
    session.observe("02-component", ["Style", "Preview worker"])
    session.click(949, 204)
    session.observe("03-roles", ["Interface", "Database", "Actor"])
    session.click(881, 313)
    changed = source.replace(b'[Preview worker] as preview', b'database "Preview worker" as preview')
    checked(session, path, "04-database", changed, "Database", "Style")
    session.click(460, 580)
    session.click(1054, 204)
    session.observe("05-style", ["Stereotype", "Fill color"])
    session.click(1028, 335)
    color = source.replace(b"as preview", b"as preview #d0ebff")
    checked(session, path, "06-fill", color, "Style", "Preview worker")
    session.click(431, 240)
    drag(session, (460, 580), (687, 600))
    line = b"[Preview worker] as preview\n"
    moved = source.replace(b"    " + line, b"").replace(b"reader -->", line + b"reader -->")
    checked(session, path, "07-outside", moved, "Preview worker", "Top level")


def use_cases(session, path, source):
    session.click(213, 239)
    session.observe("02-styles", ["Include", "Extend", "Association"])
    session.click(173, 348)
    drag(session, (410, 568), (410, 457))
    extended = source.replace(b"@enduml", b"Edit ..> Read : <<extend>>\n@enduml")
    saved(session, path, "03-extend", extended, ["Retarget", "Reverse"])
    session.click(1051, 203)
    session.observe("04-destinations", ["Inspect metadata", "Edit labels"])
    session.click(1001, 311)
    session.click(1119, 204)
    changed = extended.replace(b"Edit ..> Read", b"Edit ..> Info")
    checked(session, path, "05-retargeted", changed, "Inspect metadata")
    session.key("z", "ctrl")
    save_exact(session, path, source, "one more Undo restores the initial use cases")


def c4(session, path, source):
    session.click(585, 378)
    session.observe("02-browser", ["Technology", "Description"])
    session.click(946, 202)
    session.observe("03-types", ["Container", "Database", "Queue"])
    session.click(875, 313)
    changed = source.replace(b'Container(browser,', b'ContainerQueue(browser,')
    checked(session, path, "04-queue", changed, "Queue", "Technology")
    session.click(208, 202)
    session.observe("05-library", ["External", "Boundary", "Database"])


CASES = {
    "components": ("components.puml", ["Components", "Matrix"], components),
    "use-cases": ("use-cases.puml", ["Inspect metadata", "Matrix"], use_cases),
    "c4": ("containers.puml", ["Top level", "Matrix"], c4),
    "deployment": ("deployment.structurizr", ["Members", "Gateway", "Production"], deployment),
    "requests": ("requests.structurizr", ["Interactions", "Show preview"], requests),
    "pipeline": ("architecture.structurizr", ["Workspace", "Pipeline", "Matrix"], pipeline),
}


def exercise(session, root):
    filename, markers, gesture = CASES[args.example]
    path = root / filename
    session.observe("folder", [])
    session.click(434, 269)
    session.key("Home")
    session.key("Return")
    session.observe("01-initial", [*markers, "Rendered"], timeout_seconds=45)
    gesture(session, path, path.read_bytes())


if __name__ == "__main__":
    args = application_arguments(
        __doc__, Path("target/debug/clip-file-manager"),
        lambda parser: parser.add_argument("--example", choices=CASES, default="requests"),
    )
    output, fixture = media_fixture_directory(args)
    original = EXAMPLES / CASES[args.example][0]
    (fixture / original.name).write_bytes(original.read_bytes())
    raise SystemExit(run_application_acceptance(args, output, fixture, exercise, "Architecture editor"))
