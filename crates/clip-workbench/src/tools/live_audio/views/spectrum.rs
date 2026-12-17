//! The spectrum and its history share a log-frequency axis. Hue encodes
//! pitch class relative to the tuner's A4. Level controls height and intensity.
use super::*;
use egui::{Mesh, Painter, epaint::PathStroke};
use little_clip_core::audio::CHROMATIC_NOTE_NAMES;
use little_clip_core::engineering::analysis::SpectrumWindow;

const WIDTH: usize = 1024;
pub(in super::super) const ROWS: usize = 120;

pub(super) fn frequency(t: f32) -> f32 {
    20. * 1000_f32.powf(t)
}

fn column(t: f32) -> usize {
    ((t * WIDTH as f32) as usize).min(WIDTH - 1)
}

// Fit the local maximum in dB, where the Hann main lobe is approximately
// parabolic. A whole bin can span several semitones at bass frequencies.
struct Peak {
    bin: f32,
    db: f32,
    curvature: f32,
}

fn peak_at(bins: &[f32], i: usize) -> Option<Peak> {
    let left = *bins.get(i.checked_sub(1)?)?;
    let center = bins[i];
    let right = *bins.get(i + 1)?;
    if center <= left || center < right {
        return None;
    }
    let curvature = (left - center) + (right - center);
    let slope = (right - left) * 0.5;
    let offset = -slope / curvature;
    Some(Peak {
        bin: i as f32 + offset,
        db: center + slope * offset * 0.5,
        curvature,
    })
}

pub(super) fn local_peaks(bins: &[f32], step: f32) -> impl Iterator<Item = (f32, f32)> + '_ {
    (1..bins.len()).filter_map(move |i| peak_at(bins, i).map(|peak| (peak.bin * step, peak.db)))
}

// The first positive bin matters for short transforms. With a long FFT
// subsonic rumble and ultrasonic signals can instead be outside the plot.
pub(super) fn strongest_peak(bins: &[f32], step: f32) -> Option<(f32, f32)> {
    let (i, &db) = bins
        .iter()
        .enumerate()
        .take((20000. / step).floor() as usize + 1)
        .skip((20. / step).ceil() as usize)
        .max_by(|a, b| a.1.total_cmp(b.1))?;
    if db <= -110. {
        return None;
    }
    Some(peak_at(bins, i).map_or((i as f32 * step, db), |peak| (peak.bin * step, peak.db)))
}

fn level_between_bins(bins: &[f32], bin: f32) -> f32 {
    let i = bin as usize;
    let j = i + 1;
    if let Some(peak) = peak_at(bins, if bins[i] > bins[j] { i } else { j }) {
        return peak.db + 0.5 * peak.curvature * (bin - peak.bin).powi(2);
    }
    egui::lerp(bins[i]..=bins[j], bin.fract())
}

pub(in super::super) fn spectrum_row(bins: &[f32], rate: u32) -> Vec<f32> {
    let step = rate as f32 / (2 * bins.len()) as f32;
    (0..WIDTH)
        .map(|i| {
            let lo = frequency(i as f32 / WIDTH as f32) / step;
            let hi = frequency((i + 1) as f32 / WIDTH as f32) / step;
            if hi - lo < 1. && hi < bins.len().saturating_sub(1) as f32 {
                return level_between_bins(bins, (lo + hi) * 0.5);
            }
            // Preserve narrow peaks at the high end. Include each bin in
            // exactly the column that contains its actual frequency.
            let start = (lo.ceil() as usize).min(bins.len());
            let end = (hi.ceil() as usize).min(bins.len());
            bins[start..end].iter().copied().fold(-120., f32::max)
        })
        .collect()
}

// Follow ColorChord's C-yellow, E-green, G♯-blue anchors. Give each
// semitone a single swatch so a slightly detuned note keeps its identity.
pub(super) const OCTAVE: [[u8; 3]; 12] = [
    [255, 222, 71],
    [211, 241, 62],
    [149, 235, 64],
    [88, 228, 92],
    [32, 210, 131],
    [28, 221, 186],
    [39, 213, 243],
    [62, 165, 255],
    [104, 117, 255],
    [194, 108, 252],
    [255, 95, 161],
    [255, 131, 62],
];

