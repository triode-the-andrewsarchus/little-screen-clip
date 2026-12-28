#!/usr/bin/env python3
"""Exercise a graphical edit, Save and byte-exact Undo on the private desktop.

Use a separate output directory for each --example and --appearance. Positions
are in the harness's 1280 x 800 Files window with its default panel widths.
"""
from pathlib import Path

from diagram_mermaid_acceptance import replace_field
from diagram_wireviz_wiring_acceptance import drag, save_exact
from file_manager_acceptance import (
    application_arguments, media_fixture_directory, private, run_application_acceptance,
)

EXAMPLES = Path(__file__).resolve().parents[1] / "docs/examples/diagrams"


def write_text(session, text):
    private.run_checked(["wtype", "-d", "25", text, "-s", "160"], env=session.env)


def find(session, query):
    session.key("f", "ctrl")
    write_text(session, query)
    session.key("Return")


def pinned_flow(y):
    return (b'Step1: box "Source" at (0,0); Step2: box "Native renderer" at (1.25,' + y +
            b'); Step3: box "Preview" at (2.5,0)\n'
            b'arrow from Step1 to Step2 chop\narrow from Step2 to Step3 chop\n')


def pikchr(session, _):
    session.observe("flow", ["Free layout", "Append"])
    session.click(402, 202)
    drag(session, (463, 480), (463, 325))
    return pinned_flow(b"0.75")


def pikchr_link(session, _):
    session.observe("flow", ["Free layout", "Append"])
    session.click(266, 201)
    session.observe("link", ["Link shapes", "Straight"])
    drag(session, (206, 480), (718, 480))
    return pinned_flow(b"0") + b"arrow from Step1 to (0,0.65) then to (2.5,0.65) then to Step3 chop\n"


def pikchr_label(session, source):
    session.observe("flow", ["Outline", "Queue"])
    session.click(750, 416)
    session.observe("report", ["Fit label", "Report box"])
    replace_field(session, 872, 229, "Publish")
    session.key("Return")
    return source.replace(b'"Report"', b'"Publish"')


def symbolator(session, source):
    drag(session, (400, 525), (688, 525))
    return source.replace(b"input wire enable", b"output wire enable")


def symbolator_swap(session, source):
    drag(session, (392, 496), (400, 525))
    return source.replace(b"reset_n,\n  input wire enable",
                          b"enable,\n  input wire reset_n")


def symbolator_section(session, source):
    session.click(458, 478)
    session.observe("section", ["Remove heading", "Port section"])
    session.click(902, 288)
    return source.replace(b"control|Control", b"#d0ebff|Control")


def symbolator_split(session, source):
    session.click(421, 534)
    session.observe("pin", ["Bus width", "Remove port"])
    session.click(920, 296)
    session.click(951, 361)
    session.click(866, 476)
    return source.replace(
        b"left_in, right_in : in std_logic_vector(WIDTH-1 downto 0)",
        b"left_in : in std_logic_vector(WIDTH-1 downto 0);\n"
        b"      right_in : out std_logic_vector(7 downto 0)")


def lini(session, source):
    session.click(190, 203)
    session.observe("connect", ["Forward", "Browse"])
    drag(session, (345, 445), (625, 515))
    return source + b"client.a -> cache\n"


def lini_label(session, source):
    session.click(450, 511)
    session.observe("line", ["Connection", "Open"])
    replace_field(session, 930, 348, "Start")
    session.click(1045, 348)
    return source.replace(b'"Open"', b'"Start"')


def lini_add(session, source):
    session.click(289, 345)
    session.observe("group", ["client", "Routing"])
    replace_field(session, 279, 238, "Retry")
    session.click(464, 240)
    session.observe("child", ["Retry", "Offset"])
    return source.replace(b"\n]\n", b'\n    |box#step1| "Retry"\n]\n')


def lini_grid(session, source):
    session.click(1019, 229)
    session.observe("grid", ["Columns"])
    return source.replace(b"direction: row", b"layout: grid; columns: repeat(2)")


def lini_move(session, source):
    session.click(412, 201)
    drag(session, (215, 495), (215, 404))
    session.observe("offset", ["Offset", "Reset"])
    return source.replace(b"{ fill: --sky", b"{ translate: 0 -64; fill: --sky")


def tikz(session, source):
    session.observe("figure", ["Drag to move or bend"])
    session.click(205, 239)
    session.observe("tool", ["Auto", "Forward"])
    drag(session, (220, 368), (714, 368))
    end = b"\\end{tikzpicture}"
    return source.replace(end, b"  \\draw[->] (source) to[bend left=22] (preview);\n" + end)


