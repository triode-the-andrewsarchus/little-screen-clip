use super::{
    spectra::{Input, PeakWindow, Region, ResultView, Spectra},
    timeline,
};
use crate::file_manager::scope_view::plot;
use egui::{Align2, Button, Color32, FontId, Label, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use little_clip_core::engineering::{
    analysis::{Clock, SpectralSurvey, Spectrum, SpectrumWindow},
    waveforms::{Peak, display_value},
};
use std::ops::Range;

pub(in crate::file_manager) fn spectrum_dock(ui: &mut Ui, id: &str, content: impl FnOnce(&mut Ui)) {
    let available = ui.available_height();
    let height = (available * 0.48)
        .clamp(258.0, 396.0)
        .min((available - 85.0).max(0.0));
    egui::Panel::bottom(ui.scope_id().with(id))
        .resizable(false)
        .exact_size(height)
        .frame(egui::Frame::NONE)
        .show(ui, |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(ui.max_rect()));
            ui.set_min_height(height);
            content(ui);
        });
}

pub(in crate::file_manager) fn spectrum_rect(
    ui: &mut Ui,
    min_height: f32,
) -> (Rect, egui::Response) {
    let height = (ui.available_height() - 48.0).max(min_height);
    let (area, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
    (
        Rect::from_min_max(area.min + vec2(58.0, 7.0), area.max - vec2(8.0, 15.0)),
        response,
    )
}

pub(in crate::file_manager) struct Display<'a> {
    pub span: &'a mut Option<Range<f64>>,
    pub marker: &'a mut Option<f64>,
    pub db: bool,
    pub color: Color32,
}

fn frequency_domain(spectrum: &Spectrum) -> Option<Range<f64>> {
    let last = spectrum.peak_amplitude.len().checked_sub(1)?;
    let end = last as f64 * spectrum.bin_hz;
    (spectrum.bin_hz > 0.0 && end.is_finite()).then_some(0.0..end)
}

impl Display<'_> {
    pub fn navigate(
        &mut self,
        rect: Rect,
        response: &egui::Response,
        survey: &SpectralSurvey,
        linked: bool,
    ) -> Range<f64> {
        let spectrum = &survey.spectrum;
        let Some(domain) = frequency_domain(spectrum) else {
            return 0.0..0.0;
        };
        let mut span = self
            .span
            .as_ref()
            .filter(|range| range.start.is_finite() && range.end.is_finite())
            .map_or_else(
                || domain.clone(),
                |range| timeline::fit(&domain, range.clone(), spectrum.bin_hz * 0.25),
            );
        if let Some(next) = timeline::navigate(
            rect,
            response,
            &span,
            &domain,
            spectrum.bin_hz * 0.25,
            linked,
        ) {
            span = next;
            *self.span = Some(span.clone());
        }
        if (response.clicked() || response.secondary_clicked())
            && let Some(pointer) = response.interact_pointer_pos()
            && rect.contains(pointer)
        {
            *self.marker = Some(plot::at(rect, &span, pointer.x));
        }
        span
    }

    pub fn paint(
        &self,
        ui: &Ui,
        rect: Rect,
        survey: &SpectralSurvey,
        span: &Range<f64>,
        unit: &str,
    ) -> Option<usize> {
        let spectrum = &survey.spectrum;
        frequency_domain(spectrum)?;
        if !span.start.is_finite() || !span.end.is_finite() || span.start > span.end {
            return None;
        }
        let last = spectrum.peak_amplitude.len().saturating_sub(1);
        let hz = |bin| bin as f64 * spectrum.bin_hz;
        let bin = |frequency: f64| {
            (frequency / spectrum.bin_hz)
                .round()
                .clamp(0.0, last as f64) as usize
        };
        let first = bin(span.start);
        let stop = bin(span.end).saturating_add(1);
        let values = spectrum.peak_amplitude.get(first..stop)?;
        let stride = values.len().div_ceil((rect.width() as usize).max(8)).max(1);
        let (peaks, bounds) = display_peaks(values, stride, self.db);
        let painter = ui.painter();
        let clip = painter.with_clip_rect(rect.intersect(ui.clip_rect()));
        let ink = ui.visuals().weak_text_color();
        clip.rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
        plot::labelled_x_axis(painter, rect, span, "Hz", ink);
        amplitude_ticks(
            painter,
            rect,
            bounds,
            if self.db { "dB" } else { unit },
            ink,
        );
        plot::draw_raw(
            &clip,
            rect,
            span,
            plot::SampleSeries {
                start: hz(first),
                step: stride as f64 * spectrum.bin_hz,
                values: &peaks,
            },
            bounds,
            self.color,
        );
        if let Some(marker) = *self.marker {
            let mark = bin(marker);
            let x = plot::x_at(rect, span, hz(mark));
            clip.vline(
                x,
                rect.y_range(),
                Stroke::new(1.2, ui.visuals().text_color()),
            );

            return Some(mark);
        }
        (first.max(1)..stop)
            .max_by(|&a, &b| spectrum.peak_amplitude[a].total_cmp(&spectrum.peak_amplitude[b]))
    }
}