fn pitch_class(hz: f32, reference: f32) -> usize {
    (tuner::midi(hz, reference).round() as i32).rem_euclid(12) as usize
}

fn transform_controls(ui: &mut Ui, id: &str, config: &mut meter::Transform, rate: u32) {
    let resolution = |n: usize| {
        format!(
            "{:.0} ms  ·  {:.2} Hz/bin",
            1000. * n as f32 / rate as f32,
            rate as f32 / n as f32
        )
    };
    ui.weak("FFT");
    egui::ComboBox::from_id_salt((id, "size"))
        .width(86.)
        .height(320.)
        .selected_text(config.size.to_string())
        .show_ui(ui, |ui| {
            for n in [1024, 2048, 4096, 8192, 16384, 32768, 65536] {
                ui.selectable_value(&mut config.size, n, format!("{n}    {}", resolution(n)));
            }
        })
        .response
        .on_hover_text("Short windows follow attacks. Longer windows separate nearby frequencies.");
    let name = |w| match w {
        SpectrumWindow::Hann => "Hann",
        SpectrumWindow::Rectangular => "Rectangular",
        SpectrumWindow::BlackmanHarris => "Blackman–Harris",
    };
    egui::ComboBox::from_id_salt((id, "window"))
        .width(110.)
        .selected_text(name(config.window))
        .show_ui(ui, |ui| {
            for (window, help) in [
                (SpectrumWindow::Hann, "General purpose"),
                (
                    SpectrumWindow::BlackmanHarris,
                    "See faint tones near loud ones with less leakage",
                ),
                (
                    SpectrumWindow::Rectangular,
                    "Narrowest main lobe, best for bin-centered tones",
                ),
            ] {
                ui.selectable_value(&mut config.window, window, name(window))
                    .on_hover_text(help);
            }
        })
        .response
        .on_hover_text("Window function");
    ui.weak(resolution(config.size));
}

struct Scale {
    reference: f32,
    notes: [Color32; 12],
    columns: [Color32; WIDTH],
}
impl Scale {
    fn new(ui: &Ui, reference: f32) -> Self {
        let notes = OCTAVE.map(|[r, g, b]| trace_color(ui, Color32::from_rgb(r, g, b)));
        let columns = std::array::from_fn(|i| {
            let hz = frequency((i as f32 + 0.5) / WIDTH as f32);
            notes[pitch_class(hz, reference)]
        });
        Self {
            reference,
            notes,
            columns,
        }
    }

    fn reading(&self, hz: f32, level: f32) -> String {
        let note = tuner::label(tuner::midi(hz, self.reference).round() as i32);
        format!("{note}   {hz:.1} Hz   {level:.1} dBFS")
    }

