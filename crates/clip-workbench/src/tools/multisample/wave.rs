//! Peak overview with sample-accurate trimming. Time coordinates are frames
//! throughout, including while zoomed in on a short sustain cycle.
use super::*;
use crate::tools::view;
use egui::{Align2, CursorIcon, FontId, Painter, Rect, Sense, pos2, vec2};

#[derive(Default)]
pub(super) struct View {
    left: f32,
    span: f32,
    // Keep the grab point fixed even when a label is offset from its line.
    handle: Option<(usize, f32)>,
}

impl View {
    fn set(&mut self, left: f32, span: f32, len: f32) {
        self.span = span.clamp(len.min(32.), len);
        self.left = left.clamp(0., len - self.span);
    }
    fn zoom(&mut self, focus: f32, scale: f32, len: f32) {
        let span = (self.span * scale).clamp(len.min(32.), len);
        self.set(self.left + focus * (self.span - span), span, len);
    }
    fn x(&self, r: Rect, frame: f32) -> f32 {
        r.left() + (frame - self.left) * r.width() / self.span
    }
    fn frame(&self, r: Rect, x: f32) -> f32 {
        self.left + (x - r.left()) / r.width() * self.span
    }
    fn ruler(&self, ui: &Ui, p: &Painter, r: Rect, rate: u32) {
        let target = (self.span * 100. / r.width()) / rate as f32;
        let base = 10f32.powf(target.log10().floor());
        let step = [1., 2., 5., 10.]
            .into_iter()
            .map(|n| base * n)
            .find(|&v| v >= target)
            .unwrap_or(base)
            * rate as f32;
        let start = (self.left / step).ceil() as usize;
        for i in start..=start + (r.width() / 85.) as usize + 1 {
            let frame = i as f32 * step;
            let x = self.x(r, frame);
            if x + 62. > r.right() {
                break;
            }
            p.vline(x, r.y_range(), (1., view::plot_grid(ui)));
            let s = frame / rate as f32;
            let label = if step < rate as f32 * 0.01 {
                format!("{:.2} ms", s * 1000.)
            } else {
                format!("{s:.2} s")
            };
            p.text(
                pos2(x + 4., r.bottom() - 2.),
                Align2::LEFT_BOTTOM,
                label,
                FontId::monospace(12.),
                ui.visuals().text_color(),
            );
        }
    }
}

impl Markers {
    fn handles(&self) -> [Option<usize>; 4] {
        [
            Some(self.start),
            Some(self.end),
            self.sustain.map(|v| v.0),
            self.sustain.map(|v| v.1),
        ]
    }
    fn move_to(&mut self, index: usize, value: usize) {
        match (index, &mut self.sustain) {
            (0, _) => self.start = value.min(self.end - 2),
            (1, _) => self.end = value.max(self.start + 2),
            (2, Some((a, b))) => *a = value.clamp(self.start, *b - 2),
            (3, Some((a, b))) => *b = value.clamp(*a + 2, self.end),
            _ => return,
        }
        self.clamp();
    }
}

impl Sample {
    pub(super) fn wave(&mut self, ui: &mut Ui) {
        let len = self.original.len() as f32;
        if self.view.span == 0. {
            self.view.set(0., len, len);
        }
        let height = (ui.available_height() - 114.).clamp(125., 300.);
        let (r, response) = ui.allocate_exact_size(
            vec2(ui.available_width().max(1.), height),
            Sense::click_and_drag(),
        );
        self.navigate(ui, r, &response);
        let p = ui.painter_at(r);
        p.rect_filled(r, 4., view::plot_bg(ui));
        let band = |a: usize, b: usize| {
            Rect::from_x_y_ranges(
                self.view.x(r, a as f32)..=self.view.x(r, b as f32),
                r.y_range(),
            )
            .intersect(r)
        };
        let m = self.markers;
        p.rect_filled(
            band(m.start, m.end),
            0.,
            view::plot_bg(ui).lerp_to_gamma(ui.visuals().text_color(), 0.065),
        );
        if let Some((a, b)) = m.sustain {
            p.rect_filled(band(a, b), 0., TEAL.gamma_multiply(0.22));
            if m.crossfade > 0 {
                p.rect_filled(band(b - m.crossfade, b), 0., AMBER.gamma_multiply(0.22));
            }
        }
        self.view.ruler(ui, &p, r, self.take.rate);
        self.paint_audio(ui, &p, r);
        self.paint_handles(ui, &p, r);
        ui.horizontal_wrapped(|ui| {
            let secs = (m.end - m.start) as f32 / self.take.rate as f32;
            ui.monospace(format!("{secs:.3} s"));
            if let Some((a, b)) = m.sustain {
                ui.label(format!(
                    "Loop  {:.1} ms",
                    (b - a) as f32 * 1000. / self.take.rate as f32
                ));
                if ui.button("Zoom to loop").clicked() {
                    let pad = (b - a) as f32 * 0.1;
                    self.view
                        .set(a as f32 - pad, (b - a) as f32 + pad * 2., len);
                }
            }
            if ui
                .add_enabled(self.view.span < len, egui::Button::new("Fit"))
                .clicked()
            {
                self.view.set(0., len, len);
            }
            if let Some(pt) = response.hover_pos() {
                let frame = self.view.frame(r, pt.x).round() as usize;
                ui.monospace(format!(
                    "{:.4} s  ·  frame {frame}",
                    frame as f32 / self.take.rate as f32
                ));
            } else {
                ui.weak("Scroll to zoom · drag to trim or pan");
            }
        });
    }