def tikz_move(session, source):
    session.observe("figure", ["Drag to move or bend"])
    session.click(345, 206)
    drag(session, (461, 358), (532, 287))
    return source.replace(b"at (3.5,0)", b"at (4.5,1)")


def tikz_curve(session, source):
    session.observe("figure", ["Drag to move or bend"])
    session.click(345, 206)
    session.click(397, 578)
    session.observe("curve", ["Handle 1", "Handle 2"])
    drag(session, (427, 528), (427, 493))
    return source.replace(b"controls (1,1)", b"controls (1,1.5)")


def use_cases(session, source):
    drag(session, (207, 497), (683, 522))
    return source.replace(b"@enduml", b"reader --> Info\n@enduml")


def components(session, source):
    session.click(462, 586)
    session.observe("component", ["Component", "Inside"])
    replace_field(session, 985, 240, "Render")
    session.click(861, 274)
    return source.replace(b"[Preview worker]", b"[Render]")


def c4(session, source):
    session.click(585, 444)
    session.observe("link", ["Technology", "Reverse"])
    replace_field(session, 941, 310, "Unix socket")
    session.click(862, 345)
    return source.replace(b'"IPC"', b'"Unix socket"')


def architecture(session, source):
    session.click(627, 369)
    session.observe("system", ["Contains", "File manager"])
    session.click(205, 242)
    session.observe("palette", ["Container", "Component"])
    session.click(155, 353)
    session.observe("target", ["File manager", "Element name"])
    replace_field(session, 431, 242, "Export")
    session.click(533, 242)
    return source.replace(b'        }\n        reader ->',
                          b'            item1 = container "Export"\n        }\n        reader ->')


def kanban(session, source):
    drag(session, (198, 321), (455, 423))
    card = b"    docs[Write guide]@{ assigned: 'Ada', priority: 'High' }\n"
    return source.replace(card, b"").replace(b"  done", card + b"  done")


def journey(session, source):
    drag(session, (475, 551), (475, 452))
    return source.replace(b"Read diff: 3", b"Read diff: 5")


def timeline(session, source):
    drag(session, (212, 511), (439, 539))
    return source.replace(b" : Order parts", b"").replace(
        b"Assemble", b"Assemble : Order parts")


def mindmap(session, source):
    drag(session, (594, 419), (325, 479))
    branch = b"    Inspect\n      Preview\n      Compare\n"
    moved = b"      Inspect\n        Preview\n        Compare\n"
    return source.replace(branch, b"").replace(b"    Share", moved + b"    Share")


def pie(session, source):
    drag(session, (416, 699), (296, 630))
    return source.replace(b": 32", b": 38").replace(b": 18", b": 12")


def xy(session, source):
    # Wednesday's line point sits inside the bar. The marker wins the hit.
    drag(session, (485, 467), (485, 388))
    return source.replace(b"10, 14, 16", b"10, 19, 16")


def quadrant(session, source):
    drag(session, (324, 543), (627, 355))
    return source.replace(b"Export: [0.25, 0.35]", b"Export: [0.8, 0.8]")


def schedule(session, source):
    # Move a fixed start. Two successor bars move with it. The authored
    # dependency rules and the parallel task keep their original tokens.
    drag(session, (352, 372), (439, 372))
    return source.replace(b"2026-08-01", b"2026-08-03", 1)


def states(session, source):
    # The drag must take keyboard focus away from the event field so that
    # Ctrl+Z reverts the transition in one step.
    replace_field(session, 284, 242, "Cancel")
    drag(session, (475, 648), (475, 416))
    return source + b"    Paused --> Idle : Cancel\n"


def chart(session, source):
    session.click(191, 206)
    session.observe("records", ["Inline data", "latency"])
    drag(session, (155, 359), (155, 272))
    return source.replace(b'"latency": 12', b'"latency": 22.5', 1)


def channel(session, source):
    # Rebind color on the native preview while retaining the explicit range.
    session.observe("rendered", ["Latency by renderer"], timeout_seconds=45)
    drag(session, (142, 354), (979, 425))
    return source.replace(b'"color": {"field": "phase"', b'"color": {"field": "renderer"')


def scale(session, source):
    # The private scale and the mark must change together.
    session.observe("rendered", ["throughput"], timeout_seconds=45)
    drag(session, (224, 354), (794, 460))
    return source.replace(b'"field": "budget"', b'"field": "ms"')


