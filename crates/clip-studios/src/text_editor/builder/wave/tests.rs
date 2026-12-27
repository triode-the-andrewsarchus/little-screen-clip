use super::*;
use crate::text_editor::builder::tests::render;
use egui::{Event, FullOutput};

const SPI: &str = include_str!("../../../../../../docs/examples/diagrams/spi.json5");

struct Session<S> {
    source: String,
    ctx: egui::Context,
    editor: S,
    time: f64,
    view: View,
}

impl Session<Timing> {
    fn new(source: &str, tool: Tool) -> Self {
        let mut timing = Timing::new(Document::parse(source).unwrap());
        timing.tool = tool;
        Self::with(source, timing)
    }
}

impl<S: Surface> Session<S> {
    fn with(source: &str, editor: S) -> Self {
        let mut view = View::default();
        view.docked = true;
        Self {
            ctx: egui::Context::default(),
            editor,
            source: source.into(),
            time: 0.,
            view,
        }
    }

    fn frame(&mut self, events: Vec<Event>) -> (FullOutput, Option<String>) {
        let mut edit = None;
        let source = &self.source;
        self.time += 0.1;
        let output = clip_ui::test_support::run_frame(
            &self.ctx,
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 600.))),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        edit = self
                            .editor
                            .show(ui, source, &AppPalette::default(), &mut self.view);
                    })
                });
            },
        );
        (output, edit)
    }

    fn begin(&mut self, at: Pos2, to: Pos2) {
        assert!(
            self.frame(vec![Event::PointerMoved(at), button(at, true)])
                .1
                .is_none()
        );
        assert!(self.frame(vec![Event::PointerMoved(to)]).1.is_none());
        assert!(self.view.moving);
    }

    fn release(&mut self, at: Pos2) -> Option<String> {
        let edit = self
            .frame(vec![Event::PointerMoved(at), button(at, false)])
            .1;
        assert!(!self.view.moving);
        assert!(self.frame(vec![]).1.is_none());
        edit
    }
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

