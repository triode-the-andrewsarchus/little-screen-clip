#!/usr/bin/env python3
"""Exercise XML diagram editors in private Files at 1280 × 800.

Choose --example drawio, compact, bpmn, umlet or umlet-dense and one appearance per fresh output
directory. The tests use scratch files, the private pointer and native workers.
Each accepted gesture is followed by a guarded Save and byte-exact Undo.
"""
from copy import deepcopy
from pathlib import Path
from xml.etree import ElementTree as ET

from diagram_builder_acceptance import EXAMPLES
from diagram_history_acceptance import saved
from diagram_mermaid_acceptance import replace_field
from diagram_requirements_acceptance import enter, native_tile
from diagram_wireviz_wiring_acceptance import held_drag, save_exact
from file_manager_acceptance import (
    application_arguments, media_fixture_directory, run_application_acceptance, wait_for,
)
from file_manager_columns_acceptance import resize


def ready(session, name, *, monochrome=False):
    """Wait for the native drawing, including the slower UMLet companion."""
    initial = None if name == "canvas" else native_tile(session.output / "canvas.png")

    def rendered():
        session.observe(name, ["Rendered"])
        image = native_tile(session.output / f"{name}.png")
        if initial:
            return initial.tobytes() == image.tobytes()
        colors = image.getcolors(image.width * image.height)
        paper = sum(n for n, rgb in colors if min(rgb) > 245)
        if monochrome:
            marks = sum(n for n, rgb in colors if max(rgb) < 180)
        else:
            marks = sum(n for n, rgb in colors if max(rgb) - min(rgb) > 27)
        return paper > 20000 and marks > 1500

    wait_for(rendered, f"{name} native XML diagram", timeout_seconds=35)


def undo(session, path, original, name):
    session.key("z", "ctrl")
    save_exact(session, path, original, f"one Undo restores all bytes after {name}")
    ready(session, name + "-undo")


def drawio(session, path, original):
    session.click(279, 240)
    session.observe("systems", ["Swimlane", "Cloud", "Package"])
    session.click(323, 287)
    session.key("Escape")
    session.click(462, 462, delay=0.04)
    session.click(462, 462)
    session.observe("inline", ["Edit label"])
    enter(session, "Verify")
    saved(session, path, "renamed", original.replace(b"Build and test", b"Verify"), [])
    undo(session, path, original, "label")

    session.click(383, 463)
    session.observe("connector", ["Auto route", "Straight", "Reverse"])
    session.click(1027, 421)
    arrow = original.replace(b"endArrow=block;", b"endArrow=diamond;", 1)
    saved(session, path, "diamond", arrow, [])
    undo(session, path, original, "arrow")

    session.click(270, 197)
    session.observe("rollback", ["Duplicate", "Previous image"])
    session.click(1044, 237)
    enter(session, "Recovery")
    start = original.index(b'  <diagram id="rollback"')
    body = original[start:original.index(b"</mxfile>")]
    copy = body.replace(b'id="rollback" name="Rollback"',
                        b'id="clip-page-1" name="Recovery"', 1)
    saved(session, path, "copied", original.replace(b"</mxfile>", copy + b"</mxfile>"), [])
    undo(session, path, original, "page")


def bpmn(session, path, original):
    session.click(177, 208)
    session.observe("tasks", ["Manual", "Script"])
    with held_drag(session, (422, 248), (382, 492)):
        session.observe("destination", [], preserve_pointer=True)

    def placement_saved():
        if path.read_bytes() == original:
            session.key("s", "ctrl")
            return False
        return True

    wait_for(placement_saved, "one lane-scoped insertion", timeout_seconds=30)
    root = ET.fromstring(path.read_bytes())
    assert root.find(".//{*}process[@id='packing']/{*}scriptTask[@id='clip1']") is not None
    members = root.findall(".//{*}lane[@id='shipping']/{*}flowNodeRef")
    assert [m.text for m in members] == ["manifest", "ready", "clip1"]
    box = root.find(".//{*}BPMNShape[@bpmnElement='clip1']/{*}Bounds")
    assert box is not None and box.attrib == dict(x="240", y="210", width="120", height="80")
    session.observe("inserted", ["Script"])
    undo(session, path, original, "insert")

    session.click(306, 393)
    session.observe("sequence", ["Auto route", "Reverse"])
    with held_drag(session, (331, 392), (494, 394)):
        session.observe("reattach", [], preserve_pointer=True)
    changed = original.replace(b"<incoming>a</incoming>", b"").replace(
        b"<incoming>b</incoming>", b"<incoming>b</incoming><incoming>a</incoming>"
    ).replace(b'targetRef="pack"', b'targetRef="packed"').replace(
        b'<di:waypoint x="156" y="95"/><di:waypoint x="220" y="95"/>',
        b'<di:waypoint x="138" y="77"/><di:waypoint x="138" y="46"/>'
        b'<di:waypoint x="465" y="46"/><di:waypoint x="465" y="70"/>'
    )
    saved(session, path, "rerouted", changed, [])
    undo(session, path, original, "flow")


