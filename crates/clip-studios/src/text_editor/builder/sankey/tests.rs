use super::*;
use crate::text_editor::builder::tests::render;

const ENERGY: &str = include_str!("../../../../../../docs/examples/diagrams/energy.mermaid");

#[test]
fn example_uses_the_canonical_sankey_graph_and_renderer() {
    let editor = Editor::new(Diagram::read(ENERGY).unwrap()).unwrap();
    assert_eq!(editor.data.nodes.len(), 9);
    assert_eq!(editor.data.flows.len(), 8);
    assert!(editor.data.nodes.iter().all(Node::balanced));
    render(Format::Mermaid, ENERGY);
}
fn edit(source: &str, change: Change) -> String {
    let doc = Diagram::read(source).unwrap();
    let (next, _) = doc.edit(source, change).unwrap();
    parse(Format::Mermaid, &next).unwrap();
    render(Format::Mermaid, &next);
    next
}

#[test]
fn quote_style_spaces_comments_and_crlf_survive_shared_node_renames() {
    let source = concat!(
        "sankey\r\n%% Keep this comment about River\r\n",
        "In, River ,2.50\r\n",
        "\"River\",\"Lake, \"\"north\"\"\",\"2.5e0\"\r\n",
        "%% End\r\n"
    );
    let renamed = edit(source, Change::Rename(1, "River, \"east\"".into()));
    assert_eq!(
        renamed,
        source
            .replace(", River ,", ",\" River, \"\"east\"\" \",")
            .replace("\"River\",", "\"River, \"\"east\"\"\",")
    );
    let value = edit(source, Change::Value(1, 3.75));
    assert_eq!(value, source.replace("2.5e0", "3.75"));
    let removed = edit(source, Change::Remove(0));
    assert_eq!(removed, source.replace("In, River ,2.50\r\n", ""));
}

#[test]
fn inserting_a_stage_preserves_the_downstream_amount_and_original_csv_cell() {
    let source = "sankey-beta\nSolar,\"District, A\",1.2e+2";
    let via = edit(source, Change::Via(0, "Panel, east".into()));
    assert_eq!(
        via,
        "sankey-beta\nSolar,\"Panel, east\",1.2e+2\n\"Panel, east\",\"District, A\",1.2e+2"
    );
    let data = Diagram::read(&via).unwrap();
    assert!(data.nodes[1].balanced());
    let third = edit(
        &via,
        Change::Write(None, ["Sink".into(), "Solar".into()], "120".into()),
    );
    assert_eq!(third, format!("{via}\nSink,Solar,120"));
}

#[test]
fn changing_only_one_of_two_parallel_links_and_balancing_retains_source_order() {
    let source = "sankey\nSolar,House,21\nHouse,Heat,5\nHouse,Heat,10\n";
    let scaled = edit(source, Change::Balance(1));
    assert_eq!(
        scaled,
        "sankey\nSolar,House,21\nHouse,Heat,7\nHouse,Heat,14\n"
    );
    let moved = edit(
        &scaled,
        Change::Write(Some(1), ["House".into(), "Floor, heat".into()], "7".into()),
    );
    assert_eq!(
        moved,
        scaled.replace("House,Heat,7", "House,\"Floor, heat\",7")
    );
}

#[test]
fn invalid_flows_stale_sources_and_ambiguous_fields_never_produce_proposals() {
    let source = "sankey\nA,B,3\nB,C,2\n";
    let data = Diagram::read(source).unwrap();
    for request in [
        Change::Value(0, f64::INFINITY),
        Change::Value(1, -2.),
        Change::Rename(1, "A".into()),
        Change::Rename(0, "  ".into()),
        Change::Via(1, "C".into()),
        Change::Via(0, "bad\nlabel".into()),
        Change::Write(None, ["C".into(), "A".into()], "1".into()),
        Change::Write(Some(0), ["B".into(), "B".into()], "1".into()),
    ] {
        assert!(data.edit(source, request).is_err());
    }
    assert!(data.edit(ENERGY, Change::Remove(0)).is_err());
    for s in [
        "sankey\nA,B,3\nB,A,1",
        "sankey\nA,B,1 kg",
        "sankey\nA,B,NaN",
        "sankey\n\"Two\nlines\",B,3",
    ] {
        assert!(parse(Format::Mermaid, s).is_err(), "{s}");
    }
}

