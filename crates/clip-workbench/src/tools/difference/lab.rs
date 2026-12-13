use super::{Arc, Cache, Model, ScrollArea, Ui, dsp::*, files};
use difference_equation_calc::document::DocumentState;
use egui_plot::{Legend, Line, Plot};
use std::num::{NonZeroU16, NonZeroU32};
#[derive(Default)]
pub struct Lab {
    pub input: String,
    pub output: String,
    files: bool,
    path: String,
    save_path: String,
    message: String,
    wav: Option<Arc<Vec<f64>>>,
    precision: Precision,
    fixed: bool,
    pub sweep: bool,
    amplitude: f64,
    bin: usize,
    chart: usize,
    player: Option<rodio::Player>,
    cache: Cache<Request, Analysis>,
}
impl Lab {
    pub fn suspend(&mut self) {
        self.cache.cancel();
        self.player = None;
    }
    pub fn show(&mut self, ui: &mut Ui, state: &DocumentState, rate: &mut u32) {
        if !self.controls(ui, state, *rate) {
            return;
        }
        if self.files {
            self.input_controls(ui, rate);
        }
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
        let request = Request {
            model: Model::new(state, false),
            input: self.input.clone(),
            output: self.output.clone(),
            wav: self.wav.clone(),
            precision: self.fixed.then_some(self.precision),
            amplitude: self.amplitude,
            bin: self.bin,
            sweep: self.sweep,
        };
        let Some(a) = self.cache.get(ui, false, request, Request::run) else {
            ui.weak("Computing signal…");
            return;
        };
        ui.horizontal_wrapped(|ui| {
            if ui.button("Play output").clicked() {
                self.message = play(&mut self.player, &a.processed, *rate)
                    .err()
                    .unwrap_or_default();
            }
            if self.fixed && ui.button("Play reference").clicked() {
                self.message = play(&mut self.player, &a.clean, *rate)
                    .err()
                    .unwrap_or_default();
            }
            if ui.button("Stop").clicked() {
                self.player = None;
            }
            ui.weak(format!("{:.3} s", a.processed.len() as f64 / *rate as f64));
            if !self.files {
                return;
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.save_path)
                    .desired_width(290.)
                    .hint_text("/path/to/output.wav"),
            );
            if ui.button("Save WAV").clicked() {
                self.message = files::wav_write(&self.save_path, *rate, &a.processed)
                    .err()
                    .unwrap_or_else(|| "Saved float WAV".into());
            }
        });
        ScrollArea::vertical().id_salt("lab").show(ui, |ui| {
            if self.sweep {
                response(ui, a, *rate, &mut self.chart, self.bin);
            }
            waveform(ui, a, *rate, self.fixed);
            stability(ui, a);
        });
    }
    fn controls(&mut self, ui: &mut Ui, state: &DocumentState, rate: u32) -> bool {
        let names: Vec<_> = state
            .get_parsed_equations()
            .0
            .into_iter()
            .map(|e| e.target_var)
            .collect();
        if names.is_empty() {
            ui.label("Enter equations first.");
            return false;
        }
        if !names.contains(&self.input) {
            self.input = names
                .iter()
                .find(|s| *s == "x")
                .unwrap_or(&names[0])
                .clone();
            self.wav = None;
        }
        if !names.contains(&self.output) {
            self.output = names.last().unwrap().clone();
        }
        ui.horizontal_wrapped(|ui| {
            for (label, key) in [("Input", &mut self.input), ("Output", &mut self.output)] {
                ui.label(label);
                egui::ComboBox::from_id_salt(label)
                    .selected_text(key.as_str())
                    .show_ui(ui, |ui| {
                        for n in &names {
                            ui.selectable_value(key, n.clone(), n);
                        }
                    });
            }
            ui.toggle_value(&mut self.fixed, "Fixed point");
            if ui
                .add_enabled(
                    self.input != self.output,
                    egui::Button::selectable(self.sweep, "Tone sweep"),
                )
                .clicked()
            {
                self.sweep = !self.sweep;
            }
            ui.toggle_value(&mut self.files, "WAV files");
            if self.wav.is_some() {
                ui.strong(format!("WAV → {}", self.input));
            }
            if self.input == self.output {
                self.sweep = false;
            }
        });
        if self.fixed {
            self.fixed_controls(ui);
        }
        if self.sweep {
            ui.horizontal_wrapped(|ui| {
                ui.label("Peak amplitude");
                if self.amplitude == 0. {
                    self.amplitude = 0.5;
                }
                ui.add(
                    egui::DragValue::new(&mut self.amplitude)
                        .range(0.001..=10.)
                        .speed(0.01),
                );
                ui.label("Inspect tone");
                if self.bin == 0 {
                    self.bin = 16;
                }
                ui.add(
                    egui::DragValue::new(&mut self.bin)
                        .range(1..=511)
                        .prefix("Bin "),
                );
                ui.monospace(format!(
                    "{:.2} Hz",
                    self.bin as f64 * rate as f64 / N as f64
                ));
            });
        }
        true
    }
    fn fixed_controls(&mut self, ui: &mut Ui) {
        let p = &mut self.precision;
        ui.horizontal_wrapped(|ui| {
            ui.label("Signed");
            ui.add(
                egui::DragValue::new(&mut p.bits)
                    .range(2..=32)
                    .suffix(" bits"),
            );
            ui.add(
                egui::DragValue::new(&mut p.frac)
                    .range(0..=p.bits - 1)
                    .suffix(" fractional"),
            );
            ui.selectable_value(&mut p.wrap, false, "Saturate");
            ui.selectable_value(&mut p.wrap, true, "Wrap");
            ui.selectable_value(&mut p.truncate, false, "Nearest");
            ui.selectable_value(&mut p.truncate, true, "Truncate");
        });
    }
    fn input_controls(&mut self, ui: &mut Ui, rate: &mut u32) {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.path)
                    .desired_width(310.)
                    .hint_text("/path/to/input.wav"),
            );
            let load = ui
                .button("Load WAV")
                .on_hover_text("Use a mono mix as the selected input in Signal lab");
            if load.clicked() {
                match files::wav_read(&self.path) {
                    Ok((fs, data)) => {
                        *rate = fs;
                        self.wav = Some(Arc::new(data));
                        self.message.clear();
                    }
                    Err(e) => self.message = e,
                }
            }
            if self.wav.is_some() && ui.button("Use equations").clicked() {
                self.wav = None;
            }
        });
    }
}
fn play(player: &mut Option<rodio::Player>, data: &[f64], rate: u32) -> Result<()> {
    let peak = data.iter().map(|v| v.abs()).fold(1., f64::max);
    let length = if data.len() < rate as usize / 4 {
        (rate as usize).div_ceil(data.len()) * data.len()
    } else {
        data.len()
    };
    let samples: Vec<_> = data
        .iter()
        .cycle()
        .take(length)
        .enumerate()
        .map(|(i, x)| {
            let fade = (i.min(length - 1 - i) as f64 / 64.).min(1.);
            (x / peak * 0.25 * fade) as f32
        })
        .collect();
    let p = clip_studios::new_shared_audio_player().ok_or("Audio device unavailable")?;
    p.append(rodio::buffer::SamplesBuffer::new(
        NonZeroU16::MIN,
        NonZeroU32::new(rate).ok_or("Invalid rate")?,
        samples,
    ));
    *player = Some(p);
    Ok(())
}
fn waveform(ui: &mut Ui, a: &Analysis, rate: u32, fixed: bool) {
    if fixed {
        let rms = (a
            .processed
            .iter()
            .zip(&a.clean)
            .map(|(x, y)| (x - y).powi(2))
            .sum::<f64>()
            / a.clean.len() as f64)
            .sqrt();
        ui.monospace(format!("{} overflows · RMS error {rms:.5e}", a.clips));
    }
    Plot::new("lab_signals")
        .height(238.)
        .allow_scroll(false)
        .allow_zoom(false)
        .legend(Legend::default())
        .x_axis_label("Seconds")
        .show(ui, |p| {
            for (label, ys) in [("Reference", &a.clean), ("Output", &a.processed)] {
                if !fixed && label == "Reference" {
                    continue;
                }
                p.line(Line::new(label, envelope(ys, rate)).width(1.7).color(
                    if label == "Reference" {
                        egui::Color32::ORANGE
                    } else {
                        egui::Color32::from_rgb(52, 174, 222)
                    },
                ));
            }
        });
}
fn response(ui: &mut Ui, a: &Analysis, rate: u32, chart: &mut usize, bin: usize) {
    ui.horizontal_wrapped(|ui| {
        for (i, s) in [
            "Gain (dB)",
            "Phase (°)",
            "Group delay (samples)",
            "THD (%)",
            "Harmonics (dBFS)",
        ]
        .iter()
        .enumerate()
        {
            ui.selectable_value(chart, i, *s);
        }
    });
    ui.weak("Stepped sine · zero initial state · 2,048 warm-up samples · 1,024 measured");
    Plot::new(("response", *chart))
        .height(238.)
        .allow_scroll(false)
        .allow_zoom(false)
        .x_axis_label("Hz")
        .show(ui, |p| {
            p.vline(
                egui_plot::VLine::new("Tone", bin as f64 * rate as f64 / N as f64)
                    .color(egui::Color32::ORANGE),
            );
            if *chart == 4 {
                for (i, &h) in a.harmonics.iter().enumerate().take(64) {
                    let x = ((i + 1) * bin) as f64 * rate as f64 / N as f64;
                    p.line(
                        Line::new(
                            format!("H{}", i + 1),
                            vec![[x, -150.], [x, 20. * h.max(1e-7).log10()]],
                        )
                        .width(3.),
                    );
                }
            } else {
                let points = a
                    .response
                    .iter()
                    .filter_map(|v| {
                        Some([
                            v.frequency * rate as f64,
                            match *chart {
                                0 => v.gain,
                                1 => v.phase.to_degrees(),
                                2 => v.delay?,
                                _ => v.thd?,
                            },
                        ])
                    })
                    .collect::<Vec<_>>();
                p.line(
                    Line::new("Measured", points)
                        .width(2.)
                        .color(egui::Color32::from_rgb(52, 174, 222)),
                );
            }
        });
    if let Some(v) = a
        .response
        .iter()
        .find(|v| v.frequency == bin as f64 / N as f64)
    {
        ui.monospace(format!(
            "{:.2} Hz   {:.2} dB   {:.2}°   THD {}",
            v.frequency * rate as f64,
            v.gain,
            v.phase.to_degrees(),
            v.thd.map_or("unavailable".into(), |x| format!("{x:.4}%"))
        ));
    }
}
fn stability(ui: &mut Ui, a: &Analysis) {
    if let Some(v) = a.lyapunov {
        ui.monospace(format!("Finite-time Lyapunov exponent {v:.6} per step"));
    }
    match &a.stability {
        Ok(s) => {
            let label = if s.margin.abs() < 1e-9 {
                "On unit circle"
            } else if s.margin > 0. {
                "Stable"
            } else {
                "Unstable"
            };
            ui.strong(format!(
                "Linear recurrence · {label} · radial margin {:.6}",
                s.margin
            ));
            for (name, roots) in [("Poles", &s.poles), ("Zeros", &s.zeros)] {
                ui.horizontal_wrapped(|ui| {
                    ui.label(name);
                    for z in roots {
                        ui.monospace(format!("{:.5}{:+.5}i", z.re, z.im));
                    }
                });
            }
        }
        Err(e) => {
            ui.weak(e);
        }
    }
}

// Preserve both extrema in temporal order without drawing every WAV frame.
fn envelope(samples: &[f64], rate: u32) -> Vec<[f64; 2]> {
    let size = samples.len().div_ceil(1600).max(1);
    let mut points = Vec::with_capacity(3200);
    for (k, chunk) in samples.chunks(size).enumerate() {
        let (mut lo, mut hi) = (0, 0);
        for (i, &v) in chunk.iter().enumerate() {
            if v < chunk[lo] {
                lo = i;
            }
            if v > chunk[hi] {
                hi = i;
            }
        }
        let point = |i| [(k * size + i) as f64 / rate as f64, chunk[i]];
        points.push(point(lo.min(hi)));
        if lo != hi {
            points.push(point(lo.max(hi)));
        }
    }
    points
}
