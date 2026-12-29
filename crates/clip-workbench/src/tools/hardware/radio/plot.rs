use super::{
    Tuning,
    dsp::{FFT, Frame, RATE},
};
use egui::{
    Align2, Color32, ColorImage, FontId, Rect, Sense, Shape, TextureHandle, Ui, pos2, vec2,
};
const ROWS: usize = 360;
#[derive(Default)]
pub(super) struct Plot {
    bins: Vec<f32>,
    last: u32,
    image: Option<ColorImage>,
    texture: Option<TextureHandle>,
}
fn heat(db: f32) -> Color32 {
    let anchors = [
        [19., 19., 19.],
        [51., 42., 83.],
        [41., 148., 156.],
        [225., 205., 79.],
        [255., 252., 235.],
    ];
    let t = ((db + 96.) / 15.).clamp(0., 3.999);
    let i = t as usize;
    let c = |j: usize| egui::lerp(anchors[i][j]..=anchors[i + 1][j], t.fract()) as u8;
    Color32::from_rgb(c(0), c(1), c(2))
}
impl Plot {
    pub fn ready(&self) -> bool {
        !self.bins.is_empty()
    }
    pub fn push(&mut self, ui: &Ui, frame: &Frame, offset: i32, span: f64) {
        let n = (span * 1e6 * FFT as f64 / RATE as f64).round() as usize;
        let start =
            (FFT as f64 / 2. + offset as f64 * FFT as f64 / RATE as f64).round() as usize - n / 2;
        let w = n.min(1600);
        let values = &frame.bins[start..start + n];
        let image = self
            .image
            .get_or_insert_with(|| ColorImage::filled([w, ROWS], Color32::from_gray(20)));
        // Preserve RF time if the GUI skips a delivery.
        let rows = (frame.number.saturating_sub(self.last) as usize).clamp(1, ROWS);
        self.last = frame.number;
        image
            .pixels_mut()
            .copy_within(..w * (ROWS - rows), rows * w);
        image.pixels_mut()[w..rows * w].fill(Color32::from_gray(20));
        self.bins.resize(w, -110.);
        for (i, b) in self.bins.iter_mut().enumerate() {
            let peak = values[i * n / w..(i + 1) * n / w]
                .iter()
                .copied()
                .fold(-120., f32::max);
            *b = peak.max(*b - 2.5);
            image.pixels_mut()[i] = heat(peak);
        }
        if let Some(t) = &mut self.texture {
            t.set(image.clone(), Default::default());
        } else {
            self.texture = Some(ui.ctx().load_texture(
                "RF waterfall",
                image.clone(),
                Default::default(),
            ));
        }
    }
    pub fn show(&self, ui: &mut Ui, t: &mut Tuning, span: f64) {
        let (rect, r) = ui.allocate_exact_size(
            vec2(ui.available_width(), ui.available_height().max(180.)),
            Sense::click(),
        );
        let area = rect.shrink2(vec2(48., 13.));
        let mut top = area;
        top.max.y = area.top() + area.height() * 0.44;
        let mut bottom = area;
        bottom.min.y = top.bottom() + 30.;
        let p = ui.painter();
        let v = ui.visuals();
        p.rect_filled(top, 4., v.extreme_bg_color);
        p.rect_filled(bottom, 4., v.extreme_bg_color);
        let font = FontId::monospace(12.);
        let x = |frac: f32| area.left() + frac * area.width();
        let y = |db: f32| top.bottom() - top.height() * (1. + db / 100.).clamp(0., 1.);
        for db in (0..=100).step_by(20) {
            p.hline(
                top.x_range(),
                y(-db as f32),
                v.widgets.noninteractive.bg_stroke,
            );
            p.text(
                pos2(top.left() - 6., y(-db as f32)),
                Align2::RIGHT_CENTER,
                if db == 0 {
                    "dBFS".into()
                } else {
                    format!("-{db}")
                },
                font.clone(),
                v.text_color(),
            );
        }
        let freq = |u: f32| t.mhz + (u as f64 - 0.5) * span;
        let steps = if top.width() > 950. { 10 } else { 6 };
        for i in 0..=steps {
            let u = i as f32 / steps as f32;
            p.vline(x(u), top.y_range(), v.widgets.noninteractive.bg_stroke);
            p.text(
                pos2(x(u), top.bottom() + 15.),
                Align2::CENTER_CENTER,
                format!("{:.3}", freq(u)),
                font.clone(),
                v.text_color(),
            );
        }
        if let Some(tex) = &self.texture {
            p.image(
                tex.id(),
                bottom,
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
            let line = self
                .bins
                .iter()
                .enumerate()
                .map(|(i, &db)| pos2(x((i as f32 + 0.5) / self.bins.len() as f32), y(db)))
                .collect();
            p.add(Shape::line(line, (1.5, v.selection.bg_fill)));
            for (frac, caption) in [(0., "Now"), (0.5, "−7s"), (1., "−14s")] {
                p.text(
                    pos2(bottom.left() - 6., bottom.top() + bottom.height() * frac),
                    Align2::RIGHT_CENTER,
                    caption,
                    font.clone(),
                    v.text_color(),
                );
            }
        } else {
            p.text(
                bottom.center(),
                Align2::CENTER_CENTER,
                "Waterfall   ·   newest at top",
                FontId::proportional(16.),
                v.weak_text_color(),
            );
        }
        let (center, half) = t.mode.band();
        let band = |f: f32| x((0.5 + f / (span as f32 * 1e6)).clamp(0., 1.));
        for rect in [top, bottom] {
            p.rect_filled(
                Rect::from_min_max(
                    pos2(band(center - half), rect.top()),
                    pos2(band(center + half), rect.bottom()),
                ),
                0.,
                Color32::from_white_alpha(23),
            );
            p.vline(
                x(0.5),
                rect.y_range(),
                (1., Color32::from_rgb(244, 158, 54)),
            );
        }
        if let Some(pos) = r.hover_pos().filter(|p| area.contains(*p)) {
            let mhz = freq((pos.x - area.left()) / area.width());
            p.vline(pos.x, area.y_range(), (1., v.text_color()));
            if r.clicked() {
                t.mhz = ((mhz * 1e6).round() / 1e6).clamp(1., 6000.);
            }
            r.on_hover_text_at_pointer(format!("{mhz:.6} MHz"));
        }
    }
}