    fn navigate(&mut self, ui: &Ui, r: Rect, response: &egui::Response) {
        let len = self.original.len() as f32;
        let v = &mut self.view;
        if response.double_clicked() {
            v.set(0., len, len);
        }
        if let Some(pos) = response.hover_pos() {
            let delta = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
            v.zoom(
                ((pos.x - r.left()) / r.width()).clamp(0., 1.),
                (-delta * 0.009).exp(),
                len,
            );
        }
        let handles = v.positions(r, self.markers);
        if let Some(pos) = response.hover_pos() {
            if hit(&handles, pos).is_some() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            } else if v.span < len {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            }
        }
        if response.drag_started() {
            v.handle = ui
                .input(|i| i.pointer.press_origin())
                .and_then(|pos| hit(&handles, pos));
        }
        if response.dragged()
            && let Some(pos) = response.interact_pointer_pos()
        {
            if let Some((index, offset)) = v.handle {
                let value = v.frame(r, pos.x - offset).clamp(0., len).round() as usize;
                self.markers.move_to(index, value);
            } else {
                v.set(
                    v.left - response.drag_delta().x / r.width() * v.span,
                    v.span,
                    len,
                );
            }
        }
    }

    fn paint_audio(&self, ui: &Ui, p: &Painter, r: Rect) {
        let v = &self.view;
        let peaks = &self.peaks[usize::from(self.raw)];
        let audio = if self.raw {
            &self.original
        } else {
            &self.cleaned
        };
        let gain = r.height() * 0.29 / self.peak.max(0.01);
        let y = r.center().y;
        let teal = view::trace_color(ui, TEAL);
        let amber = view::trace_color(ui, AMBER);
        p.hline(r.x_range(), y, (1., view::plot_grid(ui)));
        let count = r.width().ceil().max(1.) as usize;
        if v.span < count as f32 * 2. {
            let range =
                v.left.floor() as usize..((v.left + v.span).ceil() as usize + 1).min(audio.len());
            for (ch, color) in [
                teal,
                view::trace_color(ui, Color32::from_rgb(129, 192, 255)),
            ]
            .into_iter()
            .enumerate()
            {
                p.add(egui::Shape::line(
                    range
                        .clone()
                        .map(|i| pos2(v.x(r, i as f32), y - audio[i][ch] * gain))
                        .collect(),
                    (1., color),
                ));
            }
            return;
        }
        for i in 0..count {
            let a = v.frame(r, r.left() + i as f32).max(0.) as usize;
            let b = ((v.frame(r, r.left() + i as f32 + 1.) as usize).max(a + 1)).min(audio.len());
            if a >= b {
                continue;
            }
            let peak = if v.span <= 64000. {
                audio[a..b]
                    .iter()
                    .flatten()
                    .map(|v| v.abs())
                    .fold(0., f32::max)
            } else {
                let lo = a * peaks.len() / audio.len();
                let hi = (b * peaks.len()).div_ceil(audio.len());
                peaks[lo..hi].iter().copied().fold(0., f32::max)
            };
            let h = (peak * gain).min(r.height() * 0.31);
            p.vline(
                r.left() + i as f32,
                y - h..=y + h,
                (1., if peak >= 0.9999 { amber } else { teal }),
            );
        }
    }

    fn paint_handles(&self, ui: &Ui, p: &Painter, r: Rect) {
        for (i, handle) in self.view.positions(r, self.markers).into_iter().enumerate() {
            let Some((x, label)) = handle else { continue };
            let color = if i < 2 {
                ui.visuals().text_color()
            } else {
                view::trace_color(ui, AMBER)
            };
            p.vline(x, r.y_range(), (1.5, color));
            if let Some(rect) = label {
                p.rect_filled(rect, 2., color);
                p.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    TITLES[i],
                    FontId::monospace(12.),
                    view::plot_bg(ui),
                );
            }
        }
    }
}

