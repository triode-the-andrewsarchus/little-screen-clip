use super::*;
use crate::tools::view::number_size;
const RATES: &[(u64, bool)] = &[
    (24, true),
    (24, false),
    (25, false),
    (30, true),
    (30, false),
    (50, false),
    (60, true),
    (60, false),
    (120, false),
];
pub(super) struct Frames {
    index: usize,
    drop: bool,
    frame: u64,
    code: String,
    delta: u64,
    minus: bool,
    rounding: usize,
    keep_time: bool,
    unit: usize,
}
fn encode(frame: u64, fps: u64, skip: u64) -> String {
    let ten = 600 * fps - 9 * skip;
    let labels = frame
        + 9 * skip * (frame / ten)
        + skip * ((frame % ten).saturating_sub(skip) / (60 * fps - skip));
    let seconds = labels / fps;
    format!(
        "{:02}:{:02}:{:02}{}{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60,
        if skip > 0 { ';' } else { ':' },
        labels % fps
    )
}
fn decode(s: &str, fps: u64, skip: u64) -> Option<u64> {
    // A semicolon is an explicit drop-frame marker, never a generic separator.
    if let Some((time, frames)) = s.split_once(';')
        && (skip == 0 || time.matches(':').count() != 2 || frames.contains([';', ':']))
    {
        return None;
    }
    let [h, m, s, f]: [u64; 4] = s
        .split([':', ';'])
        .map(str::parse)
        .collect::<Result<Vec<_>, _>>()
        .ok()?
        .try_into()
        .ok()?;
    if h > 9999 || m >= 60 || s >= 60 || f >= fps || (m % 10 != 0 && s == 0 && f < skip) {
        return None;
    }
    let minutes = h * 60 + m;
    Some((minutes * 60 + s) * fps + f - skip * (minutes - minutes / 10))
}
impl Default for Frames {
    fn default() -> Self {
        Self {
            index: 0,
            drop: false,
            frame: 0,
            code: encode(0, 24, 0),
            delta: 1,
            minus: false,
            rounding: 0,
            keep_time: false,
            unit: 0,
        }
    }
}
#[derive(Clone, Copy)]
struct Rate {
    fps: u64,
    ntsc: bool,
    skip: u64,
}
impl Rate {
    fn get(index: usize, drop: bool) -> Self {
        let (fps, ntsc) = RATES[index];
        Self {
            fps,
            ntsc,
            skip: if drop && ntsc && fps != 24 {
                fps / 15
            } else {
                0
            },
        }
    }
    fn value(self) -> f64 {
        self.fps as f64 / if self.ntsc { 1.001 } else { 1. }
    }
    fn max(self) -> u64 {
        36_000_000 * self.fps - 540_000 * self.skip - 1
    }
    fn code(self, n: u64) -> String {
        encode(n, self.fps, self.skip)
    }
    fn convert(self, n: u64, target: Self, rounding: usize) -> u64 {
        let a = n * target.fps * if self.ntsc { 1001 } else { 1000 };
        let b = self.fps * if target.ntsc { 1001 } else { 1000 };
        match rounding {
            1 => a / b,
            2 => a.div_ceil(b),
            _ => (a + b / 2) / b,
        }
    }
}
impl Frames {
    fn set(&mut self, n: u64, rate: Rate) {
        self.frame = n.min(rate.max());
        self.code = rate.code(self.frame);
    }
    fn rate(&mut self, ui: &mut Ui) -> Rate {
        let previous = Rate::get(self.index, self.drop);
        ui.horizontal_wrapped(|ui| {
            ui.weak("fps");
            for i in 0..RATES.len() {
                let rate = Rate::get(i, false);
                ui.selectable_value(
                    &mut self.index,
                    i,
                    if rate.ntsc {
                        format!("{:.3}", rate.value())
                    } else {
                        rate.fps.to_string()
                    },
                );
            }
            ui.separator();
            ui.checkbox(&mut self.keep_time, "Keep duration")
                .on_hover_text("Convert the frame count when changing rate");
        });
        let ok = Rate::get(self.index, true).skip > 0;
        if !ok {
            self.drop = false;
        }
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled(ok, egui::Checkbox::new(&mut self.drop, "Drop frame"))
                .on_hover_text("Available at 29.97 and 59.94 fps");
            ui.separator();
            ui.weak("Rounding");
            for (i, title) in ["Nearest", "Down", "Up"].into_iter().enumerate() {
                ui.selectable_value(&mut self.rounding, i, title);
            }
        });
        let current = Rate::get(self.index, self.drop);
        if previous.value() != current.value() || previous.skip != current.skip {
            let n = if self.keep_time {
                previous.convert(self.frame, current, self.rounding)
            } else {
                self.frame
            };
            self.set(n, current);
        }
        current
    }
    pub(super) fn show(&mut self, ui: &mut Ui) {
        let rate = self.rate(ui);
        ui.separator();
        let columns = if ui.available_width() < 1040. { 1 } else { 2 };
        ui.columns(columns, |cols| {
            let l = &mut cols[0];
            view::panel(l, |ui| self.edit(ui, rate));
            if decode(&self.code, rate.fps, rate.skip).is_none() {
                l.colored_label(
                    l.visuals().warn_fg_color,
                    "Check each field. Some labels are skipped in drop-frame mode.",
                );
                if l.button("Restore last valid timecode").clicked() {
                    self.set(self.frame, rate);
                }
                return;
            }
            l.add_space(7.);
            view::panel(l, |ui| self.arithmetic(ui, rate));
            if rate.skip != 0 {
                l.weak(format!(
                    "Skips {} labels each minute except every tenth. No frames are removed.",
                    rate.skip
                ));
            }
            egui::ScrollArea::horizontal()
                .id_salt("rate-table")
                .show(&mut cols[columns - 1], |ui| self.results(ui, rate));
        });
    }
    fn edit(&mut self, ui: &mut Ui, rate: Rate) {
        ui.horizontal_wrapped(|ui| {
            let r = ui.add(
                TextEdit::singleline(&mut self.code)
                    .font(egui::FontId::monospace(30.))
                    .desired_width(280.)
                    .char_limit(19)
                    .hint_text("HH:MM:SS:FF"),
            );
            if r.changed()
                && let Some(n) = decode(&self.code, rate.fps, rate.skip)
            {
                self.frame = n;
            }
            if r.lost_focus() && decode(&self.code, rate.fps, rate.skip).is_some() {
                self.code = rate.code(self.frame);
            }
            let valid = decode(&self.code, rate.fps, rate.skip).is_some();
            view::copy_action(ui, "Copy timecode", valid, || rate.code(self.frame));
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.frame > 0, egui::Button::new("−1 frame"))
                .clicked()
            {
                self.set(self.frame - 1, rate);
            }
            let mut n = self.frame;
            if ui
                .add(
                    DragValue::new(&mut n)
                        .min_size(number_size(ui, "8888888888 frames"))
                        .range(0..=rate.max())
                        .suffix(" frames"),
                )
                .changed()
            {
                self.set(n, rate);
            }
            if ui
                .add_enabled(self.frame < rate.max(), egui::Button::new("+1 frame"))
                .clicked()
            {
                self.set(self.frame + 1, rate);
            }
            if ui.button("Zero").clicked() {
                self.set(0, rate);
            }
        });
        let factor = [1., 1000., 1. / 60.][self.unit];
        let mut amount = self.frame as f64 * factor / rate.value();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(
                    DragValue::new(&mut amount)
                        .min_size(number_size(ui, "88888888888.888888"))
                        .speed(factor / rate.value())
                        .range(0.0..=rate.max() as f64 * factor / rate.value())
                        .fixed_decimals(6),
                )
                .changed()
            {
                let exact = amount * rate.value() / factor;
                // The editor displays six fractional places. Committing unchanged
                // text can move by half a displayed unit, especially in minutes.
                let tolerance =
                    (0.5e-6 * rate.value() / factor) + f64::EPSILON * exact.abs().max(1.) * 4.;
                let exact = if (exact.round() - exact).abs() <= tolerance {
                    exact.round()
                } else {
                    exact
                };
                let n = match self.rounding {
                    1 => exact.floor(),
                    2 => exact.ceil(),
                    _ => exact.round(),
                };
                self.set(n as u64, rate);
            }
            for (i, label) in ["Seconds", "ms", "Minutes"].into_iter().enumerate() {
                ui.selectable_value(&mut self.unit, i, label);
            }
        });
        ui.weak(format!(
            "{:.6} ms per frame   ·   {:.6} seconds elapsed",
            1000. / rate.value(),
            self.frame as f64 / rate.value()
        ));
    }
    fn arithmetic(&mut self, ui: &mut Ui, rate: Rate) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.minus, false, "Add");
            ui.selectable_value(&mut self.minus, true, "Subtract");
            ui.add(
                DragValue::new(&mut self.delta)
                    .min_size(number_size(ui, "8888888888 frames"))
                    .range(0..=rate.max())
                    .suffix(" frames"),
            );
        });
        ui.horizontal_wrapped(|ui| {
            for n in [1, 10, 100, 1000] {
                ui.selectable_value(&mut self.delta, n, n.to_string());
            }
            ui.weak(rate.code(self.delta));
        });
        let result = if self.minus {
            self.frame.checked_sub(self.delta)
        } else {
            self.frame.checked_add(self.delta)
        }
        .filter(|n| *n <= rate.max());
        if let Some(n) = result {
            ui.horizontal_wrapped(|ui| {
                let code = rate.code(n);
                display(ui, &code, 24.);
                if view::primary(ui, "Apply", true) {
                    self.set(n, rate);
                }
                view::copy(ui, "Copy", &code);
            });
        } else {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Result outside the supported timecode range",
            );
        }
    }
    fn results(&self, ui: &mut Ui, rate: Rate) {
        ui.strong("Same duration · non-drop timecode");
        let gap = ((ui.available_width() - 420.) / 4.).clamp(6., 65.);
        egui::Grid::new("rates")
            .striped(true)
            .spacing([gap, 4.])
            .show(ui, |ui| {
                for label in ["fps", "Frames", "Timecode", "Error", ""] {
                    ui.weak(label);
                }
                ui.end_row();
                for i in 0..RATES.len() {
                    let target = Rate::get(i, false);
                    let n = rate.convert(self.frame, target, self.rounding);
                    let code = target.code(n);
                    let err = n as f64 / target.value() - self.frame as f64 / rate.value();
                    ui.monospace(format!("{:.3}", target.value()));
                    ui.monospace(n.to_string());
                    ui.monospace(&code);
                    ui.monospace(format!("{:+.3} ms", err * 1000.));
                    view::copy(ui, "Copy", &code);
                    ui.end_row();
                }
            });
    }
}
#[test]
fn drop_frame_labels() {
    for f in [30, 60] {
        let skip = f / 15;
        for n in 0..=f * 601 {
            assert_eq!(decode(&encode(n, f, skip), f, skip), Some(n));
        }
    }
    assert_eq!(encode(1800, 30, 2), "00:01:00;02");
    assert_eq!(encode(17982, 30, 2), "00:10:00;00");
    assert_eq!(decode("00:01:00;00", 30, 2), None);
    assert_eq!(decode("00:01:00;02", 30, 0), None);
    assert_eq!(decode("00;01:00:02", 30, 2), None);
}

#[test]
fn rate_rounding_and_last_label() {
    let film = Rate::get(1, false);
    let pal = Rate::get(2, false);
    assert_eq!(film.convert(1, pal, 0), 1);
    assert_eq!(film.convert(1, pal, 2), 2);
    for i in 0..RATES.len() {
        let rate = Rate::get(i, true);
        assert_eq!(
            decode(&rate.code(rate.max()), rate.fps, rate.skip),
            Some(rate.max())
        );
        for target in 0..RATES.len() {
            let output = Rate::get(target, true);
            let n = rate.convert(rate.max(), output, 0);
            assert!(
                (n as f64 / output.value() - rate.max() as f64 / rate.value()).abs()
                    <= 0.501 / output.value()
            );
        }
    }
}
