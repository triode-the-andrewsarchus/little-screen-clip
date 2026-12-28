#!/usr/bin/env python3
"""Exercise the schema design surfaces on an isolated 1280×800 Files desktop."""

from pathlib import Path

from diagram_builder_acceptance import EXAMPLES, schema as link_existing_columns
from diagram_mermaid_acceptance import replace_field
from diagram_timing_acceptance import round_trip
from diagram_wireviz_wiring_acceptance import drag, held_drag, save_exact
from file_manager_acceptance import (
    application_arguments,
    media_fixture_directory,
    private,
    run_application_acceptance,
)


def write_text(session, text):
    private.run_checked(["wtype", "-d", "25", text, "-s", "160"], env=session.env)


def find(session, query):
    session.key("f", "ctrl")
    write_text(session, query)
    session.key("Return")


def classes(session, path):
    s = path.read_bytes()
    drag(session, (206, 468), (213, 501))
    moved = s.replace(b"        +String name\n", b"")
    moved = moved.replace(b"        #addLine", b"        +String name\n        #addLine")
    round_trip(session, path, "reordered", moved, ["Customer", "Name"])

    session.click(220, 447)
    session.click(985, 237)  # Method
    session.observe("method-form", ["Add to Customer", "Arguments"])
    write_text(session, "refund")
    session.key("Return")
    appended = s.replace(b"bool$\n", b"bool$\n        +refund() void\n")
    round_trip(session, path, "method-added", appended, ["refund", "Returns"])

    find(session, "placeOrder")
    session.observe("signature", ["Returns", "Arguments", "Receipt"])
    replace_field(session, 984, 235, "submit")
    replace_field(session, 977, 270, "Invoice")
    replace_field(session, 967, 304, "item: Order")
    session.key("Return")
    changed = s.replace(b"placeOrder(order: Order) Receipt", b"submit(item: Order) Invoice")
    round_trip(session, path, "signature-edited", changed, ["submit", "Invoice"])


def relationships(session, path):
    s = path.read_bytes()
    session.click(339, 481)
    session.observe("relationship", ["Relationship", "places", "Swap"])
    replace_field(session, 1088, 269, "1..3")
    replace_field(session, 931, 335, "forwards")
    session.key("Return")
    changed = s.replace(b'"0..*" Order : places', b'"1..3" Order : forwards')
    round_trip(session, path, "roles", changed, ["Relationship", "forwards"])

    session.click(356, 203)  # Matrix
    session.click(619, 307)  # Customer to Receipt
    session.observe("empty-cell", ["New connection", "Customer", "Receipt"])
    replace_field(session, 961, 338, "receives")
    session.key("Return")
    linked = s + b"    Customer --> Receipt : receives\n"
    round_trip(session, path, "matrix-link", linked, ["Relationship", "receives"])


def endpoints(session, path):
    s = path.read_bytes()
    session.click(222, 203)  # Link
    session.click(202, 481)
    session.click(701, 438)
    session.observe("picked", ["New connection", "Customer", "Receipt", "Add link"])
    replace_field(session, 953, 333, "receives")
    session.key("Return")
    link = s + b"    Customer --> Receipt : receives\n"
    round_trip(session, path, "connected", link, ["Relationship", "receives"])

    session.click(339, 481)
    session.click(1146, 269)
    session.observe("pick-target", ["Choose a card", "Escape"])
    session.click(703, 532)
    session.observe("target", ["Relationship", "Product", "Apply"])
    session.click(866, 371)
    rewired = s.replace(b"Order : places", b"Product : places")
    round_trip(session, path, "rewired", rewired, ["Relationship", "places"])


def isolated(session, path):
    s = path.read_bytes()
    find(session, "Scratch")
    session.observe("isolated", ["Scratch", "Remove class"])
    session.click(902, 307)
    session.observe("confirm", ["Cancel", "Remove the class"])
    session.key("Escape")
    session.observe("cancelled", ["Outline", "Scratch"])
    save_exact(session, path, s, "cancel keeps the entire declaration")
    session.click(902, 307)
    session.click(896, 270)
    removed = s.removesuffix(b"    class Scratch\n")
    round_trip(session, path, "removed", removed, ["Outline", "4 cards"])


