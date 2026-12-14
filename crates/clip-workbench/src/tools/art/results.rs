//! Keep just the sampled colors and geometry. Desktop images never enter history.
use super::measure::{Pixel, Region, Sample, hex};
use crate::{Icon, tools::view};
use egui::{Align2, Color32, FontId, Rect, Sense, StrokeKind, Ui, Vec2, pos2, vec2};
use little_clip_core::palette::contrast_ratio;
use num_rational::Ratio;

pub(super) struct Captures<T> {
    pub(super) items: Vec<T>,
    cleared: Vec<T>,
}
impl<T> Default for Captures<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            cleared: Vec::new(),
        }
    }
}
impl<T> Captures<T> {
    pub(super) fn push(&mut self, item: T) {
        self.cleared.clear();
        self.items.insert(0, item);
        self.items.truncate(12);
    }
    fn header(&mut self, ui: &mut Ui, title: impl FnOnce(&T) -> String) {
        if let Some(record) = self.items.first() {
            view::heading(ui, &title(record), |ui| {
                if ui.button("Clear history").clicked() {
                    self.cleared = std::mem::take(&mut self.items);
                }
            });
        } else if !self.cleared.is_empty()
            && (ui.button("Undo clear").clicked()
                || ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z)))
        {
            self.items = std::mem::take(&mut self.cleared);
        }
    }
}

impl Captures<Region> {
    pub(super) fn ruler(&mut self, ui: &mut Ui) {
        self.header(ui, |r| r.describe());
        let Some((&region, previous)) = self.items.split_first() else {
            view::notice(
                ui,
                Icon::Resize,
                "Drag between two points on the screen",
                "Measure width, height, distance and angle. Press Enter to set each endpoint precisely.",
            );
            return;
        };
        view::panel(ui, |ui| {
            ui.columns(2, |cols| {
                diagram(&mut cols[0], region);
                dimensions(&mut cols[1], region);
            });
        });
        if previous.is_empty() {
            return;
        }
        ui.add_space(12.);
        ui.strong("Previous measurements");
        let mut show = None;
        for (i, &r) in previous.iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Inspect").clicked() {
                    show = Some(i + 1);
                }
                copy(ui, r.describe());
                ui.monospace(format!("{:.2} px    {}", r.distance(), endpoints(r)));
            });
        }
        if let Some(i) = show {
            self.items[..=i].rotate_right(1);
        }
    }
}

fn copy(ui: &mut Ui, text: String) {
    view::copy(ui, &text, &text);
}
fn endpoints(Region(Pixel(x, y), Pixel(u, v)): Region) -> String {
    format!("({x}, {y}) → ({u}, {v})")
}
fn dimensions(ui: &mut Ui, region: Region) {
    let [w, h] = region.size();
    let aspect = Ratio::new(w, h);
    ui.monospace(endpoints(region));
    ui.add_space(6.);
    egui::Grid::new("size_values")
        .num_columns(4)
        .spacing(vec2(10., 6.))
        .show(ui, |ui| {
            for (index, (name, value)) in [
                ("Width", format!("{w} px")),
                ("Height", format!("{h} px")),
                ("Distance", format!("{:.2} px", region.distance())),
                (
                    "Angle",
                    region
                        .angle()
                        .map_or_else(|| "—".into(), |a| format!("{a:.2}°")),
                ),
                ("Area", format!("{} px²", w * h)),
                ("Ratio", format!("{}:{}", aspect.numer(), aspect.denom())),
            ]
            .into_iter()
            .enumerate()
            {
                ui.label(name);
                if value == "—" {
                    ui.weak("—");
                } else {
                    copy(ui, value);
                }
                if index % 2 == 1 {
                    ui.end_row();
                }
            }
        });
    ui.add_space(6.);
    ui.weak("Size includes both endpoints. Distance runs between pixel centers. Angles increase counterclockwise from the right.");
}
fn diagram(ui: &mut Ui, region: Region) {
    let (canvas, _) = ui.allocate_exact_size(vec2(ui.available_width(), 200.), Sense::hover());
    let p = ui.painter_at(canvas);
    let text_color = ui.visuals().text_color();
    let tint = ui.visuals().hyperlink_color;
    let [w, h] = region.size();
    let size = vec2(w as f32, h as f32);
    let fit = canvas.shrink2(vec2(62., 26.));
    let r = Rect::from_center_size(fit.center(), size * (fit.size() / size).min_elem());
    p.rect_filled(r, 0., tint.gamma_multiply(0.16));
    p.rect_stroke(r, 0., (1., tint.gamma_multiply(0.7)), StrokeKind::Inside);
    let (Pixel(x, y), _) = region.bounds();
    let at = |Pixel(a, b): Pixel| {
        r.min + (vec2((a - x) as f32, (b - y) as f32) + Vec2::splat(0.5)) * r.size() / size
    };
    let (a, b) = (at(region.0), at(region.1));
    p.line_segment([a, b], (2., tint));
    p.circle_filled(a, 5., tint);
    p.circle_stroke(b, 5., (2., tint));
    p.text(
        r.center_top() - vec2(0., 8.),
        Align2::CENTER_BOTTOM,
        format!("{w} px"),
        FontId::monospace(14.),
        text_color,
    );
    p.text(
        r.right_center() + vec2(8., 0.),
        Align2::LEFT_CENTER,
        format!("{h} px"),
        FontId::monospace(14.),
        text_color,
    );
}

