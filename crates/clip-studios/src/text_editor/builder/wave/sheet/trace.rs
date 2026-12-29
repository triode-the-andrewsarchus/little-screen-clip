//! Editing geometry. A bus is one closed interval across all its holds,
//! and each digital run starts at the preceding output level.
use super::*;

/// Captions sit above crossing links, within the widest gap-free span.
pub(super) struct Caption {
    area: Rect,
    fill: Color32,
    text: std::sync::Arc<egui::Galley>,
}

impl Caption {
    pub(super) fn paint(self, paint: &Painter, c: &WorkbenchColors) {
        let paint = paint.with_clip_rect(self.area);
        let bounds = Rect::from_center_size(self.area.center(), self.text.size());
        paint.rect_filled(bounds.expand(1.), 2., self.fill);
        paint.galley(bounds.min, self.text, c.text_primary);
    }
}

impl Track {
    pub(super) fn trace(
        &self,
        paint: &Painter,
        p: &AppPalette,
        c: &WorkbenchColors,
        samples: &[Sample],
        ink: Color32,
        captions: &mut Vec<Caption>,
    ) {
        let clip = paint.clip_rect();
        let first = self.index(clip.left());
        let stop = self.index(clip.right()) + 1;
        let mut index = run_start(samples, first).unwrap_or(0);
        let mut previous = None;
        while index < stop {
            let state = &samples[index];
            let end = index + 1 + samples[index + 1..].iter().take_while(|s| s.hold()).count();
            let rect = Rect::from_x_y_ranges(self.x(index)..=self.x(end), self.wave().y_range());
            let code = state.code;
            if state.bus() {
                bus(paint, p, c, rect, &samples[index..end], captions);
                previous = Some(rect.center().y);
            } else if code == b'x' || state.hold() {
                unknown(paint, rect, c);
                previous = Some(rect.center().y);
            } else if b"pPnN".contains(&code) {
                previous = Some(self.clock(paint, index.max(first)..end.min(stop), code, ink));
            } else {
                previous = Some(level(paint, rect, code, previous, ink));
            }
            index = end;
        }
        for (index, sample) in samples.iter().enumerate().take(stop).skip(first) {
            if self.codes && self.step >= 15. {
                let location = self.cell(index).center_top() + vec2(0., 10.);
                paint.text(
                    location,
                    Align2::CENTER_CENTER,
                    char::from(sample.code),
                    FontId::monospace(12.),
                    c.text_secondary,
                );
            }
            if sample.code == b'|' {
                gap(paint, self.cell(index).center().x, self.wave(), c);
            }
        }
    }

    fn clock(&self, paint: &Painter, cells: Range<usize>, code: u8, ink: Color32) -> f32 {
        let wave = self.wave();
        let (active, idle) = if code.eq_ignore_ascii_case(&b'p') {
            (wave.top(), wave.bottom())
        } else {
            (wave.bottom(), wave.top())
        };
        for i in cells {
            let x = self.x(i);
            let middle = x + self.step * 0.5;
            paint.line(
                vec![
                    pos2(x, idle),
                    pos2(x, active),
                    pos2(middle, active),
                    pos2(middle, idle),
                    pos2(self.x(i + 1), idle),
                ],
                Stroke::new(1.9, ink),
            );
            if code.is_ascii_uppercase() && self.step > 14. {
                pointer(paint, x, active, idle, ink);
            }
        }
        idle
    }
}

fn pointer(paint: &Painter, x: f32, active: f32, idle: f32, ink: Color32) {
    let y = (active + idle) * 0.5;
    let dy = (active - idle).signum() * 4.;
    paint.line(
        vec![pos2(x - 4., y - dy), pos2(x, y + dy), pos2(x + 4., y - dy)],
        Stroke::new(1.8, ink),
    );
}