def plan(session, source):
    drag(session, (386, 512), (386, 616))
    return (source.replace(b'x="130" y="90"', b'x="130" y="170"')
            .replace(b'x="130" y="130"', b'x="130" y="210"')
            .replace(b'x="250" y="130"', b'x="250" y="210"'))


def drawio(session, source):
    drag(session, (467, 512), (462, 607))
    return source.replace(b'relative="1" as="geometry"/>',
                          b'relative="1" as="geometry"><Array as="points">'
                          b'<mxPoint x="190" y="120"/></Array></mxGeometry>')


def umlet(session, source):
    session.click(252, 440)
    session.observe("class", ["Method", "Member"])
    session.click(928, 348)
    replace_field(session, 1041, 348, "+write(): bool")
    session.click(1129, 348)
    return source.replace(b"+read(): Bytes", b"+read(): Bytes\n+write(): bool")


def box(session, source):
    session.click(185, 206)
    session.observe("box", ["Box label"])
    drag(session, (199, 382), (321, 432))
    return source + (b"\n\n       +-----------+\n"
                     b"       |           |\n"
                     b"       |           |\n"
                     b"       +-----------+\n")


def grid_arrow(session, source):
    session.click(240, 207)
    session.observe("arrow", ["Horizontal first", "Vertical first"])
    drag(session, (182, 315), (609, 315))
    wall = source.rindex(b"+----------+") + 5
    return (source[:wall] + b"+" + source[wall + 1:]
            + b"     |" + b" " * 42 + b"^\n"
            + b"     |" + b" " * 42 + b"|\n"
            + b"     +" + b"-" * 42 + b"+\n")


def grid_label(session, source):
    session.click(392, 312, delay=0.04)
    session.click(392, 312)
    session.observe("label", ["Cancel"])
    replace_field(session, 167, 235, "Engine")
    session.key("Return")
    return source.replace(b"Native renderer", b"Engine         ")


def grid_copy(session, source):
    session.click(172, 311)
    session.click(186, 240)
    drag(session, (172, 311), (392, 419))
    return source + b"\n\n\n" + b"".join(
        b" " * 22 + row[:12] + b"\n" for row in source.splitlines())


def goat_resize(session, source):
    session.click(242, 315)
    session.observe("source-box", ["Cells only"])
    drag(session, (282, 338), (299, 400))
    return (
        "    ╭─────────╮    ╭────────╮     ╭─────────╮\n"
        "○──►│ Source  ├───►│ Render ├────►│ Preview ├──●\n"
        "    │         │    ╰────────╯     ╰─────────╯\n"
        "    │         │\n"
        "    │         │\n"
        "    ╰─────────╯\n"
    ).encode()


def ditaa_color(session, source):
    session.click(205, 318)
    session.observe("document", ["Document"])
    session.click(568, 241)
    return source.replace(b"cBLU {d}", b"cGRE {d}")


def columns(session, source):
    from diagram_schema_acceptance import rendered
    rendered(session, "columns", ["Posts", "Users"], (10, 16, 38), minimum=3000)
    drag(session, (242, 476), (621, 561))
    return source + b"posts.post_id -> users.name\n"


def dot_canvas(session):
    from diagram_schema_acceptance import rendered
    rendered(session, "native", ["Graphviz"], (209, 244, 252), minimum=1800)


def chain(session, source):
    dot_canvas(session)
    session.click(606, 498)
    session.observe("chain", ["Split chain", "Solid"])
    session.click(1002, 376)
    session.observe("styled", ["Split chain", "Solid"])
    return source.replace(b"-> preview;", b'-> preview [color="#c94651"];')


def d2(session, source):
    from diagram_schema_acceptance import rendered
    rendered(session, "portal", ["Outline", "Browser"], (169, 213, 235), minimum=1500)
    session.click(589, 237)
    session.observe("link", ["New connections", "Dashed"])
    session.click(680, 297)
    replace_field(session, 678, 329, "Lookup")
    session.click(462, 414)
    drag(session, (365, 512), (750, 512))
    return source + b'desktop.browser -> store: "Lookup" { style.stroke-dash: 4 }\n'


def seq_return(session, source):
    session.click(571, 459)
    session.observe("return", ["Return", "Apply"])
    replace_field(session, 878, 264, "Read from disk")
    session.key("Return")
    return source.replace(b'return="Hit"', b'return="Read from disk"')