type LabChoice = (usize, Color32);
impl Captures<(Region, Sample)> {
    pub(super) fn picker(&mut self, ui: &mut Ui) -> Option<LabChoice> {
        self.header(ui, |(region, sample)| {
            if sample.count == 1 {
                format!("Pixel at ({}, {})", region.0.0, region.0.1)
            } else {
                region.describe()
            }
        });
        let Some((&(_, sample), previous)) = self.items.split_first() else {
            view::notice(
                ui,
                Icon::Palette,
                "Click a pixel or drag over an area",
                "A selection gives you both the average and the most common color.",
            );
            return None;
        };
        let mut choice = None;
        if sample.count == 1 {
            choice = swatch(ui, "Pixel", sample.common);
        } else {
            ui.columns(2, |cols| {
                choice = swatch(&mut cols[0], "Average", sample.average);
                cols[0].weak("Mean of the red, green and blue channels");
                let text = format!(
                    "Most common   ·   {:.2}%",
                    100. * sample.frequency as f64 / sample.count as f64
                );
                choice = swatch(&mut cols[1], &text, sample.common).or(choice);
                cols[1].weak(format!("{} of {} pixels", sample.frequency, sample.count));
            });
        }
        if !previous.is_empty() {
            ui.add_space(12.);
            ui.separator();
            ui.strong("Previous colors");
            for &(r, s) in previous {
                recent_colors(ui, r, s);
            }
        }
        choice
    }
}
fn recent_colors(ui: &mut Ui, r: Region, s: Sample) {
    ui.columns(2, |cols| {
        let pixel = s.count == 1;
        for (ui, (name, c)) in cols.iter_mut().zip([
            (if pixel { "Pixel" } else { "Average" }, s.average),
            ("Most common", s.common),
        ]) {
            ui.horizontal_wrapped(|ui| {
                chip(
                    ui,
                    c,
                    vec2(44., 34.),
                    format!("{} · Copy hex", r.describe()),
                );
                ui.label(name);
                codes(ui, c);
            });
            if pixel {
                break;
            }
        }
    });
}
fn swatch(ui: &mut Ui, title: &str, c: Color32) -> Option<LabChoice> {
    ui.strong(title);
    let rect = chip(ui, c, vec2(ui.available_width(), 126.), "Copy hex".into());
    for (text, v, tint, offset) in [
        ("Black", 0, Color32::BLACK, -0.25),
        ("White", 255, Color32::WHITE, 0.25),
    ] {
        let ratio = contrast_ratio((c.r(), c.g(), c.b()), (v, v, v));
        let value = format!("{text}   {ratio:.2}∶1");
        let backing = if v == 0 {
            Color32::from_white_alpha(160)
        } else {
            Color32::from_black_alpha(160)
        };
        let at = pos2(rect.center().x + rect.width() * offset, rect.center().y);
        if ratio < 3. {
            ui.painter()
                .rect_filled(Rect::from_center_size(at, vec2(128., 28.)), 5., backing);
        }
        ui.painter().text(
            at,
            Align2::CENTER_CENTER,
            value,
            FontId::proportional(17.),
            tint,
        );
    }
    let mut choice = None;
    ui.horizontal_wrapped(|ui| {
        codes(ui, c);
        ui.separator();
        ui.label("Color lab");
        for (i, label) in ["A", "B"].into_iter().enumerate() {
            if ui
                .button(label)
                .on_hover_text(format!("Edit as color {label} in Color lab"))
                .clicked()
            {
                choice = Some((i, c));
            }
        }
    });
    choice
}
fn chip(ui: &mut Ui, c: Color32, size: Vec2, hint: String) -> Rect {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    ui.painter().rect_filled(rect, 5., c);
    ui.painter().rect_stroke(
        rect,
        5.,
        ui.visuals().widgets.noninteractive.bg_stroke,
        StrokeKind::Inside,
    );
    if response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(hint)
        .clicked()
    {
        ui.ctx().copy_text(hex(c));
    }
    rect
}
fn codes(ui: &mut Ui, c: Color32) {
    copy(ui, hex(c));
    copy(ui, format!("rgb({}, {}, {})", c.r(), c.g(), c.b()));
}
