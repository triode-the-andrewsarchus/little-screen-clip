//! Small, labeled previews of actual Excalidraw style properties.
use super::*;
use clip_ui::{
    buttons::selection_button, ui_appearance::WorkbenchColors, ui_ext::contrast_text_c32,
};
use egui::{Painter, Pos2, Shape, Stroke, Ui, vec2};
use little_clip_core::diagram::drawing::{Arrowhead, FillStyle, StrokeStyle};

fn choices<T: PartialEq, const N: usize>(
    ui: &mut Ui,
    palette: &AppPalette,
    current: &T,
    options: [(&str, T); N],
    sample: impl Fn(&Painter, Rect, Color32, &T),
) -> Option<T> {
    let colors = WorkbenchColors::from_palette(palette);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.;
        let width = (ui.available_width() / N as f32 - 3.).clamp(21., 54.);
        let mut choice = None;
        for (name, value) in options {
            let active = &value == current;
            let response = ui.add_sized([width, 26.], selection_button(None, "", active, palette));
            let ink = if active {
                contrast_text_c32(colors.accent, None, palette)
            } else {
                colors.text_primary
            };
            sample(ui.painter(), response.rect, ink, &value);
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Button, response.enabled(), active, name)
            });
            if response.on_hover_text(name).clicked() {
                choice = Some(value);
            }
        }
        choice
    })
    .inner
}

pub(super) fn head(p: &Painter, tip: Pos2, dir: Vec2, ink: Color32, head: &Arrowhead, size: f32) {
    let side = dir.rot90() * size * 0.52;
    let tail = tip - dir * size;
    let stroke = Stroke::new((size / 6.).max(1.5), ink);
    let shape = match head {
        Arrowhead::Bar => Shape::line_segment([tip - side, tip + side], stroke),
        Arrowhead::Dot => Shape::circle_filled(tip - dir * size * 0.45, size * 0.45, ink),
        Arrowhead::Triangle => {
            Shape::convex_polygon(vec![tip, tail - side, tail + side], ink, Stroke::NONE)
        }
        Arrowhead::Diamond => Shape::convex_polygon(
            vec![
                tip,
                tail.lerp(tip, 0.5) - side,
                tail,
                tail.lerp(tip, 0.5) + side,
            ],
            ink,
            Stroke::NONE,
        ),
        _ => Shape::line(vec![tail - side, tip, tail + side], stroke),
    };
    p.add(shape);
}

fn shading(p: &Painter, r: Rect, ink: Color32, style: &FillStyle) {
    let r = r.shrink2(vec2(6., 5.));
    p.rect_stroke(r, 2., Stroke::new(1., ink), egui::StrokeKind::Inside);
    if *style == FillStyle::Solid {
        p.rect_filled(r, 2., ink);
        return;
    }
    let clip = p.with_clip_rect(r);
    let mut a = r.left_bottom() - vec2(r.height(), 0.);
    while a.x < r.right() {
        let b = a + vec2(r.height(), -r.height());
        clip.line_segment([a, b], Stroke::new(1., ink));
        if *style == FillStyle::CrossHatch {
            clip.line_segment(
                [a - vec2(0., r.height()), b + vec2(0., r.height())],
                Stroke::new(1., ink),
            );
        }
        a.x += 6.;
    }
}

impl DrawingEditor {
    pub(super) fn marker_options(&mut self, ui: &mut Ui, p: &AppPalette) {
        use Arrowhead::*;
        for start in [true, false] {
            ui.horizontal(|ui| {
                let name = if start { "Start" } else { "End" };
                ui.add_sized([32., 24.], egui::Label::new(name));
                let variants = [
                    ("No tip", None),
                    ("Arrow", Some(Arrow)),
                    ("Triangle", Some(Triangle)),
                    ("Dot", Some(Dot)),
                    ("Bar", Some(Bar)),
                    ("Diamond", Some(Diamond)),
                ];
                let current = &self.style.heads[usize::from(!start)];
                if let Some(marker) = choices(ui, p, current, variants, |paint, r, ink, h| {
                    let dir = vec2(if start { -1. } else { 1. }, 0.);
                    let d = dir * (r.width() * 0.32);
                    let tip = r.center() + d;
                    paint.line_segment([r.center() - d, tip], Stroke::new(1.5, ink));
                    if let Some(h) = h {
                        head(paint, tip, dir, ink, h, 8.5);
                    }
                }) {
                    self.paint_control(Paint::Head { start, marker });
                }
            });
        }
    }
    pub(super) fn stroke_options(&mut self, ui: &mut Ui, p: &AppPalette) {
        use StrokeStyle::*;
        ui.label("Stroke width");
        let widths = [("Thin", 1.), ("Medium", 2.), ("Thick", 4.)];
        if let Some(width) = choices(ui, p, &self.style.width, widths, |paint, r, ink, w| {
            let d = vec2(r.width() * 0.32, 0.);
            paint.line_segment(
                [r.center() - d, r.center() + d],
                Stroke::new(*w as f32, ink),
            );
        }) {
            self.paint_control(Paint::Width(width));
        }
        if self.tool == Some(Kind::Freedraw) {
            return;
        }
        let styles = [("Solid", Solid), ("Dashed", Dashed), ("Dotted", Dotted)];
        if let Some(style) = choices(
            ui,
            p,
            &self.style.stroke_style,
            styles,
            |paint, r, ink, v| {
                let d = vec2(r.width() * 0.32, 0.);
                let ends = [r.center() - d, r.center() + d];
                let line = Stroke::new(2., ink);
                let marks = match v {
                    Dashed => Shape::dashed_line(&ends, line, 7., 4.),
                    Dotted => Shape::dotted_line(&ends, ink, 5., 1.3),
                    _ => vec![Shape::line_segment(ends, line)],
                };
                paint.extend(marks);
            },
        ) {
            self.paint_control(Paint::Pattern(style));
        }
    }
    pub(super) fn fill_options(&mut self, ui: &mut Ui, p: &AppPalette) {
        use FillStyle::*;
        let options = [
            ("Solid fill", Solid),
            ("Hachure", Hachure),
            ("Cross hatch", CrossHatch),
        ];
        if let Some(style) = choices(ui, p, &self.style.fill_style, options, shading) {
            self.paint_control(Paint::Shading(style))
        }
    }
}