    fn legend(&self, ui: &mut Ui, config: &mut meter::Transform, rate: u32) -> Option<usize> {
        let mut selected = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Waterfall")
                .on_hover_text("Newest at bottom   ·   −100 to 0 dBFS");
            transform_controls(ui, "waterfall", config, rate);
            ui.spacing_mut().item_spacing.x = if ui.max_rect().width() < 940. { 1. } else { 3. };
            ui.separator();
            for (i, name) in CHROMATIC_NOTE_NAMES.iter().enumerate() {
                let ink = self.notes[i];
                let (r, response) = ui.allocate_exact_size(
                    vec2(
                        if ui.max_rect().width() < 940. {
                            23.
                        } else {
                            26.
                        },
                        25.,
                    ),
                    Sense::hover(),
                );
                ui.painter().text(
                    r.center() - vec2(0., 3.),
                    Align2::CENTER_CENTER,
                    name,
                    FontId::monospace(13.),
                    ink,
                );
                ui.painter().hline(r.x_range(), r.bottom() - 2., (3., ink));
                if response.hovered() {
                    selected = Some(i);
                }
            }
        });
        selected
    }

    fn note_bands(&self, p: &Painter, chart: Rect, history: Rect, selected: Option<usize>) {
        let low = tuner::midi(20., self.reference);
        let high = tuner::midi(20000., self.reference);
        let width = chart.width() / (high - low);
        for n in low.round() as i32..=high.round() as i32 {
            let x = chart.left() + (n as f32 - low) * width;
            let band = (x - width * 0.5).max(chart.left()).round()
                ..=(x + width * 0.5).min(chart.right()).round();
            let class = n.rem_euclid(12) as usize;
            let color = self.notes[class];
            p.rect_filled(
                Rect::from_x_y_ranges(band.clone(), chart.bottom() + 3. ..=chart.bottom() + 7.),
                0.,
                color,
            );
            if selected != Some(class) || !chart.x_range().contains(x) {
                continue;
            }
            for area in [chart, history] {
                p.rect_filled(
                    Rect::from_x_y_ranges(band.clone(), area.y_range()),
                    0.,
                    color.gamma_multiply(0.18),
                );
                p.vline(x, area.y_range(), (1., color));
            }
            p.text(
                pos2(x, chart.top() - 3.),
                Align2::CENTER_BOTTOM,
                tuner::label(n),
                FontId::monospace(12.),
                color,
            );
        }
    }
}

fn axes(ui: &Ui, chart: Rect) {
    let p = ui.painter();
    let ink = ui.visuals().text_color();
    let grid = Stroke::new(1., plot_grid(ui));
    for db in [-100, -80, -60, -40, -20, 0] {
        let y = chart.top() - db as f32 / 100. * chart.height();
        p.hline(chart.x_range(), y, grid);
        p.text(
            pos2(chart.left() - 7., y),
            Align2::RIGHT_CENTER,
            db,
            FontId::monospace(11.),
            ink,
        );
    }
    for hz in [20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000] {
        let x = chart.left() + chart.width() * (hz as f32 / 20.).log10() / 3.;
        p.vline(x, chart.y_range(), grid);
        let label = if hz >= 1000 {
            format!("{}k", hz / 1000)
        } else {
            hz.to_string()
        };
        p.text(
            pos2(x, chart.bottom() + 18.),
            Align2::CENTER_CENTER,
            label,
            FontId::monospace(12.),
            ink,
        );
    }
}

fn points(chart: Rect, values: &[f32]) -> Vec<egui::Pos2> {
    values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            pos2(
                chart.left() + (i as f32 + 0.5) * chart.width() / WIDTH as f32,
                chart.top() + (-v / 100.).clamp(0., 1.) * chart.height(),
            )
        })
        .collect()
}

fn trace(p: &Painter, chart: Rect, row: &[f32], colors: [Color32; WIDTH]) {
    let line = points(chart, row);
    let mut fill = Mesh::default();
    fill.reserve_vertices(2 * WIDTH);
    fill.reserve_triangles(2 * (WIDTH - 1));
    for (i, (&top, color)) in line.iter().zip(colors).enumerate() {
        fill.colored_vertex(top, color.gamma_multiply(0.42));
        fill.colored_vertex(pos2(top.x, chart.bottom()), color.gamma_multiply(0.06));
        let j = i as u32 * 2;
        if j > 0 {
            fill.add_triangle(j - 2, j - 1, j);
            fill.add_triangle(j, j - 1, j + 1);
        }
    }
    p.add(fill);
    let stroke = PathStroke::new_uv(2., move |_, pt| {
        let ink = colors[column((pt.x - chart.left()) / chart.width())];
        ink.gamma_multiply(((chart.bottom() - pt.y) / 3.).clamp(0., 1.))
    });
    p.add(egui::Shape::line(line, stroke));
}

