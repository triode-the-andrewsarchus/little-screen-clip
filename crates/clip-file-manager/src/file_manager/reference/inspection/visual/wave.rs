use super::*;

pub(super) fn show(
    ui: &mut Ui,
    frames: &[Vec<f32>],
    position: &mut f32,
    height: f32,
    c: WorkbenchColors,
) {
    let last = frames.len().saturating_sub(1) as f32;
    if last > 0. {
        let mut frame = *position + 1.;
        ui.add(
            egui::Slider::new(&mut frame, 1.0..=last + 1.)
                .text("Frame")
                .max_decimals(2),
        );
        *position = frame - 1.;
    }
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width().max(1.), height.max(1.)),
        egui::Sense::click_and_drag(),
    );
    if let Some(p) = response.interact_pointer_pos() {
        *position = last * ((rect.bottom() - p.y) / rect.height()).clamp(0., 1.);
    }
    paint(ui, rect, frames, *position, c);
}

pub(super) fn strip(ui: &Ui, rect: Rect, frames: &[Vec<f32>], c: WorkbenchColors) {
    paint(ui, rect, frames, 0., c);
}

fn paint(ui: &Ui, rect: Rect, frames: &[Vec<f32>], position: f32, c: WorkbenchColors) {
    if frames.is_empty() || !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3., c.recessed);
    let last = frames.len() - 1;
    let stroke = |pos: f32, weight: f32, color: Color32| {
        let depth = pos / (last.max(1) as f32);
        let lo = &frames[pos as usize];
        let hi = &frames[last.min(pos as usize + 1)];
        let n = lo.len().min(rect.width().clamp(2., 512.) as usize);
        let points = (0..n)
            .map(|x| {
                let i = x * (lo.len() - 1) / (n - 1);
                let y = egui::lerp(lo[i].clamp(-1., 1.)..=hi[i].clamp(-1., 1.), pos.fract());
                let (ox, oy) = if last == 0 {
                    (0., 0.)
                } else {
                    (0.10 * (depth - 0.5), 0.42 * (0.5 - depth))
                };
                pos2(
                    rect.left() + rect.width() * (0.08 + ox + 0.84 * x as f32 / (n - 1) as f32),
                    rect.center().y
                        + rect.height() * (oy - y * if last == 0 { 0.45 } else { 0.26 }),
                )
            })
            .collect();
        painter.add(egui::Shape::line(points, (weight, color)));
    };
    let steps = last.min(16);
    for i in (0..=steps).rev() {
        let index = i * last / steps.max(1);
        if (index as f32 - position).abs() > 0.01 {
            stroke(index as f32, 1., c.link.gamma_multiply(0.45));
        }
    }
    stroke(position, 2., c.accent);
}