fn label(frame: &FullOutput, name: &str) -> Pos2 {
    frame
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(text) if text.galley.text() == name => {
                Some(text.pos + text.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("Missing label {name}"))
}

#[test]
fn pointer_painting_includes_press_origin_and_commits_once_on_release_outside() {
    let source = "{signal:[{name:'request',wave:'0.....'}], /* preserve */ extra:42}";
    let mut session = Session::new(source, Tool::Paint(b'1'));
    let (frame, _) = session.frame(vec![]);
    let y = label(&frame, "request").y;
    let start = pos2(label(&frame, "0").x + 24., y);
    let end = pos2(label(&frame, "3").x + 24., y);
    session.begin(start, end);
    let result = session.release(pos2(end.x, 490.)).unwrap();
    assert_eq!(result, source.replace("0.....", "1...0."));
    session.begin(end, start);
    session.editor.cancel();
    assert!(session.release(start).is_none());
    assert!(
        session
            .editor
            .propose(
                &result,
                &mut session.view,
                Edit::Trace(0, TraceEdit::Insert(2))
            )
            .is_none()
    );
}

#[test]
fn direct_transitions_drag_markers_and_link_different_lanes() {
    let mut session = Session::new(SPI, Tool::Select);
    let (frame, _) = session.frame(vec![]);
    let y = label(&frame, "ready").y;
    let start = pos2(label(&frame, "4").x, y);
    let end = pos2(label(&frame, "3").x, y);
    session.begin(start, end);
    let moved = session.release(end).unwrap();
    assert_eq!(moved, SPI.replace("0...1.0.", "0..1..0."));
    render(Format::Wavedrom, &moved);
    let old = label(&frame, "a");
    let next = pos2(label(&frame, "2").x + 12., label(&frame, "clock").y);
    session.begin(old, next);
    let node = session.release(next).unwrap();
    let doc = Document::parse(&node).unwrap();
    assert_eq!(doc.location(b'a'), Some(Cell { row: 0, index: 2 }));
    assert_eq!(doc.edges[0].label, "Transfer");
    render(Format::Wavedrom, &node);
    let mut session = Session::new(SPI, Tool::Connect);
    session.frame(vec![]);
    session.begin(next, start);
    let linked = session.release(start).unwrap();
    let doc = Document::parse(&linked).unwrap();
    assert_eq!(doc.edges.len(), 2);
    assert_eq!(doc.location(b'c'), Some(Cell { row: 0, index: 2 }));
    assert_eq!(doc.location(b'd'), Some(Cell { row: 3, index: 4 }));
    render(Format::Wavedrom, &linked);
}

#[test]
fn timeline_navigation_keeps_focus_across_quick_key_presses() {
    let mut session = Session::new(SPI, Tool::Select);
    let (frame, _) = session.frame(vec![]);
    let cell = pos2(label(&frame, "4").x + 16., label(&frame, "data").y);
    session.frame(vec![Event::PointerMoved(cell), button(cell, true)]);
    session.release(cell);
    let tap = |key| {
        [true, false]
            .into_iter()
            .map(|pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .collect()
    };
    for key in [egui::Key::ArrowDown, egui::Key::ArrowLeft] {
        session.frame(tap(key));
    }
    assert_eq!(session.editor.cell, Cell { row: 3, index: 3 });
    let (_, out) = session.frame(tap(egui::Key::Insert));
    let inserted = out.unwrap();
    assert_eq!(inserted, SPI.replace("0...1.0.", "0....1.0."));
    session.editor = Timing::new(Document::parse(&inserted).unwrap());
    session.source = inserted.clone();
    let (_, out) = session.frame(vec![Event::Text("1".into())]);
    assert_eq!(out.unwrap(), inserted.replace("0....1.0.", "0...11.0."));
}

#[test]
fn hit_testing_uses_fractional_period_and_phase_instead_of_cell_count() {
    let source = "{signal:[{name:'ref',wave:'p.....'},{name:'delayed',wave:'0.....',period:.5,phase:-1}],config:{hscale:2}}";
    let mut session = Session::new(source, Tool::Paint(b'1'));
    let (frame, _) = session.frame(vec![]);
    let point = pos2(label(&frame, "2").x + 16., label(&frame, "delayed").y);
    session.frame(vec![Event::PointerMoved(point), button(point, true)]);
    let result = session.release(point).unwrap();
    assert_eq!(result, source.replace("0.....", "0..10."));
}

#[test]
fn bus_label_and_link_edits_survive_canonical_rendering_and_restore_focus() {
    let mut session = Session::new(SPI, Tool::Select);
    let (frame, _) = session.frame(vec![]);
    let data = label(&frame, "Payload");
    session.frame(vec![Event::PointerMoved(data), button(data, true)]);
    session.release(data);
    assert_eq!(session.editor.draft.data, "Payload");
    let edit = Edit::Trace(2, TraceEdit::Label(6, "Data block".into()));
    let changed = session
        .editor
        .propose(SPI, &mut session.view, edit)
        .unwrap();
    assert_eq!(changed, SPI.replace("Payload", "Data block"));
    render(Format::Wavedrom, &changed);
    session.source = changed.clone();
    session.editor = Timing::new(Document::parse(&changed).unwrap());
    session.frame(vec![]);
    assert_eq!(session.editor.cell.row, 2);
    assert_eq!(session.editor.draft.data, "Data block");
    let label = label(&frame, "Transfer");
    session.frame(vec![Event::PointerMoved(label), button(label, true)]);
    session.release(label);
    assert_eq!(session.editor.edge, Some(0));
}

const REG: &str =
    include_str!("../../../../../../docs/examples/diagrams/control-register.wavejson");
const LOGIC: &str = include_str!("../../../../../../docs/examples/diagrams/read-enable.wavejson");
const HANDSHAKE: &str =
    include_str!("../../../../../../docs/examples/diagrams/bus-handshake.wavejson");

#[test]
fn all_wavejson_editors_and_fixtures_use_the_authoritative_renderer() {
    for source in [SPI, HANDSHAKE, REG, LOGIC] {
        parse(Format::Wavedrom, source).unwrap();
        render(Format::Wavedrom, source);
    }
}

#[test]
fn a_register_boundary_drag_preserves_total_bits_and_an_interior_drag_reorders_fields() {
    use little_clip_core::diagram::wavejson::{Figure, for_edit};
    let Figure::Register(data) = for_edit(REG).unwrap() else {
        panic!()
    };
    let mut session = Session::with(REG, register::Editor::new(data));
    let (frame, _) = session.frame(vec![]);
    let a = label(&frame, "DIV");
    let b = label(&frame, "MODE");
    let x = label(&frame, "4").x;
    let unit = label(&frame, "3").x - x;
    let start = pos2(x + unit * 0.5, a.y);
    let end = start - vec2(unit, 0.);
    session.begin(start, end);
    let result = session.release(end).unwrap();
    let Figure::Register(next) = for_edit(&result).unwrap() else {
        panic!()
    };
    assert_eq!(next.fields[1].bits, 1..5);
    assert_eq!(next.fields[2].bits, 5..8);
    assert_eq!(next.width, 16);
    render(Format::Wavedrom, &result);
    session.begin(a, b);
    let moved = session.release(b).unwrap();
    let Figure::Register(next) = for_edit(&moved).unwrap() else {
        panic!()
    };
    assert_eq!(next.fields[1].name, "DIV");
    assert_eq!(next.fields[2].name, "MODE");
    render(Format::Wavedrom, &moved);
}

#[test]
fn logic_probe_never_commits_and_dragging_a_terminal_replaces_one_operand() {
    use little_clip_core::diagram::wavejson::{Figure, for_edit};
    let Figure::Logic(data) = for_edit(LOGIC).unwrap() else {
        panic!()
    };
    let mut session = Session::with(LOGIC, logic::Editor::new(data));
    let (frame, _) = session.frame(vec![]);
    let toggle = label(&frame, "request   0");
    session.frame(vec![Event::PointerMoved(toggle), button(toggle, true)]);
    assert!(session.release(toggle).is_none());
    let (frame, _) = session.frame(vec![]);
    label(&frame, "request   1");
    label(&frame, "Output   ·   1");
    let start = label(&frame, "retry");
    let end = label(&frame, "busy");
    session.frame(vec![Event::PointerMoved(start), button(start, true)]);
    session.frame(vec![Event::PointerMoved(end)]);
    let changed = session.release(end).unwrap();
    assert_eq!(changed, LOGIC.replace("'busy'", "'retry'"));
    render(Format::Wavedrom, &changed);
}
