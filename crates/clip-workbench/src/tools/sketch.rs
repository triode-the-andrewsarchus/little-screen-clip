use super::index::Shape;
use egui::{Color32, Pos2, Rect, Sense, Stroke, Ui};

#[derive(Default)]
pub struct Sketch {
    strokes: Vec<Vec<Pos2>>,
    undo: egui::util::undoer::Undoer<Vec<Vec<Pos2>>>,
}

impl Sketch {
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, ink: Color32) -> bool {
        let response = ui.interact(rect, ui.scope_id().with("sketch"), Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        if self.strokes.is_empty() {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Draw here",
                egui::FontId::proportional(16.),
                ui.visuals().weak_text_color(),
            );
        }
        let local = |pos| ((rect.clamp(pos) - rect.min) / rect.width().max(1.)).to_pos2();
        if (response.drag_started() || response.clicked())
            && let Some(start) = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| response.interact_pointer_pos())
        {
            self.undo.add_undo(&self.strokes);
            self.strokes.push(vec![local(start)]);
        }
        if (response.dragged() || response.drag_stopped())
            && let Some(pos) = response.interact_pointer_pos()
            && let Some(line) = self.strokes.last_mut()
        {
            let local = local(pos);
            if line.last() != Some(&local) {
                line.push(local);
            }
        }
        for line in &self.strokes {
            if let [point] = line.as_slice() {
                painter.circle_filled(rect.min + point.to_vec2() * rect.width(), 2., ink);
                continue;
            }
            let points = line
                .iter()
                .map(|p| rect.min + p.to_vec2() * rect.width())
                .collect();
            painter.add(egui::Shape::line(points, Stroke::new(4., ink)));
        }
        let mut changed = response.drag_stopped() || response.clicked();
        ui.horizontal_wrapped(|ui| {
            changed |= super::history(ui, &mut self.undo, &mut self.strokes);
            if ui
                .add_enabled(!self.strokes.is_empty(), egui::Button::new("Clear drawing"))
                .clicked()
            {
                self.undo.add_undo(&self.strokes);
                self.strokes.clear();
                changed = true;
            }
        });
        changed
    }

    pub fn shape(&self) -> Option<Shape> {
        if self.strokes.is_empty() {
            return None;
        }
        let bounds = Rect::from_points(&self.strokes.iter().flatten().copied().collect::<Vec<_>>());
        let length = bounds.size().max_elem().max(0.01);
        let mut shape = [0u64; 4];
        for (start, end) in self
            .strokes
            .iter()
            .flat_map(|line| line.iter().zip(line.iter().skip(1).chain(line.last())))
        {
            let steps = (start.distance(*end) * 32. / length).ceil() as usize;
            for i in 0..=steps {
                let point = start.lerp(*end, i as f32 / steps.max(1) as f32);
                let offset = (point - bounds.center()) * (15. / length);
                let x = (offset.x + 7.5).round().clamp(0., 15.) as usize;
                let y = (offset.y + 7.5).round().clamp(0., 15.) as usize;
                shape[y / 4] |= 1 << (16 * (y % 4) + x);
            }
        }
        Some(shape)
    }
}

#[test]
fn sketch_is_independent_of_scale_and_position() {
    let line = |start: f32, end: f32| {
        Sketch {
            strokes: vec![vec![egui::pos2(start, start), egui::pos2(end, end)]],
            ..Default::default()
        }
        .shape()
    };
    assert_eq!(line(0., 1.), line(0.25, 0.5));
    assert_eq!(
        line(0., 1.)
            .unwrap()
            .iter()
            .map(|b| b.count_ones())
            .sum::<u32>(),
        16
    );
}

#[test]
fn isolated_dots_are_searchable() {
    let mut sketch = Sketch::default();
    assert!(sketch.shape().is_none());
    for y in [0.2, 0.8] {
        sketch.strokes.push(vec![egui::pos2(0.5, y)]);
        assert_eq!(
            sketch
                .shape()
                .unwrap()
                .iter()
                .map(|b| b.count_ones() as usize)
                .sum::<usize>(),
            sketch.strokes.len()
        );
    }
}