fn probe<'a>(
    ui: &Ui,
    area: Rect,
    res: egui::Response,
    scale: &Scale,
    rows: impl DoubleEndedIterator<Item = &'a [f32]>,
    history: bool,
) {
    let Some(pt) = res.hover_pos().filter(|pt| area.contains(*pt)) else {
        return;
    };
    let t = (pt.x - area.left()) / area.width();
    let age = if history {
        ROWS - 1 - (((pt.y - area.top()) / area.height() * ROWS as f32) as usize).min(ROWS - 1)
    } else {
        0
    };
    let Some(row) = rows.rev().nth(age) else {
        return;
    };
    let color = scale.notes[pitch_class(frequency(t), scale.reference)];
    ui.painter().vline(pt.x, area.y_range(), (1., color));
    if history {
        ui.painter()
            .hline(area.x_range(), pt.y, (1., ui.visuals().text_color()));
    }
    res.on_hover_text(scale.reading(frequency(t), row[column(t)]));
}

impl State {
    fn spectrum_header(&mut self, ui: &mut Ui) -> Scale {
        let step = self.setup.rate as f32 / self.analysis.live.size as f32;
        ui.horizontal_wrapped(|ui| {
            let compact = ui.max_rect().width() < 1020.;
            if compact {
                ui.spacing_mut().item_spacing.x = 4.;
            }
            ui.strong("Live · dBFS");
            transform_controls(ui, "live", &mut self.analysis.live, self.setup.rate);
            let mut hold = !self.hide_hold;
            if ui.checkbox(&mut hold, "Peak hold").changed() {
                self.hide_hold = !hold;
            }
            self.music.reference(ui);
            let scale = Scale::new(ui, self.music.reference_hz);
            if self.analysis.live == self.meter.analysis.live
                && let Some((hz, level)) = strongest_peak(&self.meter.bins, step)
            {
                let ink = scale.notes[pitch_class(hz, scale.reference)];
                let reading = scale.reading(hz, level);
                if compact {
                    ui.colored_label(ink, format!("{hz:.1} Hz"))
                        .on_hover_text(reading);
                } else {
                    ui.label(RichText::new(reading).color(ink).monospace());
                }
            }
            scale
        })
        .inner
    }

    pub(in super::super) fn spectrum(&mut self, ui: &mut Ui) {
        let old = self.analysis;
        let scale = self.spectrum_header(ui);
        if old.live != self.analysis.live {
            self.meter.bins.clear();
            self.meter.hold.clear();
        }
        let (r, res) = graph(ui, ((ui.available_height() - 54.) * 0.59).max(142.));
        let chart = Rect::from_min_max(r.min + vec2(44., 19.), r.max - vec2(21., 33.));
        axes(ui, chart);
        let p = ui.painter();
        if !self.meter.bins.is_empty() {
            let row = spectrum_row(&self.meter.bins, self.setup.rate);
            if !self.hide_hold && !self.meter.hold.is_empty() {
                let held = spectrum_row(&self.meter.hold, self.setup.rate);
                p.add(egui::Shape::line(
                    points(chart, &held),
                    Stroke::new(1., ui.visuals().weak_text_color()),
                ));
            }
            trace(p, chart, &row, scale.columns);
            probe(
                ui,
                chart,
                res,
                &scale,
                std::iter::once(row.as_slice()),
                false,
            );
        } else {
            p.text(
                chart.center(),
                Align2::CENTER_CENTER,
                "Waiting for audio",
                FontId::proportional(17.),
                ui.visuals().text_color(),
            );
        }
        ui.add_space(8.);
        let selected = scale.legend(ui, &mut self.analysis.waterfall, self.setup.rate);
        if old.waterfall != self.analysis.waterfall {
            self.history.clear();
        }
        if old != self.analysis {
            self.freeze = false;
            self.command(Command::Analysis(self.analysis));
        }
        let (r, hover) = graph(ui, (ui.available_height() - 8.).max(74.));
        let area = Rect::from_min_max(r.min + vec2(44., 0.), r.max - vec2(21., 0.));
        if !self.history.is_empty() {
            self.spectrogram(ui, area, &scale);
            probe(
                ui,
                area,
                hover,
                &scale,
                self.history.iter().map(|(_, row)| row.as_slice()),
                true,
            );
        }
        scale.note_bands(ui.painter(), chart, area, selected);
    }

