#!/usr/bin/env python3
"""Check chart authoring in 1280 × 800 private Files, one example per invocation."""
from pathlib import Path

from diagram_builder_acceptance import EXAMPLES
from diagram_history_acceptance import saved
from diagram_mermaid_acceptance import start_example
from diagram_schema_acceptance import artwork, rendered
from diagram_wireviz_wiring_acceptance import drag, held_drag, save_exact
from file_manager_acceptance import (
    application_arguments, media_fixture_directory, private, run_application_acceptance,
)

BLUE = (41, 95, 152)
ROUTES = EXAMPLES / "routes.vl.json"
PLOT = (735, 230, 1180, 736)
FIRST, LAST = (290, 386), (661, 362)


def checked(session, path, name, expected, *words):
    original = path.read_bytes()
    saved(session, path, name, expected, words)
    session.key("z", "ctrl")
    save_exact(session, path, original, f"one Undo restores every byte before {name}")
    session.observe(name + "-undo", ["Source", "Rendered"])


def double_click(session, x, y):
    session.click(x, y, delay=0.04)
    session.click(x, y)


def routes(session, path, source):
    session.click(183, 203)
    session.observe("02-points", ["Inline data", "Columns", "Lakeside"])
    with held_drag(session, FIRST, (358, 342)):
        session.observe("03-drag", ["Lakeside", "climb"], preserve_pointer=True)
        session.key("Escape")
    session.observe("04-cancel", ["Inline data", "Lakeside"])
    assert path.read_bytes() == source
    drag(session, FIRST, (358, 342))
    moved = source.replace(b'"km": 8, "climb": 68', b'"km": 12.03, "climb": 155.33')
    checked(session, path, "05-moved", moved, "Columns", "Lakeside")

    double_click(session, 359, 534)
    session.observe("06-edit-cell", ["Row", "Lakeside"])
    session.key("a", "ctrl")
    private.run_checked(["wtype", "18.5", "-s", "180"], env=session.env)
    session.key("Return")
    checked(session, path, "07-exact", source.replace(b'"km": 8,', b'"km": 18.5,'), "Inline data")

    session.click(*LAST)
    session.observe("08-last", ["Riverside"])
    double_click(session, 537, 320)
    final = next(line for line in source.splitlines() if b"Riverside" in line)
    copy = final.replace(b'"km": 30, "climb": 116', b'"km": 22.64, "climb": 198.47')
    checked(session, path, "09-copy", source.replace(final, final + b",\n" + copy), "Riverside")

    session.click(237, 203)
    session.observe("10-style", ["Opacity", "Point area", "Axes"])
    drag(session, (253, 417), (354, 417))
    checked(session, path, "11-size", source.replace(b'"size": 180', b'"size": 500'), "Point area")


def overlap(session, path, source):
    session.click(183, 203)
    session.observe("02-points", ["Inline data", "Lakeside"])
    session.click(*FIRST)
    session.observe("03-second", ["Orchard", "climb"])
    drag(session, FIRST, (358, 342))
    moved = source.replace(b'"Orchard", "km": 8, "climb": 68',
                           b'"Orchard", "km": 12.03, "climb": 155.33')
    checked(session, path, "04-separated", moved, "Orchard", "Lakeside")


def vega(session, path, source):
    session.click(395, 253)
    points = source.replace(b'"type": "rect"', b'"type": "symbol"')
    points = points.replace(b'"x": {"scale": "x", "field": "stage"}',
                            b'"x": {"scale": "x", "field": "stage", "band": 0.5}')
    checked(session, path, "02-symbols", points, "Fields")
    # The old editor left all three points half a category off their ticks.
    for center in [857, 970, 1083]:
        bounds = (center - 6, 314, center + 6, 586)
        assert artwork(session.output / "02-symbols.png", BLUE, minimum=6, bounds=bounds)

    session.click(320, 204)
    session.observe("03-layers", ["Drawing order", "Add a layer", "Points"])
    session.click(139, 531)
    series = (b'{"type": "line", "from": {"data": "table"}, "encode": {"enter": {'
              b'"strokeWidth": {"value": 2.5}, "stroke": {"value":"#c94651"}, '
              b'"x": {"scale": "x", "field": "stage", "band": 0.5}, '
              b'"y": {"scale": "y", "field": "ms"}}}}')
    shared = source.replace(b'"field": "budget"', b'"fields": ["budget", "ms"]', 1)
    checked(session, path, "04-line", shared.replace(b"}}}]", b"}}}, " + series + b"]"), "Stroke")

    drag(session, (144, 351), (968, 431))
    scale = (b'{"name":"fill_1","type":"ordinal","range":{"scheme":"category10"},'
             b'"domain":{"data":"table","field":"stage"}}')
    end = source.index(b"\n  ]", source.index(b'"scales"'))
    scaled = source[:end] + b",\n    " + scale + source[end:]
    mapped = scaled.replace(b'{"value": "#295f98"}', b'{"field":"stage","scale":"fill_1"}')
    saved(session, path, "05-mapped", mapped, ["Fixed"])
    session.click(384, 543)
    fixed = scaled.replace(b'{"value": "#295f98"}', b'{"value":"#295f98"}')
    checked(session, path, "06-fixed", fixed, "Channels")
    assert artwork(session.output / "06-fixed.png", BLUE, minimum=120, bounds=PLOT)
    session.key("z", "ctrl")
    save_exact(session, path, source, "second Undo removes the temporary color scale")