const TITLES: [&str; 4] = ["IN", "OUT", "LOOP IN", "LOOP OUT"];
type Handles = [Option<(f32, Option<Rect>)>; 4];

impl View {
    // Trim labels sit on the first row, loop labels on the next. When a very
    // short loop occupies only a pixel, the two labels still have separate grips.
    fn positions(&self, r: Rect, markers: Markers) -> Handles {
        let mut result = [None; 4];
        let frames = markers.handles();
        for row in 0..2 {
            let i = row * 2;
            let [left, right] = [i, i + 1].map(|j| {
                frames[j]
                    .map(|f| self.x(r, f as f32))
                    .filter(|x| r.x_range().contains(*x))
            });
            let [a, b] = [i, i + 1].map(|j| 8. + 7.2 * TITLES[j].len() as f32);
            let label = |x: f32, width| {
                Rect::from_min_size(pos2(x, r.top() + row as f32 * 18.), vec2(width, 17.))
            };
            let mut start = r.left();
            if let Some(x) = left {
                let cap = r.right() - a - if right.is_some() { b + 2. } else { 0. };
                let l = (x - 0.5 * a).clamp(start, cap.max(start));
                result[i] = Some((x, Some(label(l, a))));
                start = l + a + 2.;
            }
            if let Some(x) = right {
                let rect = (start <= r.right() - b)
                    .then(|| label((x - 0.5 * b).clamp(start, r.right() - b), b));
                result[i + 1] = Some((x, rect));
            }
        }
        result
    }
}

fn hit(handles: &Handles, pos: egui::Pos2) -> Option<(usize, f32)> {
    handles
        .iter()
        .enumerate()
        .filter_map(|(i, handle)| {
            let &(x, label) = handle.as_ref()?;
            let dx = pos.x - x;
            let on_label = label.is_some_and(|rect| rect.contains(pos));
            (on_label || dx.abs() <= 10.).then_some((i, dx, on_label))
        })
        .min_by(|a, b| b.2.cmp(&a.2).then_with(|| a.1.abs().total_cmp(&b.1.abs())))
        .map(|(i, dx, _)| (i, dx))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zoom_keeps_the_frame_under_the_pointer_and_cannot_pan_past_either_end() {
        let r = Rect::from_min_size(pos2(10., 0.), vec2(100., 25.));
        let mut v = View::default();
        v.set(0., 1000., 1000.);
        v.zoom(0.3, 0.2, 1000.);
        assert!((v.frame(r, 40.) - 300.).abs() < 0.001);
        v.set(1000., 200., 1000.);
        assert_eq!(v.left, 800.);
        v.zoom(0.5, 20., 1000.);
        assert_eq!(v.left, 0.);
        assert_eq!(v.span, 1000.);
    }

    #[test]
    fn every_label_is_draggable_even_when_loop_ends_coincide_with_trim() {
        let r = Rect::from_min_size(pos2(20., 0.), vec2(500., 125.));
        let mut v = View::default();
        v.set(0., 10000., 10000.);
        for start in [0, 3000, 9998] {
            let end = start + 2;
            let handles = v.positions(
                r,
                Markers {
                    start,
                    end,
                    sustain: Some((start, end)),
                    crossfade: 0,
                },
            );
            for (i, handle) in handles.iter().enumerate() {
                let (x, label) = handle.unwrap();
                let rect = label.unwrap();
                assert!(r.contains_rect(rect));
                let (found, offset) = hit(&handles, rect.center()).unwrap();
                assert_eq!(i, found);
                assert!((rect.center().x - offset - x).abs() < 0.001);
            }
        }
    }

    #[test]
    fn moving_trim_across_loop_removes_invalid_loop_and_fade() {
        let mut m = Markers {
            start: 0,
            end: 512,
            sustain: Some((128, 255)),
            crossfade: 30,
        };
        m.move_to(0, 260);
        assert_eq!((m.sustain, m.crossfade), (None, 0));
    }
}
