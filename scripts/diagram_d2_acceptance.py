#!/usr/bin/env python3
"""Exercise native D2 artwork in the private 1280×800 Files harness.

Run both examples in both appearances, with a separate output per pass.
Every proposal must pass the native renderer and a single Undo must restore
the original bytes, including the unedited statements and indentation.
"""
from pathlib import Path

from diagram_builder_acceptance import EXAMPLES
from diagram_history_acceptance import saved
from diagram_mermaid_acceptance import replace_field
from diagram_schema_acceptance import rendered
from diagram_wireviz_wiring_acceptance import drag, held_drag, save_exact
from file_manager_acceptance import (
    application_arguments, media_fixture_directory, private, run_application_acceptance,
)

BROWSER = (363, 512)
PREVIEW = (544, 512)
CACHE = (751, 512)
AUTHOR = (220, 519)
PREVIEW_BLUE = (169, 213, 235)
TABLE_HEADER = (10, 16, 38)


def native(session, path, shot):
    # A ready outline alone does not imply a pickable, current native frame.
    table = path.stem == "tables"
    expected = ["Posts", "Users"] if table else ["Assign", "Browser"]
    rendered(session, shot, ["Matrix", "Outline", *expected],
             TABLE_HEADER if table else PREVIEW_BLUE, minimum=1500)


def checked(session, path, shot, expected, *words):
    saved(session, path, shot, expected, words, marker="Matrix")
    session.key("z", "ctrl")
    original = (EXAMPLES / path.name).read_bytes()
    save_exact(session, path, original, f"one Undo restores the exact source before {shot}")
    native(session, path, shot + "-undo")


def portal(session, path, source):
    session.click(438, 512)
    session.observe("02-connection", ["Connection", "Inspect", "Dashed"])
    handle = (505, 512)
    with held_drag(session, handle, CACHE):
        session.observe("03-reconnecting", ["Connection"], preserve_pointer=True)
        session.key("Escape")
    session.observe("04-cancelled", ["Connection", "Inspect"])
    assert path.read_bytes() == source
    drag(session, handle, CACHE)
    checked(session, path, "05-reconnected",
            source.replace(b"browser -> preview", b"browser -> _.store"), "Connection", "Cache")

    session.click(462, 201)
    session.observe("06-assign", ["Drag into a group"])
    drag(session, PREVIEW, (591, 654))
    moved = (source.replace(b"  preview: ", b"  _.preview: ")
             .replace(b"browser -> preview", b"browser -> _.preview")
             .replace(b"desktop.preview <->", b"preview <->"))
    checked(session, path, "07-moved", moved, "Root")
    session.click(462, 201)

    session.click(*BROWSER)
    session.key("c")
    session.observe("08-keyboard", ["Choose a destination", "Escape"])
    for _ in range(3):
        session.key("Right")
    session.key("Return")
    checked(session, path, "09-linked", source + b"desktop.browser -> store\n", "Connection", "Cache")

    session.click(*BROWSER)
    session.click(135, 239)
    session.observe("10-symbols", ["Decision", "Storage", "Table", "Class"])
    session.click(232, 285)
    replace_field(session, 253, 237, "Confirm")
    session.click(441, 239)
    checked(session, path, "11-sibling",
            source + b'desktop.step1: "Confirm" { shape: diamond }\ndesktop.browser -> desktop.step1\n',
            "Confirm", "Decision")

    session.click(*BROWSER)
    session.key("F2")
    session.key("a", "ctrl")
    private.run_checked(["wtype", "-d", "26", "Files", "-s", "175"], env=session.env)
    session.key("Return")
    checked(session, path, "12-rename", source.replace(b"browser: Browser", b"browser: Files"),
            "Files", "Node")

    # The title sits above its frame. It must still select the group.
    session.click(449, 452)
    session.observe("13-heading", ["Group", "File manager"])
    replace_field(session, 245, 239, "Library")
    session.click(482, 239)
    checked(session, path, "14-child", source + b'desktop.step1: "Library"\n', "Library", "Node")


def tables(session, path, source):
    session.click(455, 519)
    session.observe("02-connection", ["Connection", "Author"])
    drag(session, (356, 519), (229, 475))
    checked(session, path, "03-rewired", source.replace(b"posts.user_id", b"posts.post_id"),
            "Connection", "Author")

    session.click(*AUTHOR)
    session.observe("04-field", ["Name", "Type", "Primary", "Connections"])
    replace_field(session, 950, 263, "owner")
    replace_field(session, 950, 298, "text")
    session.key("Return")
    renamed = (source.replace(b"user_id: int", b"owner: text")
               .replace(b"posts.user_id", b"posts.owner"))
    checked(session, path, "05-renamed", renamed, "owner", "Type")

    session.click(*AUTHOR)
    session.click(852, 405)
    columns = source.splitlines(keepends=True)
    columns[8], columns[9] = columns[9], columns[8]
    checked(session, path, "06-reordered", b"".join(columns), "Field", "Connections")

    session.click(*AUTHOR)
    session.click(1067, 369)
    checked(session, path, "07-constrained", source.replace(b"foreign_key", b"unique"),
            "Primary", "Connections")

    session.click(201, 435)
    session.observe("08-owner", ["New field", "Type", "Posts"])
    replace_field(session, 895, 360, "title")
    replace_field(session, 993, 360, "text")
    session.key("Return")
    checked(session, path, "09-added", source + b'posts."title": "text"\n', "title", "Type")


def main():
    examples = {"portal": portal, "tables": tables}
    args = application_arguments(
        __doc__, Path("target/debug/clip-file-manager"),
        lambda parser: parser.add_argument("--example", choices=examples, required=True))
    out, root = media_fixture_directory(args)
    path = root / (args.example + ".d2")
    source = (EXAMPLES / path.name).read_bytes()
    path.write_bytes(source)

    def exercise(session, _):
        session.observe("folder", [])
        session.click(434, 269)
        session.key("Home")
        session.key("Return")
        native(session, path, "01-native")
        examples[args.example](session, path, source)
        assert path.read_bytes() == source

    return run_application_acceptance(args, out, root, exercise, f"D2 {args.example}")


if __name__ == "__main__":
    raise SystemExit(main())
