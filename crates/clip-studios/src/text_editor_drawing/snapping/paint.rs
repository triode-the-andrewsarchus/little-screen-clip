use super::{Camera, Color32, Guide, Rect, Snapping, intersection, middle};
use egui::{FontId, Painter, Pos2, Shape, Stroke, Vec2};
use little_clip_core::palette::AppPalette;

impl Snapping {
    pub(in super::super) fn paint(
        &self,
        painter: &Painter,
        camera: &Camera,
        rect: Rect,
        palette: &AppPalette,
    ) {
        let ink = clip_ui::ui_appearance::WorkbenchColors::from_palette(palette).accent;
        for (k, choice) in self.guides.iter().enumerate() {
            let Some(choice) = choice else { continue };
            let screen =
                |v, cross| camera.screen(if k == 0 { [v, cross] } else { [cross, v] }, rect);
            let own = self.frame[1 - k];
            match &choice.guide {
                Guide::Aligned { at, reference } => {
                    let a = screen(*at, own[0].min(reference[0]));
                    let b = screen(*at, own[1].max(reference[1]));
                    // Clip before tessellating dashes, including for huge drawings.
                    let from = rect.clamp(a);
                    let to = rect.clamp(b);
                    if (rect.min[k]..=rect.max[k]).contains(&a[k]) && from != to {
                        painter.extend(Shape::dashed_line(
                            &[from, to],
                            Stroke::new(1.25, ink),
                            5.,
                            3.,
                        ));
                        for p in [a, b] {
                            painter.circle_filled(p, 2.5, ink);
                        }
                    }
                }
                Guide::Spaced { segments, overlap } => {
                    let Some(side) = intersection(own, *overlap) else {
                        continue;
                    };
                    let cross = middle(side);
                    for &[lo, hi] in segments {
                        let a = screen(lo, cross);
                        let b = screen(hi, cross);
                        dimension(painter, [a, b], hi - lo, ink, palette);
                    }
                }
            }
        }
    }
}

fn dimension(painter: &Painter, [a, b]: [Pos2; 2], gap: f64, ink: Color32, palette: &AppPalette) {
    let length = a.distance(b);
    if length < 5. {
        return;
    }
    let stroke = Stroke::new(1.5, ink);
    painter.line_segment([a, b], stroke);
    let tick = (b - a).normalized().rot90() * 4.;
    for p in [a, b] {
        painter.line_segment([p - tick, p + tick], stroke);
    }
    let value = if (gap - gap.round()).abs() < 0.05 {
        format!("{gap:.0}")
    } else {
        format!("{gap:.1}")
    };
    let fg = clip_ui::ui_ext::contrast_text_c32(ink, None, palette);
    let label = painter.layout_no_wrap(value, FontId::proportional(12.), fg);
    let size = label.size() + Vec2::new(10., 4.);
    if length > size.x + 6. {
        let chip = Rect::from_center_size(a.lerp(b, 0.5), size);
        painter.rect_filled(chip, 4., ink);
        painter.galley(chip.left_top() + Vec2::new(5., 2.), label, fg);
    }
}