#[test]
fn thickness_is_linear_and_skipped_columns_leave_room_for_other_nodes() {
    let editor = Editor::new(Diagram::read(ENERGY).unwrap()).unwrap();
    let plot = &editor.base;
    let ratio = plot.bands[0].thickness / plot.bands[1].thickness;
    assert!((ratio - 4.).abs() < 0.00001);
    assert_eq!(plot.bands[2].points.len(), plot.bands[3].points.len() * 2);
    for (i, band) in plot.bands.iter().enumerate() {
        let [a, b] = editor.data.flows[i].ends;
        assert_eq!(band.points[0].x, plot.bars[a].right());
        assert_eq!(band.points.last().unwrap().x, plot.bars[b].left());
        for (index, bar) in plot.bars.iter().enumerate() {
            if let Some(distance) = band.distance(bar.center()) {
                assert!(
                    distance >= (band.thickness + bar.height()) * 0.5,
                    "{i} crossed {index}"
                );
            }
        }
    }
}
struct Canvas {
    ctx: egui::Context,
    editor: Editor,
    view: View,
}

impl Canvas {
    fn open() -> Self {
        let mut view = View::default();
        view.docked = true;
        Self {
            ctx: egui::Context::default(),
            editor: Editor::new(Diagram::read(ENERGY).unwrap()).unwrap(),
            view,
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>, at: Pos2) -> (Option<Change>, Pos2) {
        let mut point = Pos2::ZERO;
        let mut change = None;
        let p = AppPalette::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(940., 600.))),
            events,
            ..Default::default()
        };
        self.ctx
            .run_ui(input, |ui| {
                let origin = ui.available_rect_before_wrap().min;
                let rect = Rect::from_min_size(
                    origin,
                    vec2(ui.available_width(), drawing::height(ui, &self.view)),
                );
                change = self.editor.chart(ui, &p, &mut self.view);
                point = self.view.scene(ui, rect, &p).xy(at);
            })
            .textures_delta
            .clear();
        (change, point)
    }

    fn point(&mut self, world: Pos2) -> Pos2 {
        self.frame(vec![], world).1
    }

    fn pointer(&mut self, at: Pos2, pressed: Option<bool>) -> Option<Change> {
        let mut events = vec![egui::Event::PointerMoved(at)];
        if let Some(pressed) = pressed {
            events.push(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        self.frame(events, Pos2::ZERO).0
    }

    fn key(&mut self, key: Key) -> Option<Change> {
        let tap = [true, false]
            .into_iter()
            .map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .collect();
        self.frame(tap, Pos2::ZERO).0
    }
}

#[test]
fn gesture_preview_can_be_cancelled_or_released_as_one_change() {
    let mut canvas = Canvas::open();
    let start = canvas.point(canvas.editor.base.bands[0].middle());
    let up = start - vec2(0., 40.);
    for cancel in [true, false] {
        assert!(canvas.pointer(start, Some(true)).is_none());
        assert!(canvas.pointer(up, None).is_none());
        assert!(canvas.view.moving);
        if cancel {
            canvas.editor.cancel();
        }
        let proposal = canvas.pointer(up, Some(false));
        assert!(!canvas.view.moving);
        if cancel {
            assert!(proposal.is_none());
        } else {
            let Change::Value(0, amount) = proposal.unwrap() else {
                panic!("Expected a flow edit");
            };
            assert!(amount > 48.);
        }
    }
}

#[test]
fn keyboard_follows_endpoints_and_changes_a_single_amount() {
    let mut canvas = Canvas::open();
    let start = canvas.point(canvas.editor.base.bands[1].middle());
    canvas.pointer(start, Some(true));
    canvas.pointer(start, Some(false));
    assert_eq!(canvas.editor.pick, Pick::Link(1));
    canvas.key(Key::ArrowRight);
    assert_eq!(canvas.editor.pick, 1.into());
    canvas.key(Key::ArrowLeft);
    assert_eq!(canvas.editor.pick, Pick::Link(0));
    canvas.key(Key::ArrowDown);
    let change = canvas.key(Key::Minus).unwrap();
    let changed = edit(ENERGY, change);
    assert_eq!(
        changed,
        ENERGY.replace("Battery,Inverter,12", "Battery,Inverter,11")
    );
    canvas.key(Key::Enter);
    assert!(canvas.editor.draft.focus);
}

#[test]
fn dragging_between_nodes_and_moving_a_grip_have_distinct_source_effects() {
    let mut canvas = Canvas::open();
    let a = canvas.point(canvas.editor.base.title(0).center());
    let b = canvas.point(canvas.editor.base.title(5).center());
    canvas.pointer(a, Some(true));
    canvas.pointer(b, None);
    let change = canvas.pointer(b, Some(false)).unwrap();
    let added = edit(ENERGY, change);
    assert_eq!(added, format!("{ENERGY}Solar,Grid,1\n"));
    canvas.editor.select(Pick::Link(0));
    let end = canvas.point(canvas.editor.base.bands[0].handle(1));
    canvas.pointer(end, Some(true));
    canvas.pointer(b, None);
    let change = canvas.pointer(b, Some(false)).unwrap();
    let changed = edit(ENERGY, change);
    assert_eq!(
        changed,
        ENERGY.replace("Solar,Inverter,48", "Solar,Grid,48")
    );
}
#[test]
fn search_identifies_parallel_and_tiny_flows_by_endpoint_amount_or_number() {
    let index =
        Diagram::read("sankey\nNorth,Gate,900\nNorth,Gate,0.2\nGate,Harbor,900.2\n").unwrap();
    let matches = |q| {
        index
            .matches(q)
            .into_iter()
            .map(|(p, _)| p)
            .collect::<Vec<_>>()
    };
    assert_eq!(matches("GATE north"), [Pick::Link(0), Pick::Link(1)]);
    assert_eq!(matches("north   0.2"), [Pick::Link(1)]);
    assert_eq!(matches("#2"), [Pick::Link(1)]);
    assert_eq!(matches("harbor"), [2.into(), Pick::Link(2)]);
}

#[test]
fn a_thin_flow_responds_across_its_visible_amount_label() {
    let mut canvas = Canvas::open();
    let source = ENERGY.replace("Inverter,Losses,5", "Inverter,Losses,0.001");
    canvas.editor = Editor::new(Diagram::read(&source).unwrap()).unwrap();
    let middle = canvas.editor.base.bands[2].middle();
    let center = canvas.point(middle);
    let (_, tag) = canvas.editor.badges.iter().find(|(i, _)| *i == 2).unwrap();
    assert!(tag.height() > 12.);
    let low = center + vec2(0., 7.);
    canvas.pointer(low, Some(true));
    canvas.pointer(low, Some(false));
    assert_eq!(canvas.editor.pick, Pick::Link(2));
}

#[test]
fn zero_and_mixed_scale_diagrams_retain_finite_geometry_and_are_editable() {
    for source in ["sankey\nA,B,0\nB,C,0", "sankey\nA,B,1e-12\nA,C,1e12"] {
        let editor = Editor::new(Diagram::read(source).unwrap()).unwrap();
        assert!(editor.base.unit.is_finite());
        assert!(
            editor
                .base
                .bands
                .iter()
                .all(|b| b.thickness.is_finite() && b.points.iter().all(|pt| pt.is_finite()))
        );
        render(Format::Mermaid, source);
        edit(source, Change::Value(0, 1.));
    }
}

#[test]
fn restoring_a_flow_after_an_edit_keeps_the_overview_fitted() {
    let mut canvas = Canvas::open();
    canvas.view.focus = Some("2".into());
    canvas.editor.restore(&mut canvas.view);
    assert_eq!(canvas.editor.selected(), Some(Pick::Link(2)));
    assert!(!canvas.editor.reveal);
    canvas.view.manual = true;
    canvas.view.field_focus = Some(3.into());
    canvas.editor.restore(&mut canvas.view);
    assert!(canvas.editor.reveal);
}
