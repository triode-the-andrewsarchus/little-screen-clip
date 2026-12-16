use super::{Arc, Cache, Model, ScrollArea, Ui, dsp::*, files};
use crate::tools::view::number_size;
use crate::tools::view::trace_color;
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
        if self.amplitude == 0. {
            self.amplitude = 0.5;
            self.bin = 16;
        }
        let names: Vec<_> = state
            .get_parsed_equations()
            .0
            .into_iter()
            .map(|e| e.target_var)
            .collect();
        if names.is_empty() {
            ui.label("Enter equations first.");
            return;
        }
        egui::Panel::left("lab_controls")
            .exact_size(288.)
            .resizable(false)
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .id_salt("lab_settings")
                    .show(ui, |ui| {
                        self.controls(ui, &names, rate);
                    });
            });
        egui::Frame::NONE
            .inner_margin(egui::Margin {
                left: 12,
                ..Default::default()
            })
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.sweep, false, "Waveform");
                    ui.add_enabled_ui(self.input != self.output, |ui| {
                        ui.selectable_value(&mut self.sweep, true, "Tone sweep");
                    })
                    .response
                    .on_disabled_hover_text("Choose different input and output signals");
                    ui.separator();
                    if self.sweep || self.wav.is_some() {
                        ui.strong(format!("{} → {}", self.input, self.output));
                    } else {
                        ui.strong(format!("Output · {}", self.output));
                    }
                    if self.fixed {
                        ui.label(format!(
                            "{} bits · {} fractional",
                            self.precision.bits, self.precision.frac
                        ));
                    }
                });
                ScrollArea::vertical()
                    .id_salt(("lab", self.sweep))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.results(ui, state, *rate);
                    });
            });
    }
    fn results(&mut self, ui: &mut Ui, state: &DocumentState, rate: u32) {
        let request = Request {
            model: Model::new(state, false),
            input: self.input.clone(),
            output: self.output.clone(),
            wav: if self.sweep { None } else { self.wav.clone() },
            precision: self.fixed.then_some(self.precision),
            amplitude: self.amplitude,
            bin: self.bin,
            sweep: self.sweep,
        };
        let Some(a) = self.cache.get(ui, false, request, Request::run) else {
            if let Some((key, old)) = self.cache.updating() {
                if key.sweep && self.sweep {
                    let mut previous = key.bin;
                    ui.add_enabled_ui(false, |ui| {
                        response(ui, old, rate, &mut self.chart, &mut previous)
                    });
                    ui.weak("Updating · previous measurement");
                } else {
                    ui.spinner();
                }
            }
            return;
        };
        if self.sweep {
            response(ui, a, rate, &mut self.chart, &mut self.bin);
        } else {
            playback(ui, a, rate, self.fixed, &mut self.player, &mut self.message);
            if self.files {
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.save_path)
                            .desired_width(290.)
                            .hint_text("/path/to/output.wav"),
                    );
                    if ui.button("Save WAV").clicked() {
                        self.message = files::wav_write(&self.save_path, rate, &a.processed)
                            .err()
                            .unwrap_or_else(|| "Saved float WAV".into());
                    }
                });
            }
            waveform(ui, a, rate, self.fixed);
        }
        ui.separator();
        stability(ui, a);
    }
    fn controls(&mut self, ui: &mut Ui, names: &[String], rate: &mut u32) {
        ui.strong("Signal path");
        ui.horizontal_wrapped(|ui| {
            ui.label("Sample rate");
            super::sample_rate(ui, rate);
        });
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
        let (source, explanation) = if self.sweep {
            (
                "Send tone to",
                "The sine wave replaces this equation during the sweep.",
            )
        } else if self.files {
            (
                "Send WAV to",
                "A loaded WAV replaces this equation during playback and analysis.",
            )
        } else {
            (
                "Pole analysis",
                "This signal starts the pole and zero analysis. Playback follows the equations.",
            )
        };
        egui::Grid::new("lab_route")
            .min_col_width(68.)
            .show(ui, |ui| {
                for (label, key) in [(source, &mut self.input), ("Output", &mut self.output)] {
                    if label == source && names.len() == 1 {
                        continue;
                    }
                    ui.label(label);
                    egui::ComboBox::from_id_salt(label)
                        .width(143.)
                        .selected_text(key.as_str())
                        .show_ui(ui, |ui| {
                            for n in names {
                                ui.selectable_value(key, n.clone(), n);
                            }
                        });
                    ui.end_row();
                }
            });
        if names.len() > 1 {
            ui.add(egui::Label::new(egui::RichText::new(explanation).weak()).wrap());
        }
        if self.input == self.output {
            self.sweep = false;
        }
        ui.separator();
        if self.sweep {
            self.player = None;
            self.tone_controls(ui, *rate);
        } else {
            self.wave_controls(ui, rate);
        }
        ui.separator();
        ui.checkbox(&mut self.fixed, "Simulate fixed point");
        if self.fixed {
            self.fixed_controls(ui);
        }
    }
    fn tone_controls(&mut self, ui: &mut Ui, rate: u32) {
        ui.strong("Sine stimulus").on_hover_text(
            "Each tone starts at zero state with 2,048 warm-up samples and 1,024 measured samples.",
        );
        ui.horizontal(|ui| {
            ui.label("Peak amplitude");
            ui.add(
                egui::DragValue::new(&mut self.amplitude)
                    .min_size(number_size(ui, "88.888"))
                    .range(0.001..=10.)
                    .speed(0.01),
            );
        });
        let step = rate as f64 / N as f64;
        let mut hz = self.bin as f64 * step;
        ui.horizontal(|ui| {
            ui.label("Inspect");
            if ui
                .add(
                    egui::DragValue::new(&mut hz)
                        .min_size(number_size(ui, "888888.88 Hz"))
                        .speed(step / 3.)
                        .range(step..=step * 511.)
                        .fixed_decimals(2)
                        .suffix(" Hz"),
                )
                .changed()
            {
                self.bin = tone_bin(hz, rate);
            }
        });
        if self.chart == 4 {
            ui.weak("Adjust Inspect to set the fundamental frequency.");
        } else {
            ui.weak("Click the curve to inspect a tone. Frequencies snap to FFT bins.");
        }
    }
    fn wave_controls(&mut self, ui: &mut Ui, rate: &mut u32) {
        ui.strong("Waveform source");
        ui.horizontal(|ui| {
            if ui.selectable_label(!self.files, "Equations").clicked() {
                self.wav = None;
                self.files = false;
            }
            ui.selectable_value(&mut self.files, true, "WAV files");
        });
        if self.files {
            self.input_controls(ui, rate);
        }
        if let Some(data) = &self.wav {
            ui.label(format!("WAV · {} samples", data.len()));
        } else if self.files {
            ui.weak("Using equations until a WAV is loaded.");
        }
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
    }
    fn fixed_controls(&mut self, ui: &mut Ui) {
        let p = &mut self.precision;
        ui.horizontal_wrapped(|ui| {
            ui.label("Signed");
            ui.add(
                egui::DragValue::new(&mut p.bits)
                    .min_size(number_size(ui, "88 bits"))
                    .range(2..=32)
                    .suffix(" bits"),
            );
            ui.add(
                egui::DragValue::new(&mut p.frac)
                    .min_size(number_size(ui, "88 fractional"))
                    .range(0..=p.bits - 1)
                    .suffix(" fractional"),
            );
        });
        ui.horizontal(|ui| {
            ui.label("Overflow");
            ui.selectable_value(&mut p.wrap, false, "Saturate");
            ui.selectable_value(&mut p.wrap, true, "Wrap");
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Round");
            ui.selectable_value(&mut p.truncate, false, "Nearest");
            ui.selectable_value(&mut p.truncate, true, "Truncate");
        });
    }
    fn input_controls(&mut self, ui: &mut Ui, rate: &mut u32) {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.path)
                    .desired_width(ui.available_width() - 10.)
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
        });
    }
}
fn tone_bin(hz: f64, rate: u32) -> usize {
    (hz * N as f64 / rate as f64)
        .round()
        .clamp(1., (N / 2 - 1) as f64) as usize
}