def seq_order(session, source):
    session.click(428, 206)
    drag(session, (714, 298), (240, 294))
    return source.replace(b'  browser [', b'  cache;\n  browser [').replace(
        b'  browser ->', b'  service;\n  browser ->')


def seq_loop(session, source):
    session.click(554, 418)
    session.click(1012, 205)
    session.observe("range", ["Through", "Condition"])
    session.click(978, 242)
    session.click(942, 316)
    replace_field(session, 882, 274, "Cold start")
    session.click(1001, 276)
    first = source.index(b"  service ->")
    end = source.index(b"  browser <--")
    body = b"".join(b"  " + line for line in source[first:end].splitlines(keepends=True))
    return source[:first] + b'  loop "Cold start" {\n' + body + b"  }\n" + source[end:]


def seq_branch(session, source):
    session.click(476, 547)
    session.observe("branch", ["Fragment", "invalid"])
    replace_field(session, 882, 264, "missing file")
    session.key("Return")
    return source.replace(b"else invalid", b"else missing file")


def seq_plantuml(session, source):
    session.click(308, 291)
    session.observe("actor", ["Browser", "Add note"])
    session.click(927, 278)
    return source.replace(b"participant Browser", b"participant Browser #b2f2bb")


def block_canvas(session, name="native"):
    from diagram_schema_acceptance import rendered
    rendered(session, name, ["Matrix", "Outline"], (217, 232, 251), minimum=2600)


def lane(session, source):
    block_canvas(session)
    session.click(336, 202)
    drag(session, (577, 546), (340, 551))
    session.observe("moved", ["Connections", "Author"])
    return source.replace(b"    review;\n", b"").replace(
        b"    publish;", b"    publish;\n    review;")


def lane_order(session, source):
    block_canvas(session)
    session.click(575, 357)
    session.observe("editor", ["Earlier", "Members"])
    session.click(865, 308)
    session.observe("first", ["Line 6", "Author"])
    start = source.index(b"  lane author")
    second = source.index(b"  lane editor")
    return source[:start] + source[second:-2] + source[start:second] + source[-2:]


def block(session, source):
    session.click(210, 202)
    session.observe("structure", ["Validation", "Drop a node"])
    drag(session, (718, 498), (466, 341))
    session.observe("member", ["Connections", "Validation"])
    return source.replace(b"  }\n", b"    preview;\n  }\n")


def graph(session, source):
    dot_canvas(session)
    drag(session, (206, 498), (717, 498))
    session.observe("connected", ["Connection", "Stroke"])
    return source.replace(b"}\n", b"    source -> preview;\n}\n")


def link(session, source):
    session.click(259, 202)
    session.observe("matrix", ["From row", "Native renderer"])
    session.click(646, 341)  # Source row, Preview column
    session.observe("linked", ["Connection", "Stroke"])
    return source.replace(b"}\n", b"    source -> preview;\n}\n")


def schema(session, source):
    # The left table starts with an integer primary key. A link between
    # these two matching fields has its own standalone reference.
    drag(session, (235, 474), (588, 488))
    return source + b"Ref: posts.id > users.id\n"


def rack(session, source):
    # Click-to-move and drag both use the same rack coordinates.
    session.click(360, 661)
    session.observe("selected", ["Start U", "Current"])
    session.click(360, 632)
    return source.replace(b"1: Switch", b"2: Switch")


def rack_height(session, source):
    session.click(466, 591)
    session.observe("resize", ["Height", "Weight"])
    drag(session, (474, 557), (474, 539))
    return source.replace(b"Render [2U", b"Render [3U")


def rack_move(session, source):
    drag(session, (250, 609), (650, 529))
    item = b'Edge switch [2U, 0.8A, 2kg];\n'
    return source.replace(b'    2: ' + item, b'').replace(
        b'  }\n}\n', b'    5: ' + item + b'  }\n}\n')


def packet(session, source):
    session.click(209, 434)
    session.observe("select", ["Start bit", "Duplicate"])
    drag(session, (249, 434), (277, 434))
    return source.replace(b"0-3: Version", b"0-5: Version").replace(b"4-7: Flags", b"6-7: Flags")


def packet_field(session, source):
    drag(session, (184, 556), (315, 556))
    session.observe("range", ["New field", "Start bit"])
    replace_field(session, 942, 241, "CRC")
    session.click(854, 348)
    return source.replace(b"\n}", b"\n  64-71: CRC;\n}")