def entities(session, path):
    s = path.read_bytes()
    session.click(883, 352)  # First relationship in the outline
    session.observe("multiplicity", ["Relationship", "Identifying", "Role"])
    session.click(842, 302)
    replace_field(session, 917, 336, "submits")
    session.key("Return")
    relation = s.replace(b"||--o{ ORDER : places", b'||..o{ ORDER : "submits"')
    round_trip(session, path, "non-identifying", relation, ["Identifying", "submits"])

    find(session, "customer_id")
    session.observe("attribute", ["Name", "Unique", "Comment"])
    session.click(927, 303)
    replace_field(session, 970, 236, "buyer_id")
    replace_field(session, 970, 335, "Owner")
    session.key("Return")
    edited = s.replace(b"customer_id FK, UK", b'buyer_id FK "Owner"')
    round_trip(session, path, "annotated", edited, ["Owner", "Comment"])

    session.click(132, 206)
    write_text(session, "STOCK")
    session.key("Return")
    added = s + b"    STOCK {\n        string id PK\n    }\n"
    round_trip(session, path, "new-entity", added, ["STOCK", "Name"])


def dbml(session, path):
    s = path.read_bytes()
    linked = link_existing_columns(session, s)
    round_trip(session, path, "existing-columns", linked, ["Relationship", "posts", "users"])

    drag(session, (610, 488), (255, 436))  # users.id onto the posts header
    session.observe("proposed-key", ["References", "users.id", "Name"])
    assert path.read_bytes() == s
    write_text(session, "editor_id")
    session.key("Return")
    added = s.replace(b"'draft']\n", b"'draft']\n  editor_id int [ref: > users.id]\n")
    round_trip(session, path, "foreign-key", added, ["Name", "editor_id"])

    session.click(292, 204)  # Move the posts card
    with held_drag(session, (286, 435), (295, 327)):
        session.observe("moving", ["Move", "Escape"], preserve_pointer=True)
    session.key("Escape")
    save_exact(session, path, s, "card positions stay in this design session")
    session.click(626, 464)
    session.key("Down")
    session.key("F2")
    write_text(session, "code")
    session.key("Return")
    revised = s.replace(b"id int [pk, increment]", b"code int [pk, increment]")
    revised = revised.replace(b"users.id", b"users.code")
    round_trip(session, path, "key-renamed", revised, ["Name", "code"])


def defaults(session, path):
    s = path.read_bytes()
    session.click(267, 528)
    session.observe("column-options", ["title", "draft", "Note"])
    replace_field(session, 1090, 335, "queued")
    replace_field(session, 972, 369, "unpublished")
    session.key("Return")
    tagged = s.replace(b"'draft'", b"'queued', note: 'unpublished'")
    round_trip(session, path, "tagged", tagged, ["queued", "unpublished"])

    session.click(609, 488)
    replace_field(session, 960, 268, "bigint")
    session.observe("dependent-columns", ["linked columns"])
    session.key("Return")
    changed = s.replace(b"id int [pk, increment]", b"id bigint [pk, increment]")
    changed = changed.replace(b"user_id int", b"user_id bigint")
    round_trip(session, path, "propagated", changed, ["bigint", "Name"])


def sampled(session, path):
    s = path.read_bytes()
    find(session, "id")
    session.observe("inherited", ["shared partial", "Connections"])
    session.key("Delete")
    save_exact(session, path, s, "inherited and sample-bearing fields are protected")
    find(session, "author_id")
    session.observe("record", ["sample data"])
    save_exact(session, path, s, "visiting a fixed record does not rewrite the file")


