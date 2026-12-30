//! Pad banks and pitch rulers share coordinates between preview and inspector.
use super::{Align2, FontId, Rect, Ui, WorkbenchColors, pos2, vec2};
use clip_file_formats::inspection::visual::{Pad, Scale};
use egui::{Pos2, Sense, StrokeKind};

fn interactive(ui: &mut Ui, height: f32) -> (Rect, Option<Pos2>) {
    let (rect, r) = ui.allocate_exact_size(
        vec2(ui.available_width().max(1.), height.max(1.)),
        Sense::click_and_drag(),
    );
    (rect, r.interact_pointer_pos().filter(|p| rect.contains(*p)))
}

pub(super) fn pads(
    ui: &mut Ui,
    pads: &[Pad],
    height: f32,
    c: WorkbenchColors,
    selected: usize,
) -> Option<usize> {
    let (rect, point) = interactive(ui, height);
    pad_grid(ui, rect, pads, c, Some(selected), point)
}

pub(super) fn pad_grid(
    ui: &Ui,
    rect: Rect,
    pads: &[Pad],
    c: WorkbenchColors,
    selected: Option<usize>,
    point: Option<Pos2>,
) -> Option<usize> {
    let painter = ui.painter_at(rect);
    let columns = if rect.aspect_ratio() < 2. { 2 } else { 4 };
    let bank = vec2(
        rect.width() / columns as f32,
        rect.height() / (4 / columns) as f32,
    );
    let mut picked = None;
    for (index, pad) in pads.iter().enumerate() {
        let group = index / 16;
        let x = (group % columns) * 4 + index % 4;
        let y = (group / columns) * 4 + 3 - index % 16 / 4;
        let cell = Rect::from_min_size(rect.min + vec2(x as f32, y as f32) * bank / 4., bank / 4.);
        if point.is_some_and(|p| cell.contains(p)) {
            picked = Some(index);
        }
        let color = [c.link, c.success, c.warning, c.accent][group % 4];
        let mut key = cell.shrink(cell.height().min(cell.width()).min(20.) * 0.07);
        key.max.x -= if index % 4 == 3 {
            key.width() * 0.12
        } else {
            0.
        };
        painter.rect_filled(key, 2., c.recessed);
        if pad.layers > 0 {
            painter.rect_filled(
                key,
                2.,
                color.gamma_multiply(if key.height() > 19. { 0.32 } else { 0.85 }),
            );
        }
        if selected == Some(index) {
            painter.rect_stroke(key, 2., (2., c.text_primary), StrokeKind::Inside);
        }
        if key.height() > 14. && key.width() > 23. {
            let id = format!("{}{:02}", char::from(b'A' + group as u8), index % 16 + 1);
            let label = if key.width() > 62. && key.height() > 35. && pad.layers > 0 {
                format!(
                    "{id}\n{}",
                    pad.name
                        .chars()
                        .take((key.width() / 7.) as usize)
                        .collect::<String>()
                )
            } else {
                id
            };
            painter.with_clip_rect(key).text(
                key.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::monospace(10.),
                if pad.layers > 0 {
                    c.text_primary
                } else {
                    c.text_muted
                },
            );
        }
    }
    picked
}

pub(super) fn scale(
    ui: &mut Ui,
    scale: &Scale,
    height: f32,
    c: WorkbenchColors,
    selected: usize,
    tonic: &mut f64,
) -> Option<usize> {
    ui.horizontal_wrapped(|ui| {
        ui.label("Root");
        ui.add(
            egui::DragValue::new(tonic)
                .speed(0.25)
                .range(0.01..=20000.)
                .suffix(" Hz"),
        );
        if let Some(&pitch) = scale.cents.get(selected) {
            let frequency = *tonic * (pitch / 1200.).exp2();
            let hz = if (0.01..1e6).contains(&frequency) {
                format!("{frequency:.3}")
            } else {
                format!("{frequency:.3e}")
            };
            ui.label(format!("Degree {selected}    {pitch:.3} cents    {hz} Hz"));
        }
    });
    let (rect, point) = interactive(ui, height);
    ruler(ui, rect, scale, c, Some(selected), point)
}

pub(super) fn ruler(
    ui: &Ui,
    rect: Rect,
    scale: &Scale,
    c: WorkbenchColors,
    selected: Option<usize>,
    point: Option<Pos2>,
) -> Option<usize> {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3., c.recessed);
    let (min, max) = scale
        .cents
        .iter()
        .fold((0_f64, 0_f64), |(lo, hi), &v| (lo.min(v), hi.max(v)));
    let margin = (rect.width() * 0.1).min(24.);
    let plot = rect.shrink2(vec2(margin, rect.height() * 0.15));
    let x = |value: f64| {
        plot.left() + plot.width() * ((value - min) / (max - min).max(f64::EPSILON)) as f32
    };
    let center = plot.center().y;
    painter.hline(plot.x_range(), center, (1., c.text_secondary));
    let mut last_label = f32::NEG_INFINITY;
    let mut nearest = None;
    let mut distance = f32::INFINITY;
    for (degree, &pitch) in scale.cents.iter().enumerate() {
        let at = x(pitch);
        if let Some(pos) = point
            && (pos.x - at).abs() < distance
        {
            nearest = Some(degree);
            distance = (pos.x - at).abs();
        }
        let active = Some(degree) == selected;
        let color = if active { c.accent } else { c.link };
        let length = plot.height() * if active { 0.4 } else { 0.24 };
        painter.vline(
            at,
            center - length..=center + length,
            (if active { 3. } else { 1.5 }, color),
        );
        painter.circle_filled(pos2(at, center), if active { 5. } else { 3. }, color);
        if plot.height() > 44. && at - last_label > 48. {
            painter.text(
                pos2(at, plot.bottom()),
                Align2::CENTER_TOP,
                format!("{pitch:.0}"),
                FontId::monospace(10.),
                c.text_secondary,
            );
            painter.text(
                pos2(at, plot.top()),
                Align2::CENTER_BOTTOM,
                degree.to_string(),
                FontId::monospace(10.),
                c.text_primary,
            );
            last_label = at;
        }
    }
    nearest
}
