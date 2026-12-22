use super::*;
use egui::{Event, Modifiers, RawInput};

struct Bench {
    ctx: egui::Context,
    editor: Editor,
    face: Face,
    map: Map,
}

impl Bench {
    fn frame(&mut self, events: Vec<Event>) {
        let mut out = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(560.))),
                events,
                ..Default::default()
            },
            |ui| {
                let (rect, response) =
                    ui.allocate_exact_size(Vec2::splat(500.), Sense::click_and_drag());
                let map = Map {
                    rect,
                    radius: 250.,
                    modes: false,
                };
                self.map = map;
                let p = response
                    .interact_pointer_pos()
                    .or_else(|| response.hover_pos())
                    .map(|p| map.point(p));
                let sheet = self.face.resolve(200.);
                self.editor
                    .input(ui, &response, p, map, &mut self.face, &sheet);
            },
        );
        out.textures_delta.clear();
    }

    fn new(face: Face) -> Self {
        let mut bench = Self {
            ctx: egui::Context::default(),
            editor: Editor::default(),
            face,
            map: Map {
                rect: Rect::NOTHING,
                radius: 0.,
                modes: false,
            },
        };
        bench.frame(Vec::new());
        bench
    }
    fn pointer(&mut self, point: Pt, pressed: Option<bool>) {
        let pos = self.map.screen(point);
        let mut events = vec![Event::PointerMoved(pos)];
        if let Some(pressed) = pressed {
            events.push(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        self.frame(events);
    }

    fn drag(&mut self, from: Pt, to: Pt) {
        self.pointer(from, Some(true));
        self.pointer(to, None);
        self.pointer(to, Some(false));
    }
}

#[test]
fn dragging_an_array_hole_preserves_pick_offset_and_delete_removes_just_one() {
    let mut b = Bench::new(mw::Template::Eight.face());
    b.editor.choose(Tool::Move);
    let sheet = b.face.resolve(200.);
    let p = sheet.cuts[0].bore.center;
    let offset = Pt::new(0.02, 0.03);
    b.drag(p + offset, 0.6 * p + offset);
    assert_eq!(b.face.hand.len(), 1);
    assert!((Pt::from(b.face.hand[0].center) - 0.6 * p).norm() < 1e-5);
    assert_eq!(b.face.resolve(200.).cuts.len(), 8);
    b.frame(vec![Event::Key {
        key: egui::Key::Delete,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    assert!(b.face.hand.is_empty());
    assert_eq!(b.face.resolve(200.).cuts.len(), 7);
}

#[test]
fn punch_and_paint_respect_the_same_mask_even_across_a_fast_drag() {
    let mut b = Bench::new(Face::default());
    b.editor.choose(Tool::Punch);
    let p = Pt::new(0.62, 0.);
    for location in [p, Pt::zeros(), Pt::new(0.99, 0.)] {
        b.drag(location, location);
    }
    assert_eq!(b.face.hand.len(), 1);
    b.editor.choose(Tool::Hammer);
    b.drag(Pt::new(0.3, 0.), Pt::new(0.89, 0.));
    assert!(b.face.painted.len() > 10);
    let s = b.face.resolve(200.);
    assert_eq!(s.marks.len(), b.face.painted.len());
    assert!(s.marks.iter().all(|m| s.metal(Pt::from(m.center))));
    let initial = s.marks.len();
    let start = Pt::from(s.marks[0].center);
    b.editor.choose(Tool::Erase);
    b.drag(start, start);
    assert_eq!(b.face.painted.len() + 1, initial);
}
