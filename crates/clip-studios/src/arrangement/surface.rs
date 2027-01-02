//! Color and time coordinates shared by the arrangement, bars and piano roll.
use crate::{hex_to_c32 as color, icons::Icon};
use clip_timeline::Clock;
use egui::{Align2, Button, Color32, FontId, Rect, Response, Ui, Vec2, vec2};
use little_clip_core::palette::AppPalette;

#[derive(Clone, Copy)]
pub(super) struct Ink {
    pub canvas: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub line: Color32,
    pub text: Color32,
    pub soft: Color32,
    pub dim: Color32,
    pub focus: Color32,
    pub warm: Color32,
    pub red: Color32,
    pub dark: bool,
    tracks: [Color32; 6],
}
impl Ink {
    pub fn new(p: &AppPalette) -> Self {
        let h = &p.harmonies;
        let c = &p.colors;
        let text = color(&c.text_primary);
        let vivid = |s: &str| color(s).lerp_to_gamma(text, if p.is_dark { 0.14 } else { 0.25 });
        Self {
            canvas: color(&c.surface_recessed),
            panel: color(&c.surface_panel),
            raised: color(&c.surface_raised),
            line: color(&p.chrome_border),
            text,
            soft: color(&c.text_secondary),
            dim: color(&c.text_muted),
            focus: vivid(&h.base),
            warm: vivid(&h.warm_attention),
            red: vivid(&p.diff_del),
            dark: p.is_dark,
            tracks: [
                vivid(&h.base),
                vivid(&h.tetradic_2),
                vivid(&h.warm_attention),
                vivid(&h.triadic_1),
                vivid(&h.split_comp_1),
                vivid(&h.tetradic_1),
            ],
        }
    }
    pub fn track(self, index: usize, custom: Option<[u8; 3]>) -> Color32 {
        custom
            .map(|[r, g, b]| Color32::from_rgb(r, g, b).lerp_to_gamma(self.text, 0.18))
            .unwrap_or(self.tracks[index % self.tracks.len()])
    }
    pub fn icon(
        self,
        ui: &mut Ui,
        icon: Icon,
        hint: &str,
        selected: bool,
        enabled: bool,
    ) -> Response {
        let image = icon.image_tinted(
            16.,
            if selected {
                ui.visuals().selection.stroke.color
            } else {
                self.text
            },
        );
        let r = ui.add_enabled(
            enabled,
            Button::image(image)
                .min_size(Vec2::splat(26.))
                .selected(selected),
        );
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, hint));
        r.on_hover_text(hint)
    }
}
pub(super) fn text(
    ui: &Ui,
    rect: Rect,
    align: Align2,
    value: impl ToString,
    size: f32,
    color: Color32,
) {
    if rect.is_positive() && ui.is_rect_visible(rect) {
        ui.painter().with_clip_rect(rect).text(
            align.pos_in_rect(&rect),
            align,
            value,
            FontId::proportional(size),
            color,
        );
    }
}
pub(super) fn timecode(seconds: f64) -> String {
    let ms = (seconds.abs() * 1000.).round() as u64;
    let sign = if seconds < 0. { "−" } else { "" };
    format!(
        "{sign}{:02}:{:02}.{:03}",
        ms / 60000,
        (ms / 1000) % 60,
        ms % 1000
    )
}

pub(super) fn scale_label(p: &egui::Painter, rect: Rect, y: f32, label: String, ink: Ink) {
    if rect.height() < 16. {
        return;
    }
    let pos = egui::pos2(
        rect.right() - 4.,
        y.clamp(rect.top() + 7., rect.bottom() - 7.),
    );
    let galley = p.layout_no_wrap(label, FontId::monospace(10.), ink.soft);
    let rect = Align2::RIGHT_CENTER.anchor_size(pos, galley.size());
    p.rect_filled(
        rect.expand2(vec2(2., 0.5)),
        2,
        ink.canvas.gamma_multiply(0.85),
    );
    p.galley(rect.min, galley, ink.soft);
}

pub(super) struct View {
    pub left: f64,
    pub zoom: f64,
    pub height: f32,
    pub scroll: f32,
    pub panel: f32,
    pub inspector: bool,
    pub fit: bool,
    pub snap: f64,
    pub last_step: f64,
}
impl Default for View {
    fn default() -> Self {
        Self {
            left: 0.,
            zoom: 76.,
            height: 126.,
            scroll: 0.,
            panel: 322.,
            inspector: true,
            fit: true,
            snap: 0.25,
            last_step: 0.25,
        }
    }
}
impl View {
    pub fn step(&self) -> f64 {
        if self.snap > 0. {
            self.snap
        } else {
            self.last_step
        }
    }
    pub fn toggle_snap(&mut self) {
        if self.snap > 0. {
            self.last_step = self.snap;
            self.snap = 0.;
        } else {
            self.snap = self.last_step;
        }
    }
    pub fn zoom_at(&mut self, offset: f32, factor: f64) {
        let fixed = self.left + offset as f64 / self.zoom;
        self.zoom = (self.zoom * factor).clamp(0.0001, 2e6);
        self.left = fixed - offset as f64 / self.zoom;
    }
}