def weather(session, path, source):
    session.observe("02-inherited", ["Inherited", "Forecast"])
    drag(session, (364, 350), (225, 543))
    lower = source.replace(b'"field": "low"', b'"field": "measured"')
    checked(session, path, "03-range", lower, "Inherited")

    session.click(317, 203)
    session.observe("04-stack", ["Drawing order", "Thermometer", "Duplicate"])
    session.click(220, 356)
    start = source.index(b'    {\n      "name": "Forecast"')
    middle = source.index(b'    {\n      "name": "Thermometer"')
    end = source.rindex(b"\n  ]")
    swapped = source[:start] + source[middle:end] + b",\n" + source[start:middle - 2] + source[end:]
    checked(session, path, "05-raised", swapped, "Drawing order")

    double_click(session, 411, 280)
    session.observe("06-line", ["Thermometer", "Fields"])
    session.click(241, 203)
    session.observe("07-curve", ["Line width", "Curve", "Grid"])


def workshop(session, path, source):
    session.click(316, 204)
    session.observe("02-stack", ["Drawing order", "Duplicate", "Plan"])
    session.click(316, 449)
    session.observe("03-labels", ["Labels", "Add a layer"])
    session.click(137, 574)
    caption = (b'{"type": "text", "from": {"data": "jobs"}, "encode": {"enter": {'
               b'"text": {"field":"used"}, "baseline": {"value": "middle"}, '
               b'"dx": {"value": 8}, "fill": {"value":"#c94651"}, '
               b'"y": {"scale": "tasks", "field": "stage", "band": 0.5}, '
               b'"x": {"scale": "hours", "field": "used"}}}}')
    end = source.rindex(b"\n  ]")
    checked(session, path, "04-captions", source[:end] + b",\n    " + caption + source[end:],
            "Text labels")


def grouped(session, path, source):
    session.click(320, 204)
    session.observe("02-stack", ["Drawing order", "Add a layer", "Points"])
    session.click(139, 531)
    start, end = source.index(b'"mark"'), source.rindex(b"\n}")
    unit = source[start:end].replace(b',\n  "encoding"', b', "encoding"')
    line = (b'{"mark": {"type":"line","strokeWidth":2.5,"color":"#c94651"}, "encoding": {'
            b'"x": {"field": "renderer", "type": "nominal", "title": "Renderer"}, '
            b'"y": {"aggregate": "mean", "field": "latency", "type": "quantitative", '
            b'"title": "Mean latency (ms)"}, "xOffset": {"field": "phase"}, '
            b'"detail": {"field":"phase","type":"nominal"}}}')
    promoted = source[:start] + b'"layer": [{' + unit + b'}, ' + line + b']' + source[end:]
    checked(session, path, "03-series", promoted, "Detail", "phase")
    # Distinct lines across each bar group, instead of one connected zigzag.
    for bounds in [(920, 390, 963, 437), (920, 484, 963, 515)]:
        assert artwork(session.output / "03-series.png", (201, 70, 81), minimum=15, bounds=bounds)


CASES = {
    "routes": (ROUTES, (54, 151, 134), routes),
    "overlap": (ROUTES, (54, 151, 134), overlap),
    "vega": (EXAMPLES / "native-vega.vega.json", BLUE, vega),
    "weather": (EXAMPLES / "weather-band.vl.json", (190, 219, 245), weather),
    "workshop": (EXAMPLES / "workshop.vega.json", (138, 194, 235), workshop),
    "grouped": (EXAMPLES / "native-vega-lite.vl.json", BLUE, grouped),
    "blank": (ROUTES, None, None),
}


def exercise(session, root):
    example, color, edit = CASES[args.example]
    path = root / example.name
    session.observe("folder", [])
    session.click(434, 269)
    session.key("Home")
    session.key("Return")
    if edit is None:
        start_example(session, "01-gallery", "Scatter plot", "New Vega-Lite")
        save_exact(session, path, example.read_bytes(), "the picker creates a scatter plot")
        session.observe("02-started", ["Layers", "Fields"])
        session.key("z", "ctrl")
        save_exact(session, path, b"", "one Undo returns to the empty document")
        session.observe("03-empty", ["New Vega-Lite"])
        return
    rendered(session, "01-chart", ["Channels", "Fields"], color, minimum=120)
    assert artwork(session.output / "01-chart.png", color, minimum=120, bounds=PLOT)
    edit(session, path, path.read_bytes())


if __name__ == "__main__":
    args = application_arguments(
        __doc__, Path("target/debug/clip-file-manager"),
        lambda parser: parser.add_argument("--example", choices=CASES, default="routes"),
    )
    output, fixture = media_fixture_directory(args)
    original = CASES[args.example][0]
    data = original.read_bytes()
    if args.example == "overlap":
        data = data.replace(b'"km": 16, "climb": 124', b'"km": 8, "climb": 68')
    (fixture / original.name).write_bytes(b"" if args.example == "blank" else data)
    raise SystemExit(run_application_acceptance(args, output, fixture, exercise, "Vega chart editor"))