#[test]
fn inspect_snaps_to_nearest_non_dc_bin_below_nyquist() {
    assert_eq!(tone_bin(0., 48000), 1);
    assert_eq!(tone_bin(760., 48000), 16);
    assert_eq!(tone_bin(24000., 48000), 511);
    assert_eq!(tone_bin(4410., 44100), 102);
}

fn playback(
    ui: &mut Ui,
    a: &Analysis,
    rate: u32,
    fixed: bool,
    player: &mut Option<rodio::Player>,
    message: &mut String,
) {
    ui.horizontal_wrapped(|ui| {
        if ui.button("Play output").clicked() {
            *message = play(player, &a.processed, rate).err().unwrap_or_default();
        }
        if fixed && ui.button("Play reference").clicked() {
            *message = play(player, &a.clean, rate).err().unwrap_or_default();
        }
        if ui
            .add_enabled(
                player.as_ref().is_some_and(|p| !p.empty()),
                egui::Button::new("Stop"),
            )
            .clicked()
        {
            *player = None;
        }
        ui.weak(format!(
            "{} samples · {:.3} s",
            a.processed.len(),
            a.processed.len() as f64 / rate as f64
        ));
    });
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
fn signal_plot<'a>(ui: &Ui, a: &Analysis, plot: Plot<'a>) -> Plot<'a> {
    plot.height((ui.available_height() - if a.stability.is_ok() { 183. } else { 106. }).max(190.))
        .grid_spacing(22.0..=330.0)
        .grid_color(ui.visuals().text_color().gamma_multiply(0.52))
        .allow_drag(false)
        .allow_scroll(false)
        .allow_zoom(false)
}
const SIGNAL: egui::Color32 = egui::Color32::from_rgb(52, 174, 222);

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
    let output = trace_color(ui, SIGNAL);
    let reference = trace_color(ui, egui::Color32::ORANGE);
    signal_plot(ui, a, Plot::new("lab_signals"))
        .legend(Legend::default())
        .y_axis_label("Amplitude")
        .x_axis_label("Seconds")
        .show(ui, |p| {
            if fixed {
                p.line(
                    Line::new("Reference", envelope(&a.clean, rate))
                        .width(1.7)
                        .color(reference),
                );
            }
            p.line(
                Line::new("Output", envelope(&a.processed, rate))
                    .width(1.7)
                    .color(output),
            );
        });
}
fn plot_measurement(
    p: &mut egui_plot::PlotUi<'_>,
    a: &Analysis,
    rate: u32,
    chart: usize,
    bin: usize,
    ink: egui::Color32,
) {
    if chart == 4 {
        for (i, &h) in a.harmonics.iter().enumerate().take(64) {
            let x = ((i + 1) * bin) as f64 * rate as f64 / N as f64;
            p.line(
                Line::new(
                    format!("H{}", i + 1),
                    vec![[x, -150.], [x, 20. * h.max(1e-7).log10()]],
                )
                .width(3.)
                .color(ink),
            );
        }
    } else {
        let points = a
            .response
            .iter()
            .filter_map(|v| {
                Some([
                    v.frequency * rate as f64,
                    match chart {
                        0 => v.gain,
                        1 => v.phase.to_degrees(),
                        2 => v.delay?,
                        _ => v.thd?,
                    },
                ])
            })
            .collect::<Vec<_>>();
        p.line(Line::new("Measured", points).width(2.).color(ink));
    }
}
fn response(ui: &mut Ui, a: &Analysis, rate: u32, chart: &mut usize, selected: &mut usize) {
    let bin = *selected;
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

    let ink = trace_color(ui, SIGNAL);
    let tone = trace_color(ui, egui::Color32::ORANGE);
    signal_plot(ui, a, Plot::new(("response", *chart)))
        .x_axis_label("Hz")
        .show(ui, |p| {
            if *chart != 4
                && p.response().clicked()
                && let Some(point) = p.pointer_coordinate()
            {
                *selected = tone_bin(point.x, rate);
            }
            p.vline(egui_plot::VLine::new("Tone", bin as f64 * rate as f64 / N as f64).color(tone));
            plot_measurement(p, a, rate, *chart, bin, ink);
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
        ui.monospace(format!("Finite-time Lyapunov exponent ≈ {v:.6} per step"))
            .on_hover_text(
                "Central differences with a machine-epsilon floor for unresolved slopes.",
            );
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
            egui::ScrollArea::vertical()
                .id_salt("roots")
                .min_scrolled_height(0.)
                .max_height(95.)
                .show(ui, |ui| {
                    for (name, roots) in [("Poles", &s.poles), ("Zeros", &s.zeros)] {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(name);
                            for z in roots {
                                ui.monospace(format!("{:.5}{:+.5}i", z.re, z.im));
                            }
                        });
                    }
                });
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