pub(in crate::file_manager) fn peak_reading(
    result: ResultView<'_>,
    survey: &SpectralSurvey,
    bin: usize,
    db: bool,
) -> Option<(PeakWindow, String)> {
    let channel = result.input.channel();
    let measured = survey.peak_interval(bin)?;
    let interval = channel.time_at(measured.start)..channel.time_at(measured.end);
    let hz = bin as f64 * survey.spectrum.bin_hz;
    let amplitude = *survey.spectrum.peak_amplitude.get(bin)?;
    let gain = if db {
        format!("{:.2} dB", amplitude_value(amplitude, true))
    } else {
        display_value(f64::from(amplitude), &channel.unit)
    };
    Some((PeakWindow { interval, hz }, gain))
}

fn spectrum_readout(
    ui: &mut Ui,
    result: ResultView<'_>,
    survey: &SpectralSurvey,
    bin: usize,
    db: bool,
    clock: Clock,
) -> Option<PeakWindow> {
    let (window, gain) = peak_reading(result, survey, bin, db)?;
    let channel = result.input.channel();
    let requested = channel.time_at(result.rows.start)..channel.time_at(result.rows.end);
    let reveal = ui
        .horizontal_wrapped(|ui| {
            ui.monospace(format!("{} · {gain}", display_value(window.hz, "Hz")));
            ui.add(
                clip_ui::buttons::ButtonRole::Secondary
                    .for_ui(
                        ui,
                        format!("Show peak window  {}", time_range(&window.interval, clock)),
                    )
                    .small(),
            )
            .on_hover_text("Inspect the source samples that produced this frequency bin")
            .clicked()
        })
        .inner;
    ui.horizontal_wrapped(|ui| {
        ui.weak(format!("FFT input  {}", time_range(&requested, clock)));
        if survey.windows > 1 || survey.covered_samples < survey.requested_samples {
            ui.weak(format!(
                "{} windows · {:.1}% sample coverage",
                survey.windows,
                survey.covered_samples as f64 * 100.0 / survey.requested_samples as f64
            ));
        }
    });
    reveal.then_some(window)
}

pub(in crate::file_manager) fn time_range(interval: &Range<f64>, clock: Clock) -> String {
    format!(
        "{} to {}",
        display_value(clock.to_workspace(interval.start), "s"),
        display_value(clock.to_workspace(interval.end), "s"),
    )
}

pub(in crate::file_manager) fn origin_controls(
    ui: &mut Ui,
    spectra: &mut Spectra,
    view: &mut Range<f64>,
    clock: Clock,
) -> bool {
    let reveal = spectra.take_origin_reveal();
    let Some(window) = spectra.origin() else {
        return false;
    };
    let row = ui.horizontal_wrapped(|ui| {
        ui.colored_label(
            ui.visuals().hyperlink_color,
            format!(
                "{} peak window  {}",
                display_value(window.hz, "Hz"),
                time_range(&window.interval, clock),
            ),
        );
        ui.add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Back to spectrum"))
            .clicked()
    });
    if row.inner {
        spectra.finish_inspection(view);
        ui.ctx().request_repaint();
    } else if reveal {
        row.response.scroll_to_me(Some(egui::Align::Min));
    }
    row.inner
}