def packet_split(session, source):
    session.click(406, 434)
    session.click(1000, 346)
    session.observe("partition", ["First width", "Split Length"])
    replace_field(session, 929, 297, "Check")
    session.click(865, 334)
    return source.replace(
        b"8-15: Length", b'8-11: Length [color = "#d9f0df"];\n  12-15: Check')


def bytefield(session, source):
    session.click(239, 373)
    session.observe("select", ["Span", "Duplicate"])
    drag(session, (324, 373), (398, 373))
    return source.replace(b'"Type" [:header {:span 2}', b'"Type" [:header {:span 3}').replace(
        b'"Flags" [:header {:span 2}', b'"Flags" [:header {:span 1}')


def byte_swap(session, source):
    drag(session, (508, 435), (583, 435))
    return source.replace(b"0x41 0x42", b"0x42 0x41")


def byte_hex(session, source):
    session.click(510, 438)
    session.observe("byte", ["Append byte", "Remove run"])
    replace_field(session, 931, 241, "7e")
    session.click(861, 310)
    return source.replace(b"0x41", b"0x7e")


CASES = {
    "pikchr": ("pipeline.pikchr", ["Wide canvas", "Connect"], pikchr),
    "pikchr-link": ("pipeline.pikchr", ["Wide canvas", "Connect"], pikchr_link),
    "pikchr-label": ("batch.pikchr", ["Wide canvas", "Connect"], pikchr_label),
    "symbolator": ("module.symbolator.v", ["Verilog", "Drag across"], symbolator),
    "symbolator-swap": ("module.symbolator.v", ["Verilog", "Drag across"], symbolator_swap),
    "symbolator-section": ("module.symbolator.v", ["Verilog", "Drag across"], symbolator_section),
    "symbolator-split": ("component.symbolator.vhdl", ["mixer", "Drag across"], symbolator_split),
    "lini": ("workbench.lini", ["Matrix", "Browse"], lini),
    "lini-label": ("workbench.lini", ["Matrix", "Browse"], lini_label),
    "lini-add": ("workbench.lini", ["Matrix", "Browse"], lini_add),
    "lini-grid": ("pipeline.lini", ["Matrix", "Native renderer"], lini_grid),
    "lini-move": ("pipeline.lini", ["Matrix", "Native renderer"], lini_move),
    "tikz": ("native-tikz.tikz", ["Matrix", "Curve"], tikz),
    "tikz-move": ("native-tikz.tikz", ["Matrix", "Curve"], tikz_move),
    "tikz-curve": ("native-tikz.tikz", ["Matrix", "Curve"], tikz_curve),
    "use-cases": ("use-cases.puml", ["Inspect metadata", "Matrix"], use_cases),
    "components": ("components.puml", ["Components", "Matrix"], components),
    "c4": ("containers.puml", ["Element name", "Matrix"], c4),
    "architecture": ("architecture.structurizr", ["Architecture", "Matrix"], architecture),
    "kanban": ("sprint.mermaid", ["Card title", "Priority"], kanban),
    "journey": ("review.mermaid", ["New person", "Review design"], journey),
    "timeline": ("release.mermaid", ["Event name", "Draft board"], timeline),
    "mindmap": ("ideas.mermaid", ["Find a topic", "Drag a branch"], mindmap),
    "pie": ("build-time.mermaid", ["Slice name", "Amount"], pie),
    "xy": ("reviews.mermaid", ["Daily reviews", "Category"], xy),
    "quadrant": ("priorities.mermaid", ["Add at center", "Release priorities"], quadrant),
    "schedule": ("build.mermaid", ["Schedule", "Draw a task"], schedule),
    "states": ("recorder.mermaid", ["Choice", "New transition"], states),
    "chart": ("native-vega-lite.vl.json", ["Style", "latency"], chart),
    "channel": ("native-vega-lite.vl.json", ["Fields", "Channels"], channel),
    "scale": ("native-vega.vega.json", ["Fields", "Channels"], scale),
    "drawio": ("pipeline.drawio", ["Source", "Preview", "Ellipse"], drawio),
    "umlet": ("umlet/class-relations.uxf", ["FileSource", "Preview", "Reader"], umlet),
    "plan": ("order.bpmn", ["Review order", "Approved"], plan),
    "grid": ("pipeline.svgbob", ["Overwrite", "Rendered"], box),
    "grid-label": ("pipeline.svgbob", ["Overwrite", "Rendered"], grid_label),
    "grid-arrow": ("pipeline.svgbob", ["Overwrite", "Rendered"], grid_arrow),
    "grid-copy": ("pipeline.svgbob", ["Overwrite", "Rendered"], grid_copy),
    "goat": ("unicode.goat", ["Overwrite", "Rendered"], goat_resize),
    "ditaa": ("shapes.ditaa", ["Overwrite", "Rendered"], ditaa_color),
    "columns": ("tables.d2", ["Posts", "Users"], columns),
    "chain": ("pipeline.gv", ["Graphviz", "Ports"], chain),
    "d2": ("portal.d2", ["Matrix", "Assign"], d2),
    "seq-return": ("orders.seqdiag", ["Participant", "HTML"], seq_return),
    "seq-order": ("request.seqdiag", ["Participant", "cache"], seq_order),
    "seq-loop": ("request.seqdiag", ["Participant", "cache"], seq_loop),
    "seq-branch": ("dispatch.mermaid", ["Participant", "Actor"], seq_branch),
    "seq-plantuml": ("sequence.puml", ["Participant", "Browser"], seq_plantuml),
    "lane": ("review.actdiag", ["Matrix", "Author"], lane),
    "lane-order": ("review.actdiag", ["Matrix", "Author"], lane_order),
    "block": ("pipeline.blockdiag", ["Matrix", "Validation"], block),
    "graph": ("pipeline.gv", ["Graphviz", "Ports"], graph),
    "schema": ("schema.dbml", ["posts", "users", "Connections"], schema),
    "matrix": ("pipeline.gv", ["Graphviz", "Ports"], link),
    "rack": ("server.rackdiag", ["Switch", "Storage"], rack),
    "rack-height": ("server.rackdiag", ["Switch", "Storage"], rack_height),
    "rack-move": ("lab.rackdiag", ["Build", "Storage"], rack_move),
    "packet": ("header.packetdiag", ["Bit offset", "Payload"], packet),
    "packet-field": ("header.packetdiag", ["Bit offset", "Payload"], packet_field),
    "packet-split": ("header.packetdiag", ["Bit offset", "Payload"], packet_split),
    "bytefield": ("packet.bytefield", ["Flags", "Payload"], bytefield),
    "byte-swap": ("packet.bytefield", ["Flags", "Payload"], byte_swap),
    "byte-hex": ("packet.bytefield", ["Flags", "Payload"], byte_hex),
}