    fn spectrogram(&mut self, ui: &Ui, area: Rect, scale: &Scale) {
        let background = plot_bg(ui);
        let mut image = egui::ColorImage::filled([WIDTH, ROWS], background);
        let stride = if area.height() < 130. { 60 } else { 24 };
        for (i, (seconds, row)) in self.history.iter().rev().take(ROWS).enumerate() {
            if i % stride == 0 {
                let y = area.bottom() - i as f32 * area.height() / ROWS as f32;
                let elapsed = self.meter.seconds - seconds;
                ui.painter().text(
                    pos2(area.left() - 4., y.min(area.bottom() - 9.)),
                    Align2::RIGHT_CENTER,
                    format!("{elapsed:.1}s"),
                    FontId::monospace(11.),
                    ui.visuals().weak_text_color(),
                );
            }
            for (x, db) in row.iter().enumerate() {
                let level = (1. + db / 100.).clamp(0., 1.);
                image[(x, ROWS - 1 - i)] = background.lerp_to_gamma(scale.columns[x], level);
            }
        }
        let options = egui::TextureOptions::NEAREST;
        let texture = if let Some(tex) = &mut self.texture {
            tex.set(image, options);
            tex
        } else {
            self.texture
                .insert(ui.ctx().load_texture("live-spectrum", image, options))
        };
        ui.painter().image(
            texture.id(),
            area,
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::WHITE,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_peak_tracks_the_visible_band_including_bin_one_on_short_windows() {
        let mut bins = vec![-120.; 512];
        bins[1] = -12.;
        bins[500] = -6.;
        assert_eq!(strongest_peak(&bins, 46.875), Some((46.875, -12.)));
        bins[1] = -3.;
        assert_eq!(strongest_peak(&bins, 1.), Some((500., -6.)));
    }

    #[test]
    fn every_note_repeats_its_swatch_in_both_themes_and_tracks_the_tuner() {
        let ctx = egui::Context::default();
        for visuals in [egui::Visuals::dark(), egui::Visuals::light()] {
            ctx.set_visuals(visuals);
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                for reference in [415., 432., 440., 466.] {
                    let scale = Scale::new(ui, reference);
                    for (key, &ink) in scale.notes.iter().enumerate() {
                        assert!(!scale.notes[..key].contains(&ink));
                        for octave in 0..9 {
                            let hz =
                                reference * 2f32.powf((key as f32 - 9.) / 12. + octave as f32 - 3.);
                            let t = (hz / 20.).log10() / 3.;
                            assert_eq!(scale.columns[column(t)], ink, "key {key} at {hz} Hz");
                        }
                    }
                }
            });
            output.textures_delta.clear();
        }
    }

    #[test]
    fn measured_octaves_peak_in_the_a_band_even_between_fft_bins() {
        use crate::tools::live_audio::engine::Frame;
        for rate in [44100, 48000, 88200, 96000] {
            let mut analyzer = meter::Analyzer::new(rate).unwrap();
            for octave in 0..9 {
                let hz = 55. * 2f32.powi(octave);
                let n = meter::Analysis::default().live.size;
                for i in 0..n {
                    let sample = (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin();
                    analyzer.push(Frame {
                        audio: [sample * 0.5; 2],
                        ..Default::default()
                    });
                }
                let bins = analyzer.read().unwrap().bins;
                let strongest = |data: &[f32]| {
                    data.iter()
                        .enumerate()
                        .max_by(|a, b| a.1.total_cmp(b.1))
                        .unwrap()
                        .0
                };
                let peak = peak_at(&bins, strongest(&bins)).unwrap();
                let measured = peak.bin * rate as f32 / n as f32;
                assert_eq!(
                    pitch_class(measured, 440.),
                    9,
                    "{hz} at {rate} Hz read as {measured}"
                );
                let row = spectrum_row(&bins, rate);
                let visible = frequency((strongest(&row) as f32 + 0.5) / WIDTH as f32);
                assert_eq!(
                    pitch_class(visible, 440.),
                    9,
                    "{hz} at {rate} Hz drawn at {visible}"
                );
            }
        }
    }
}