#[derive(Clone, Copy)]
pub(super) struct Axis {
    pub rect: Rect,
    pub left: f64,
    pub zoom: f64,
}
impl Axis {
    pub fn new(rect: Rect, v: &View) -> Self {
        Self {
            rect,
            left: v.left,
            zoom: v.zoom,
        }
    }
    pub fn x(self, second: f64) -> f32 {
        self.rect.left() + ((second - self.left) * self.zoom).clamp(-1e7, 1e7) as f32
    }
    pub fn time(self, x: f32) -> f64 {
        self.left + (x - self.rect.left()) as f64 / self.zoom
    }
    pub fn right(self) -> f64 {
        self.time(self.rect.right())
    }
    pub fn beat(self, c: &Clock, x: f32) -> f64 {
        c.beat(self.time(x))
    }
    pub fn bx(self, c: &Clock, beat: f64) -> f32 {
        self.x(c.seconds(beat))
    }
    pub fn range(self, a: f64, b: f64) -> Rect {
        Rect::from_x_y_ranges(self.x(a)..=self.x(b), self.rect.y_range()).intersect(self.rect)
    }
    pub fn child(self, top: f32, height: f32) -> Self {
        Self {
            rect: Rect::from_min_size(
                egui::pos2(self.rect.left(), top),
                vec2(self.rect.width(), height),
            ),
            ..self
        }
    }
    /// Thin the drawn grid at low zoom. Snapping always uses the exact grid.
    pub fn ticks(self, c: &Clock, step: f64) -> Vec<(f32, f64, bool)> {
        let (lo, hi) = (c.beat(self.left), c.beat(self.right()));
        let mut stride = step.max(1. / 128.);
        let spacing = 8. * (hi - lo) / self.rect.width().max(1.) as f64;
        while stride < spacing {
            stride *= 2.;
        }
        let i = (lo / stride).ceil() as i64;
        let end = (hi / stride).floor() as i64;
        (i..=end)
            .take(4096)
            .map(|k| {
                let beat = k as f64 * stride;
                let major = (c.bar_at(beat + 1e-8).0 - beat).abs() < 1e-7;
                (self.bx(c, beat), beat, major)
            })
            .collect()
    }
}

pub(super) fn gutter(width: f32) -> f32 {
    (width * 0.25).clamp(120., 202.).min(width * 0.46)
}

impl super::Studio {
    /// Editors share the arrangement's ruler and visible range.
    pub(super) fn split_lane(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        ink: Ink,
        split: &mut (f32, bool),
    ) -> Rect {
        let h = rect.height();
        let top = if split.1 || h < 450. {
            super::arrange::RULER + 5.
        } else {
            (h * (1. - split.0)).clamp(90., h - 284.)
        };
        let mut upper = rect;
        upper.max.y = rect.top() + top;
        self.arrangement(ui, upper, ink);
        let grip = Rect::from_min_size(upper.left_bottom(), vec2(rect.width(), 6.));
        let handle = ui
            .interact(
                grip,
                ui.make_persistent_id("editor_height"),
                egui::Sense::drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeVertical);
        if handle.dragged() {
            split.0 = (split.0 - handle.drag_delta().y / h).clamp(0.26, 0.9);
        }
        if handle.double_clicked() {
            split.1 = !split.1;
        }
        ui.painter().hline(
            grip.x_range(),
            grip.center().y,
            (
                2.,
                if handle.hovered() {
                    ink.focus
                } else {
                    ink.line
                },
            ),
        );
        Rect::from_min_max(grip.left_bottom(), rect.max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn piano_and_audio_share_zoom_anchor_and_clock() {
        let mut v = View {
            left: -1.,
            ..Default::default()
        };
        let rect = Rect::from_min_size(egui::pos2(180., 30.), vec2(1200., 200.));
        let x = 448.;
        let time = Axis::new(rect, &v).time(x);
        v.zoom_at(x - rect.left(), 3.7);
        let axis = Axis::new(rect, &v);
        assert!((axis.x(time) - x).abs() < 0.001);
        assert_eq!(timecode(-59.9996), "−01:00.000");
    }
}