# Some edits switch the inspector to the newly selected object. Undo
# returns to the original view, so keep both sets of checks.
SAVED_VISIBLE = {
    "schema": ["posts", "users", "Relationship", "Swap"],
}


def run_editor_cases(description, scope, cases, visible, *, shot="opened",
                     return_to_folder=True, prepare=None):
    """Open an owned example, run its checks, and require exact restoration.

    Map each --example key to (filename, check(session, path)). A prepare
    callback can adapt the fixture bytes for a case. The original single-edit
    suite supplies a distinct set of expectations for each gesture.
    """
    args = application_arguments(
        description, Path("target/debug/clip-file-manager"),
        lambda parser: parser.add_argument("--example", choices=cases, required=True))
    out, root = media_fixture_directory(args)
    if visible is None:
        name, visible, gesture = cases[args.example]
        check = None
    else:
        name, check = cases[args.example]
    source = (EXAMPLES / name).read_bytes()
    if prepare:
        source = prepare(args.example, source)
    path = root / Path(name).name
    path.write_bytes(source)

    def exercise(session, _):
        # The single fixture can gain a preview while the first row settles.
        # Focus the listing and select the first item using the keyboard.
        alternatives = [path.stem, path.suffix[1:], "Text & code"] if check is None else []
        session.observe("folder", [], alternatives)
        session.click(434, 269)
        session.key("Home")
        session.key("Return")
        session.observe(shot, visible, timeout_seconds=45)
        if check is None:
            expected = gesture(session, source)
            assert expected != source
            save_exact(session, path, expected, "gesture updates the intended source spans")
            session.observe("saved", SAVED_VISIBLE.get(args.example, visible), timeout_seconds=45)
            session.key("z", "ctrl")
            save_exact(session, path, source, "one Undo restores original source bytes")
            session.observe("undo", visible, timeout_seconds=45)
        else:
            check(session, path)
        assert path.read_bytes() == source
        if return_to_folder:
            session.key("Escape")
            session.observe("returned", ["Folder previews"])

    return run_application_acceptance(args, out, root, exercise, f"{scope} {args.example}")


def main():
    return run_editor_cases(__doc__, "Diagram designer", CASES, None,
                            shot="designer", return_to_folder=False)


if __name__ == "__main__":
    raise SystemExit(main())