fn level(paint: &Painter, rect: Rect, code: u8, previous: Option<f32>, ink: Color32) -> f32 {
    let active = match code {
        b'1' | b'h' | b'H' | b'u' => rect.top(),
        b'z' => rect.center().y,
        _ => rect.bottom(),
    };
    let x = rect.left();
    let idle = previous.unwrap_or(active);
    let rise = if b"hHlL".contains(&code) {
        0.
    } else {
        (rect.width() * 0.32).min(6.)
    };
    let weak = b"ud".contains(&code);
    let line = Stroke::new(if weak { 1. } else { 2.1 }, ink);
    paint.line(
        vec![
            pos2(x, idle),
            pos2(x + rise, active),
            pos2(rect.right(), active),
        ],
        line,
    );
    if code.is_ascii_uppercase() && previous.is_some() {
        pointer(paint, x, active, idle, ink);
    }
    if code == b'z' && rect.width() >= 18. {
        paint.text(
            rect.center() - vec2(0., 10.),
            Align2::CENTER_CENTER,
            "Z",
            FontId::monospace(11.),
            ink,
        );
    }
    active
}

fn polygon(rect: Rect) -> Vec<Pos2> {
    let dx = vec2(6f32.min(rect.width() * 0.28), 0.);
    vec![
        rect.left_center(),
        rect.left_top() + dx,
        rect.right_top() - dx,
        rect.right_center(),
        rect.right_bottom() - dx,
        rect.left_bottom() + dx,
    ]
}

fn bus(
    paint: &Painter,
    p: &AppPalette,
    c: &WorkbenchColors,
    rect: Rect,
    run: &[Sample],
    captions: &mut Vec<Caption>,
) {
    let state = &run[0];
    let index = if state.code == b'=' {
        0
    } else {
        usize::from(state.code - b'2')
    };
    let color = drawing::series(p, index);
    let ink = color.lerp_to_gamma(c.text_primary, 0.25);
    let fill = c.recessed.lerp_to_gamma(color, 0.26);
    paint.add(egui::Shape::convex_polygon(
        polygon(rect),
        fill,
        Stroke::new(1.6, ink),
    ));
    let mut rect = rect;
    let step = rect.width() / run.len() as f32;
    let mut left = rect.left();
    let mut widest = 0.;
    for segment in run.split(|s| s.code == b'|') {
        let width = segment.len() as f32 * step;
        if width > widest {
            widest = width;
            rect.min.x = left;
            rect.max.x = left + width;
        }
        left += width + step;
    }
    if rect.width() < 20. {
        return;
    }
    let label = state
        .label
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("…");
    let text = short(label, (rect.width() / 6.4) as usize);
    let area = rect.shrink2(vec2(5., 0.));
    let galley = paint.layout_no_wrap(text.clone(), FontId::proportional(13.), c.text_primary);
    let size = (13. * area.width() / galley.size().x).clamp(10.5, 13.);
    let text = if galley.size().x * size > area.width() * 13. {
        short(&text, ((area.width() / 6.) as usize).saturating_sub(1))
    } else {
        text
    };
    let text = paint.layout_no_wrap(text, FontId::proportional(size), c.text_primary);
    captions.push(Caption { area, fill, text });
}

fn unknown(paint: &Painter, rect: Rect, c: &WorkbenchColors) {
    paint.add(egui::Shape::convex_polygon(
        polygon(rect),
        c.raised,
        Stroke::new(1.4, c.text_muted),
    ));
    let area = rect.shrink2(vec2(6., 1.5)).intersect(paint.clip_rect());
    if !area.is_positive() {
        return;
    }
    let hatch = paint.with_clip_rect(area);
    let count = ((area.width() + area.height()) / 7.).ceil() as usize;
    for i in 0..=count {
        let start = area.left_bottom() + vec2(7. * i as f32, 0.);
        hatch.line_segment(
            [start, start - Vec2::splat(area.height())],
            Stroke::new(1., c.text_muted.gamma_multiply(0.54)),
        );
    }
}

fn gap(paint: &Painter, x: f32, rect: Rect, c: &WorkbenchColors) {
    let y = rect.center().y;
    let h = rect.height() * 0.5 + 4.;
    let pts = vec![
        pos2(x + 3., y - h),
        pos2(x - 3., y - h * 0.4),
        pos2(x + 3., y + h * 0.4),
        pos2(x - 3., y + h),
    ];
    paint.line(pts.clone(), Stroke::new(8., c.recessed));
    for dx in [-3., 3.] {
        paint.line(
            pts.iter().map(|p| *p + vec2(dx, 0.)).collect(),
            Stroke::new(1.5, c.text_secondary),
        );
    }
}
