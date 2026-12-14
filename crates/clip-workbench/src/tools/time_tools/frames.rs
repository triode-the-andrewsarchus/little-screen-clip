use super::*;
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
#[derive(Default)]
pub(super) struct Frames {
    index: usize,
    drop: bool,
    frame: u64,
    code: String,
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
impl Frames {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.heading("Frame rate");
        let previous = (self.index, self.drop);
        ui.horizontal_wrapped(|ui| {
            for (i, &(rate, ntsc)) in RATES.iter().enumerate() {
                ui.selectable_value(
                    &mut self.index,
                    i,
                    if ntsc {
                        format!("{:.3}", rate as f64 / 1.001)
                    } else {
                        rate.to_string()
                    },
                );
            }
        });
        let (fps, ntsc) = RATES[self.index];
        let rate = fps as f64 / if ntsc { 1.001 } else { 1. };
        let drop_ok = ntsc && fps != 24;
        ui.add_enabled_ui(drop_ok, |ui| {
            ui.checkbox(&mut self.drop, "Drop-frame timecode");
        });
        let skip = if self.drop && drop_ok { fps / 15 } else { 0 };
        if previous != (self.index, self.drop)
            || self.code.is_empty() && !ui.ctx().egui_wants_keyboard_input()
        {
            self.code = encode(self.frame, fps, skip);
        }
        ui.separator();
        self.edit(ui, fps, skip, rate);
        if decode(&self.code, fps, skip).is_none() {
            ui.colored_label(ui.visuals().warn_fg_color, "Invalid or skipped frame label");
            return;
        }
        self.results(ui, fps, skip, rate);
    }
    fn edit(&mut self, ui: &mut Ui, fps: u64, skip: u64, rate: f64) {
        let mut secs = self.frame as f64 / rate;
        ui.horizontal_wrapped(|ui| {
            ui.label("HH:MM:SS:FF");
            let r = ui.add(
                TextEdit::singleline(&mut self.code)
                    .desired_width(160.)
                    .font(egui::TextStyle::Monospace),
            );
            if r.changed()
                && let Some(n) = decode(&self.code, fps, skip)
            {
                self.frame = n;
                secs = n as f64 / rate;
            }
            let max = (36000000 * fps - 540000 * skip) - 1;
            if ui
                .add(
                    DragValue::new(&mut self.frame)
                        .range(0..=max)
                        .suffix(" frames"),
                )
                .changed()
            {
                secs = self.frame as f64 / rate;
                self.code = encode(self.frame, fps, skip);
            }
            if ui
                .add(
                    DragValue::new(&mut secs)
                        .range(0.0..=max as f64 / rate)
                        .speed(1. / rate)
                        .fixed_decimals(6)
                        .suffix(" s"),
                )
                .changed()
            {
                self.frame = (secs * rate).round() as u64;
                self.code = encode(self.frame, fps, skip);
            }
        });
    }
    fn results(&self, ui: &mut Ui, fps: u64, skip: u64, rate: f64) {
        output(ui, encode(self.frame, fps, skip));
        ui.label(format!(
            "{:.6} ms per frame   ·   {:.6} seconds elapsed",
            1000. / rate,
            self.frame as f64 / rate
        ));
        if skip != 0 {
            ui.weak(format!("Skips {skip} labels every minute except each tenth minute. All video frames are retained."));
        }
        ui.separator();
        ui.heading("Same duration at other rates");
        egui::Grid::new("rate_table").striped(true).show(ui, |ui| {
            for s in [
                "Rate",
                "Nearest frame",
                "Timecode (non-drop)",
                "Rounding error",
            ] {
                ui.strong(s);
            }
            ui.end_row();
            for &(f, n) in RATES {
                let r = f as f64 / if n { 1.001 } else { 1. };
                let t = self.frame as f64 / rate;
                let count = (t * r).round();
                ui.monospace(format!("{r:.3}"));
                ui.monospace(format!("{count}"));
                ui.monospace(encode(count as u64, f, 0));
                ui.monospace(format!("{:+.3} ms", (count / r - t) * 1000.));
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
}