pub(in crate::file_manager) fn paint_origin(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    visible: &Range<f64>,
    spectra: &Spectra,
) {
    if let Some(window) = spectra.origin() {
        paint_window(ui, painter, rect, visible, &window.interval);
    }
}

pub(in crate::file_manager) fn paint_window(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    visible: &Range<f64>,
    interval: &Range<f64>,
) {
    let color = ui.visuals().hyperlink_color;
    plot::highlight(
        painter,
        rect,
        visible,
        interval.clone(),
        color.gamma_multiply(0.18),
    );
    for edge in [interval.start, interval.end] {
        if visible.start <= edge && edge <= visible.end {
            painter.vline(
                plot::x_at(rect, visible, edge),
                rect.y_range(),
                Stroke::new(1.1, color),
            );
        }
    }
}

const FFT_WINDOWS: [SpectrumWindow; 3] = [
    SpectrumWindow::Hann,
    SpectrumWindow::Rectangular,
    SpectrumWindow::BlackmanHarris,
];

pub(in crate::file_manager) fn choose_window(ui: &mut Ui, window: &mut SpectrumWindow) {
    ui.weak("Window");
    for candidate in FFT_WINDOWS {
        clip_ui::buttons::choice(ui, window, candidate, window_name(candidate));
    }
}

pub(in crate::file_manager) fn settings(
    ui: &mut Ui,
    region: &mut Region,
    window: &mut SpectrumWindow,
) {
    let regions = [
        (
            Region::Current,
            "Selection or view",
            "Use the selected time range, or the visible range when there is no selection",
        ),
        (Region::Visible, "Visible", "Use the visible time range"),
        (
            Region::Whole,
            "Whole lane",
            "Use the full available span of this lane",
        ),
    ];
    let compact = ui.available_width() < 820.0;
    ui.horizontal_wrapped(|ui| {
        let spacing = ui.spacing_mut();
        spacing.interact_size.y = 24.0;
        spacing.item_spacing.x = 3.0;
        ui.weak("FFT range");
        if compact {
            let selected = regions
                .iter()
                .find(|(candidate, _, _)| candidate == region)
                .map_or("Selection or view", |(_, label, _)| *label);
            egui::ComboBox::from_id_salt("fft-range")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for (candidate, label, help) in regions {
                        ui.selectable_value(region, candidate, label)
                            .on_hover_text(help);
                    }
                });
            ui.weak("Window");
            egui::ComboBox::from_id_salt("fft-window")
                .selected_text(window_name(*window))
                .show_ui(ui, |ui| {
                    for candidate in FFT_WINDOWS {
                        ui.selectable_value(window, candidate, window_name(candidate));
                    }
                });
            return;
        }
        for (candidate, label, help) in regions {
            if ui
                .add(
                    clip_ui::buttons::selection_button(
                        None,
                        label,
                        *region == candidate,
                        clip_ui::ui_appearance::palette_for_ui(ui),
                    )
                    .small()
                    .min_size(egui::Vec2::ZERO),
                )
                .on_hover_text(help)
                .clicked()
            {
                *region = candidate;
            }
        }
        ui.add_space(7.0);
        choose_window(ui, window);
    });
}

fn window_name(window: SpectrumWindow) -> &'static str {
    match window {
        SpectrumWindow::Hann => "Hann",
        SpectrumWindow::Rectangular => "Rectangular",
        SpectrumWindow::BlackmanHarris => "Blackman–Harris",
    }
}

fn amplitude_value(value: f32, db: bool) -> f32 {
    if db {
        20.0 * value.max(1e-9).log10()
    } else {
        value
    }
}

fn display_peaks(values: &[f32], stride: usize, db: bool) -> (Vec<f32>, Peak) {
    let mut bounds = Peak::default();
    let peaks = values
        .chunks(stride)
        .map(|chunk| {
            let peak = amplitude_value(chunk.iter().copied().fold(0.0, f32::max), db);
            bounds.add(&[peak]);
            peak
        })
        .collect();
    if bounds.min == bounds.max {
        let padding = (bounds.min.abs() * 0.02).max(if db { 1.0 } else { 1e-9 });
        bounds.min -= padding;
        bounds.max += padding;
    }
    (peaks, bounds)
}

