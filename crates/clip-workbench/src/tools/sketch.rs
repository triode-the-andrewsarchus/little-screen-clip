use super::index::Shape;
use egui::{Color32, Pos2, Rect, Sense, Stroke, Ui};

#[derive(Default)]
pub struct Sketch {
    strokes: Vec<Vec<Pos2>>,
}

impl Sketch {
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, ink: Color32) -> Option<Shape> {
        let response = ui.interact(rect, ui.scope_id().with("sketch"), Sense::drag());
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
        if response.drag_started() {
            self.strokes.push(Vec::new());
        }
        if response.dragged()
            && let Some(pos) = response.interact_pointer_pos()
            && let Some(line) = self.strokes.last_mut()
        {
            let local = ((rect.clamp(pos) - rect.min) / rect.width()).to_pos2();
            if line.last() != Some(&local) {
                line.push(local);
            }
        }
        for line in &self.strokes {
            let points = line
                .iter()
                .map(|p| rect.min + p.to_vec2() * rect.width())
                .collect();
            painter.add(egui::Shape::line(points, Stroke::new(4., ink)));
        }
        response.drag_stopped().then(|| self.shape()).flatten()
    }

    fn shape(&self) -> Option<Shape> {
        let bounds = Rect::from_points(&self.strokes.iter().flatten().copied().collect::<Vec<_>>());
        let length = bounds.size().max_elem();
        if length < 0.01 {
            return None;
        }
        let mut shape = [0u64; 4];
        for segment in self.strokes.iter().flat_map(|line| line.windows(2)) {
            let steps = (segment[0].distance(segment[1]) * 32. / length).ceil() as usize;
            for i in 0..=steps {
                let point = segment[0].lerp(segment[1], i as f32 / steps.max(1) as f32);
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