def plant(session, path):
    s = path.read_bytes()
    find(session, "checkout(")
    session.observe("operation", ["Arguments", "Receipt", "Shopping cart"])
    replace_field(session, 969, 272, "Invoice")
    replace_field(session, 953, 302, "amount: Decimal")
    session.key("Return")
    edited = s.replace(b"(payment: Payment): Receipt", b"(amount: Decimal): Invoice")
    round_trip(session, path, "operation-edited", edited, ["Invoice", "Arguments"])

    find(session, "Shopping cart")
    session.observe("class-alias", ["Name", "Display", "Shopping cart"])
    replace_field(session, 983, 268, "Basket")
    replace_field(session, 983, 303, "Personal basket")
    session.key("Return")
    renamed = s.replace(b"Cart", b"Basket").replace(b"Shopping cart", b"Personal basket")
    round_trip(session, path, "class-renamed", renamed, ["Display", "Personal basket"])


def erd(session, path):
    s = path.read_bytes()
    find(session, "birth_place_id")
    session.observe("foreign-field", ["Name", "Type", "Person"])
    replace_field(session, 965, 235, "place_id")
    replace_field(session, 934, 270, "integer")
    session.key("Return")
    edited = s.replace(b"+birth_place_id", b'+place_id {label: "integer"}')
    round_trip(session, path, "field-label", edited, ["Name", "integer"])


def nomnoml(session, path):
    s = path.read_bytes()
    find(session, "render")
    session.observe("member", ["Worker", "Arguments", "Returns"])
    replace_field(session, 968, 270, "Result")
    replace_field(session, 965, 301, "path: String")
    session.key("Return")
    edited = s.replace(b"+render()", b"+render(path: String): Result")
    round_trip(session, path, "operation", edited, ["Worker", "Result"])


def network(session, path):
    s = path.read_bytes()
    drag(session, (213, 488), (638, 447))  # gateway into the internal network
    shared = s.replace(b"  }\n}\n", b"    gateway;\n  }\n}\n")
    round_trip(session, path, "shared-host", shared, ["internal", "gateway"])
    find(session, "web")
    session.observe("interface", ["Name", "Address", "Connections"])
    replace_field(session, 961, 237, "frontend")
    replace_field(session, 961, 269, "192.0.2.88")
    session.key("Return")
    changed = s.replace(b"web [", b"frontend [").replace(b"192.0.2.20", b"192.0.2.88")
    round_trip(session, path, "host-renamed", changed, ["Address", "frontend"])


CASES = {
    "class": ("checkout-classes.mermaid", classes),
    "links": ("checkout-classes.mermaid", relationships),
    "endpoints": ("checkout-classes.mermaid", endpoints),
    "isolated": ("checkout-classes.mermaid", isolated),
    "entities": ("checkout-entities.mermaid", entities),
    "dbml": ("schema.dbml", dbml),
    "defaults": ("schema.dbml", defaults),
    "sampled": ("modern-schema.dbml", sampled),
    "plant": ("checkout-model.puml", plant),
    "erd": ("people.er", erd),
    "nomnoml": ("pipeline.nomnoml", nomnoml),
    "network": ("service.nwdiag", network),
}


def main():
    args = application_arguments(
        __doc__, Path("target/debug/clip-file-manager"),
        lambda parser: parser.add_argument("--example", choices=CASES, required=True),
    )
    out, root = media_fixture_directory(args)
    name, operate = CASES[args.example]
    original = (EXAMPLES / name).read_bytes()
    if args.example == "isolated":
        original += b"    class Scratch\n"
    path = root / name
    path.write_bytes(original)

    def check(session, _):
        session.observe("folder", [])
        session.click(434, 269)
        session.key("Home")
        session.key("Return")
        session.observe("opened", ["Outline", "Connections"], timeout_seconds=45)
        operate(session, path)
        assert path.read_bytes() == original
        session.key("Escape")
        session.observe("returned", ["Folder previews"])

    return run_application_acceptance(args, out, root, check, f"Schema · {args.example}")


if __name__ == "__main__":
    raise SystemExit(main())