def umlet(session, path, original):
    session.click(239, 413, delay=0.04)
    session.click(239, 413)
    session.observe("member", ["Edit line", "Method"])
    enter(session, "+token: Version")
    expected = original.replace(b"-revision: Identity", b"+token: Version")
    saved(session, path, "modified", expected, [])
    undo(session, path, original, "member")

    session.click(416, 426)
    session.observe("relation", ["Multiplicity", "Auto route"])
    session.click(1113, 385)
    composition = original.replace(b"lt=-&gt;", b"lt=&lt;&lt;&lt;&lt;&lt;-")
    saved(session, path, "composition", composition, [])
    undo(session, path, original, "composition")


def class_grid(template):
    """Scale the same class to an editable page whose outlined labels exceed 2 MiB."""
    book = ET.fromstring(template)
    example = book.find("element[id='UMLClass']")
    assert example is not None
    for old in book.findall("element"):
        book.remove(old)
    for index in range(80):
        item = deepcopy(example)
        row, column = divmod(index, 8)
        item.find("coordinates/x").text = str(30 + 200 * column)
        item.find("coordinates/y").text = str(40 + 140 * row)
        label = item.find("panel_attributes")
        label.text = label.text.replace("FileSource", f"FileSource{index + 1}")
        book.append(item)
    return ET.tostring(book, encoding="utf-8", xml_declaration=True)


def dense_umlet(session, path, original):
    session.click(1075, 503)
    session.observe("note", ["raster preview", "vector budget"])
    session.click(1075, 503)
    session.click(955, 242)
    enter(session, "FileSource80")
    session.observe("last-class", ["FileSource80", "Apply", "Method"])
    replace_field(session, 919, 242, "Catalog")
    session.click(1050, 242)
    expected = original.replace(b"FileSource80", b"Catalog")
    saved(session, path, "renamed", expected, ["Catalog"])
    undo(session, path, original, "renamed")


def compact(session, path, original):
    resize(session, 656, 460)
    session.observe("compact", ["Inspect", "Rendered", "Snap"])
    session.click(346, 364)  # The first rounded box on the fitted canvas.
    session.click(318, 197)
    session.observe("inspect", ["Rounded", "Outline", "Apply"])
    replace_field(session, 180, 274, "Inbox")
    session.click(311, 274)
    save_exact(session, path, original.replace(b'value="Source"', b'value="Inbox"'),
               "compact inspector edits only the selected shape")
    session.click(404, 198)
    session.observe("rendered", ["Rendered", "Inbox"])
    session.click(228, 196)
    session.observe("edited-canvas", ["Inspect", "Snap"])
    session.key("z", "ctrl")
    save_exact(session, path, original, "one Undo from the canvas restores the label")
    resize(session, 1000, 664)
    session.observe("expanded", ["Ellipse", "Source", "Preview", "Rendered"])


CASES = {
    "drawio": ("release.drawio", drawio),
    "bpmn": ("dispatch.bpmn", bpmn),
    "umlet": ("umlet/class-relations.uxf", umlet),
    "umlet-dense": ("umlet/class-relations.uxf", dense_umlet),
    "compact": ("pipeline.drawio", compact),
}


def main():
    args = application_arguments(
        __doc__, Path("target/debug/clip-file-manager"),
        lambda parser: parser.add_argument("--example", required=True, choices=CASES))
    out, root = media_fixture_directory(args)
    relative, test = CASES[args.example]
    source = (EXAMPLES / relative).read_bytes()
    if test is dense_umlet:
        source = class_grid(source)
    path = root / Path(relative).name
    path.write_bytes(source)

    def exercise(session, _):
        session.observe("folder", [])
        session.click(434, 269)
        session.key("Home")
        session.key("Return")
        session.ocr_regions = [
            ("inspector-ocr.png", (833, 183, 1180, 474)),
            ("native-header-ocr.png", (832, 476, 1050, 520)),
        ]
        ready(session, "canvas", monochrome=test is dense_umlet)
        test(session, path, source)

    return run_application_acceptance(args, out, root, exercise, f"XML layout {args.example}")


if __name__ == "__main__":
    raise SystemExit(main())