pub(in crate::file_manager) fn amplitude_ticks(
    painter: &egui::Painter,
    rect: egui::Rect,
    bounds: Peak,
    unit: &str,
    ink: Color32,
) {
    let divisions = (rect.height() / 27.0).clamp(2.0, 6.0);
    let raw_step = f64::from(bounds.max - bounds.min) / f64::from(divisions);
    let order = 10.0_f64.powf(raw_step.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .find(|&n| n * order >= raw_step)
        .unwrap_or(10.0)
        * order;
    if !step.is_finite() || step <= 0.0 {
        return;
    }
    let mut level = (f64::from(bounds.min) / step).ceil() * step;
    for _ in 0..=6 {
        if level > f64::from(bounds.max) {
            break;
        }
        let y = plot::y_at(rect, bounds, level as f32);
        painter.hline(
            rect.x_range(),
            y,
            Stroke::new(1.0, ink.gamma_multiply(0.21)),
        );
        let label = if unit == "dB" && step >= 1.0 {
            format!("{level:.0} dB")
        } else {
            display_value(level, unit)
        };
        painter.text(
            pos2(rect.left() - 5.0, y),
            Align2::RIGHT_CENTER,
            label,
            FontId::monospace(10.0),
            ink,
        );
        level += step;
    }
}

pub(in crate::file_manager) fn paint_measurement(
    ui: &mut Ui,
    rect: Rect,
    response: &Response,
    span: &mut Range<f64>,
    display: &mut Display<'_>,
    shown: Option<ResultView<'_>>,
) -> Option<usize> {
    let Some(ResultView {
        input,
        output: Ok(Some(survey)),
        ..
    }) = shown
    else {
        ui.painter()
            .rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
        return None;
    };
    let channel = input.channel();
    *span = display.navigate(rect, response, survey, true);
    display.paint(ui, rect, survey, span, &channel.unit)
}

pub(in crate::file_manager) fn measurement_readout(
    ui: &mut Ui,
    ready: Option<ResultView<'_>>,
    cursor: Option<usize>,
    db: bool,
    clock: Clock,
    pending: &str,
) -> Option<PeakWindow> {
    ui.scope(|ui| {
        let spacing = ui.spacing_mut();
        spacing.interact_size.y = 20.0;
        spacing.item_spacing.y = 3.0;
        ui.set_min_height(48.0);
        match ready {
            Some(
                result @ ResultView {
                    output: Ok(Some(survey)),
                    ..
                },
            ) => {
                return spectrum_readout(ui, result, survey, cursor?, db, clock);
            }
            Some(ResultView {
                output: Ok(None), ..
            }) => {
                ui.weak("No contiguous finite samples in this interval");
            }
            Some(ResultView {
                output: Err(error), ..
            }) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            None => {
                ui.weak(pending);
            }
        }
        None
    })
    .inner
}

#[derive(Default)]
pub(in crate::file_manager) struct TraceSpectrum {
    spectra: Spectra,
    frequency: Option<Range<f64>>,
    marker: Option<f64>,
}

pub(in crate::file_manager) struct SpectrumRequest {
    pub input: Option<Input>,
    pub interval: Range<f64>,
    pub window: SpectrumWindow,
    pub db: bool,
    pub clock: Clock,
}

impl TraceSpectrum {
    pub fn toggle_button(ui: &mut Ui, fft: bool) -> bool {
        let (label, width) = if fft {
            ("Waveform", 72.0)
        } else {
            ("FFT", 38.0)
        };
        ui.add_sized([width, ui.spacing().interact_size.y], Button::new(label))
            .on_hover_text(if fft {
                "Show this trace in the time domain"
            } else {
                "Show the FFT of this trace over the selected or visible time range"
            })
            .clicked()
    }

    pub fn suspend(&mut self) {
        self.spectra.suspend();
    }
}

impl TraceSpectrum {
    pub fn paint(
        &mut self,
        ui: &mut Ui,
        heading: &mut Ui,
        rect: Rect,
        id: impl egui::AsIdSalt,
        color: Color32,
        request: SpectrumRequest,
    ) -> Option<Range<f64>> {
        let SpectrumRequest {
            input,
            interval,
            window,
            db,
            clock,
        } = request;
        self.spectra.update(ui.ctx(), input, Some(interval), window);
        let plot = Rect::from_min_max(rect.min, rect.max - vec2(0.0, 14.0));
        let response = ui.interact(plot, ui.make_persistent_id(id), Sense::click_and_drag());
        let ready = self.spectra.ready();
        let shown = ready.or_else(|| self.spectra.latest());
        let mut span = self.frequency.clone().unwrap_or(0.0..1.0);
        let mut display = Display {
            span: &mut self.frequency,
            marker: &mut self.marker,
            db,
            color: if ready.is_some() {
                color
            } else {
                color.gamma_multiply(0.48)
            },
        };
        let cursor = paint_measurement(ui, plot, &response, &mut span, &mut display, shown);
        clip_ui::ui_ext::loading_icon_slot(
            heading,
            heading.scope_id().with("fft"),
            ready.is_none(),
            "Computing spectrum…",
        );
        match ready {
            Some(
                result @ ResultView {
                    output: Ok(Some(survey)),
                    ..
                },
            ) => peak_window_readout(heading, result, survey, cursor?, db, clock),
            Some(ResultView {
                output: Err(error), ..
            }) => {
                heading.colored_label(heading.visuals().error_fg_color, error);
                None
            }
            Some(ResultView {
                output: Ok(None), ..
            }) => {
                heading.weak("No contiguous samples");
                None
            }
            None => None,
        }
    }
}

fn peak_window_readout(
    ui: &mut Ui,
    result: ResultView<'_>,
    survey: &SpectralSurvey,
    bin: usize,
    db: bool,
    clock: Clock,
) -> Option<Range<f64>> {
    let (peak, gain) = peak_reading(result, survey, bin, db)?;
    let channel = result.input.channel();
    let input = channel.time_at(result.rows.start)..channel.time_at(result.rows.end);
    let measured = time_range(&peak.interval, clock);
    let coverage = if survey.covered_samples < survey.requested_samples {
        " · partial coverage"
    } else {
        ""
    };
    let frequency = display_value(peak.hz, "Hz");
    let label = format!("{frequency} · {gain} · Peak window {measured}{coverage}");
    let response = ui.add(
        Label::new(&label)
            .truncate()
            .show_tooltip_when_elided(false),
    );
    if response.hovered() {
        response.on_hover_ui(|ui| {
            ui.label(label);
            ui.label(format!("FFT input {}", time_range(&input, clock)));
            ui.label(format!(
                "{} of {} samples across {} windows",
                survey.covered_samples, survey.requested_samples, survey.windows,
            ));
            if clock.scale() != 1.0 {
                ui.weak("Frequency uses the recording clock");
            }
        });
        Some(peak.interval)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_core::engineering::analysis::spectral_survey;

    #[test]
    fn invalid_spectrum_domains_cannot_navigate_or_paint() {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let (rect, response) = ui.allocate_exact_size(vec2(200.0, 100.0), Sense::click());
            let mut survey = spectral_survey(0..4, 48_000.0, SpectrumWindow::Rectangular, |_| {
                Ok::<_, ()>(vec![0.0, 1.0, 0.0, -1.0])
            })
            .unwrap()
            .unwrap();
            let mut span = None;
            let mut marker = None;
            let mut display = Display {
                span: &mut span,
                marker: &mut marker,
                db: false,
                color: Color32::WHITE,
            };
            let reversed = Range {
                start: 2.0,
                end: 1.0,
            };
            assert_eq!(display.paint(ui, rect, &survey, &reversed, "V"), None);
            let mut assert_unplottable = |survey: &SpectralSurvey| {
                assert_eq!(display.navigate(rect, &response, survey, true), 0.0..0.0);
                assert_eq!(display.paint(ui, rect, survey, &(0.0..1.0), "V"), None);
            };
            for invalid in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::MAX] {
                survey.spectrum.bin_hz = invalid;
                assert_unplottable(&survey);
            }
            survey.spectrum.bin_hz = 1.0;
            survey.spectrum.peak_amplitude.clear();
            assert_unplottable(&survey);
        });
        output.textures_delta.clear();
    }
}
