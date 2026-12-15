//! Shared power, spectrum, and sample-coordinate drawing for I/Q views.
use super::spectrum::strongest_bin;
use crate::file_manager::engineering_plot::{self, Labels};
use egui::{Align2, Color32, FontId, Painter, Rect, Stroke, pos2};
use little_clip_core::engineering::{
    iq::{DBFS_FLOOR, PowerOverview, Spectrum},
    waveforms::{display_axis_value, display_value},
};
use std::ops::Range;

const FONT: FontId = FontId::monospace(10.0);

pub(super) const SIGNAL: Color32 = Color32::from_rgb(113, 218, 230);

pub(super) fn sample_at(rect: Rect, span: &Range<u64>, x: f32) -> u64 {
    sample_fraction(span, x_fraction(rect, x))
}

pub(super) fn x_fraction(rect: Rect, x: f32) -> f32 {
    ((x - rect.left()) / rect.width().max(f32::EPSILON)).clamp(0.0, 1.0)
}

pub(super) fn sample_fraction(span: &Range<u64>, fraction: f32) -> u64 {
    let width = span.end.saturating_sub(span.start);
    let offset = (f64::from(fraction.clamp(0.0, 1.0)) * width as f64).round() as u64;
    span.start + offset.min(width)
}

pub(super) fn x_at(rect: Rect, span: &Range<u64>, sample: u64) -> f32 {
    let width = span.end.saturating_sub(span.start);
    let fraction = sample.saturating_sub(span.start).min(width) as f64 / width.max(1) as f64;
    egui::lerp(rect.x_range(), fraction as f32)
}

pub(super) fn sample_label(sample: u64, rate: Option<f64>) -> String {
    rate.filter(|rate| rate.is_finite() && *rate > 0.0)
        .map_or_else(
            || format!("{sample} samples"),
            |rate| display_value(sample as f64 / rate, "s"),
        )
}

pub(super) fn density_offset(frame: &Spectrum) -> Option<f32> {
    frame
        .noise_bandwidth_hz
        .filter(|bandwidth| bandwidth.is_finite() && *bandwidth > 0.0)
        .map(|bandwidth| (-10.0 * bandwidth.log10()) as f32)
}

pub(super) fn power_scale(overview: &PowerOverview) -> Range<f32> {
    let peak = overview
        .bins
        .iter()
        .filter_map(|bin| bin.peak_dbfs)
        .fold(-100.0_f32, f32::max);
    let low = overview
        .bins
        .iter()
        .filter_map(|bin| bin.mean_dbfs)
        .fold(peak, f32::min);
    let high = peak + 3.0;
    low.min(high - 18.0).max(high - 95.0)..high
}

fn y_at(rect: Rect, power: &Range<f32>, dbfs: f32) -> f32 {
    let fraction = ((dbfs - power.start) / (power.end - power.start)).clamp(0.0, 1.0);
    egui::lerp(rect.y_range(), 1.0 - fraction)
}

pub(super) fn draw_activity(
    painter: &Painter,
    rect: Rect,
    span: &Range<u64>,
    overview: &PowerOverview,
    scale: &Range<f32>,
    threshold: Option<f32>,
) {
    let signal = clip_ui::ui_ext::trace_ink(
        painter.ctx().global_style().visuals.extreme_bg_color,
        SIGNAL,
    );
    let paint = painter.with_clip_rect(rect);
    let bins = overview
        .bins
        .iter()
        .filter(|bin| bin.samples.end > span.start && bin.samples.start < span.end);
    engineering_plot::runs(
        bins,
        |bin| {
            let sample = bin.samples.start + (bin.samples.end - bin.samples.start) / 2;
            let x = x_at(rect, span, sample);
            if let (Some(minimum), Some(peak)) = (bin.minimum_dbfs, bin.peak_dbfs) {
                let alpha = if bin.exact() { 0.42 } else { 0.25 };
                paint.line_segment(
                    [
                        pos2(x, y_at(rect, scale, minimum)),
                        pos2(x, y_at(rect, scale, peak)),
                    ],
                    Stroke::new(1.0, signal.gamma_multiply(alpha)),
                );
            }
            bin.mean_dbfs.map(|value| pos2(x, y_at(rect, scale, value)))
        },
        |_, _| false,
        |run| engineering_plot::paint_run(&paint, run, Stroke::new(1.0, signal), 0.0),
    );
    if let Some(level) = threshold.filter(|level| scale.contains(level)) {
        paint.hline(
            rect.x_range(),
            y_at(rect, scale, level),
            Stroke::new(0.75, Color32::from_rgb(237, 153, 82)),
        );
    }
}

pub(super) fn selection(
    painter: &Painter,
    rect: Rect,
    span: &Range<u64>,
    range: &Range<u64>,
    color: Color32,
) {
    if range.end <= span.start || range.start >= span.end {
        return;
    }
    let left = x_at(rect, span, range.start);
    let right = x_at(rect, span, range.end)
        .max(left + 1.0)
        .min(rect.right());
    let overlay = Rect::from_min_max(pos2(left, rect.top()), pos2(right, rect.bottom()));
    painter.rect_filled(overlay, 0.0, color.gamma_multiply(0.18));
    for x in [left, right] {
        painter.vline(x, rect.y_range(), Stroke::new(1.0, color));
    }
}

pub(super) fn time_ticks(
    painter: &Painter,
    rect: Rect,
    span: &Range<u64>,
    rate: Option<f64>,
    color: Color32,
) {
    let marks = engineering_plot::fractions(2).map(|fraction| {
        let at = sample_fraction(span, fraction);
        (
            egui::lerp(rect.x_range(), fraction),
            fraction,
            sample_label(at, rate),
        )
    });
    engineering_plot::x_ticks(
        painter,
        rect.bottom(),
        Labels::mono(color, 2.0),
        std::iter::empty(),
        Stroke::NONE,
        marks,
    );
}

pub(super) fn spectrum(
    painter: &Painter,
    rect: Rect,
    frame: &Spectrum,
    frequency_cursor: Option<f32>,
    crossed: Option<usize>,
    ink: Color32,
    density: bool,
) {
    let signal = clip_ui::ui_ext::trace_ink(
        painter.ctx().global_style().visuals.extreme_bg_color,
        SIGNAL,
    );
    let offset = density.then(|| density_offset(frame)).flatten();
    let shift = offset.unwrap_or(0.0);
    let unit = if offset.is_some() { "dBFS/Hz" } else { "dBFS" };
    let finite = frame
        .bins_dbfs
        .iter()
        .copied()
        .filter(|value| value.is_finite());
    let peak = finite.clone().fold(DBFS_FLOOR, f32::max) + shift;
    let scale = (peak - 85.0)..(peak + 4.0);
    for fraction in engineering_plot::fractions(4) {
        let y = egui::lerp(rect.y_range(), fraction);
        painter.hline(
            rect.x_range(),
            y,
            Stroke::new(0.5, ink.gamma_multiply(0.22)),
        );
    }
    let paint = painter.with_clip_rect(rect);
    let bins = &frame.bins_dbfs;
    let columns = column_count(rect, bins.len());
    engineering_plot::runs(
        0..columns,
        |&column| {
            let bin = column_peak(bins, columns, column)?;
            let x = egui::lerp(rect.x_range(), bin_fraction(column, columns));
            Some(pos2(x, y_at(rect, &scale, bins[bin] + shift)))
        },
        |_, _| false,
        |run| engineering_plot::paint_run(&paint, run, Stroke::new(1.25, signal), 0.0),
    );
    if let Some(cursor) = frequency_cursor {
        paint.vline(
            egui::lerp(
                rect.x_range(),
                plotted_bin_fraction(rect, bin_at_fraction(cursor, bins.len()), bins.len()),
            ),
            rect.y_range(),
            Stroke::new(1.0, Color32::GOLD),
        );
    }
    if let Some(bin) = crossed
        && let Some(&amplitude) = bins.get(bin).filter(|amplitude| amplitude.is_finite())
    {
        let x = egui::lerp(rect.x_range(), plotted_bin_fraction(rect, bin, bins.len()));
        let level = amplitude + shift;
        crate::file_manager::scope_view::hover::paint_trace_readout(
            &paint,
            rect,
            x,
            Some(y_at(rect, &scale, level)),
            Some(format!(
                "{} · {level:.1} {unit}",
                frequency_label(frame, bin, true)
            )),
            signal,
        );
    }
    frequency_ticks(painter, rect, frame, true, ink);
    painter.text(
        rect.left_top() + egui::vec2(3.0, 3.0),
        Align2::LEFT_TOP,
        format!("{:.0} {unit}", scale.end),
        FONT,
        ink,
    );
}

fn column_count(rect: Rect, bins: usize) -> usize {
    bins.min(rect.width().floor().max(1.0) as usize)
}

fn column_peak(bins: &[f32], columns: usize, column: usize) -> Option<usize> {
    let first = column * bins.len() / columns;
    let end = (column + 1) * bins.len() / columns;
    strongest_bin(bins, first..end)
}

pub(super) fn bin_at_fraction(fraction: f32, bins: usize) -> usize {
    ((fraction * bins as f32) as usize).min(bins.saturating_sub(1))
}

pub(super) fn bin_fraction(bin: usize, bins: usize) -> f32 {
    (bin as f32 + 0.5) / bins.max(1) as f32
}

pub(super) fn displayed_bin(rect: Rect, bins: &[f32], fraction: f32) -> Option<usize> {
    let columns = column_count(rect, bins.len());
    if columns == 0 {
        return None;
    }
    column_peak(bins, columns, bin_at_fraction(fraction, columns))
}

pub(super) fn plotted_bin_fraction(rect: Rect, bin: usize, count: usize) -> f32 {
    let columns = column_count(rect, count);
    if columns == 0 {
        return 0.0;
    }
    // Locate the displayed column that owns this FFT bin.
    let column = ((bin + 1) * columns - 1) / count;
    bin_fraction(column, columns)
}

pub(super) fn frequency_ticks(
    painter: &Painter,
    rect: Rect,
    frame: &Spectrum,
    absolute: bool,
    ink: Color32,
) {
    let divisions = if rect.width() >= 255.0 { 2 } else { 1 };
    let marks = engineering_plot::fractions(divisions).map(|fraction| {
        let bin = bin_at_fraction(fraction, frame.bins_dbfs.len());
        (
            egui::lerp(rect.x_range(), fraction),
            fraction,
            frequency_label(frame, bin, absolute),
        )
    });
    engineering_plot::x_ticks(
        painter,
        rect.bottom(),
        Labels::mono(ink, 2.0),
        std::iter::empty(),
        Stroke::NONE,
        marks,
    );
}

pub(super) fn frequency_axis(spectrum: &Spectrum, absolute: bool) -> &'static str {
    match (
        spectrum
            .sample_rate_hz
            .filter(|rate| rate.is_finite() && *rate > 0.0),
        spectrum.frequency_hz_at(0),
    ) {
        (Some(_), Some(_)) if absolute => "RF frequency",
        (Some(_), _) => "Baseband offset",
        (None, _) => "Normalized baseband",
    }
}

pub(super) fn frequency_label(spectrum: &Spectrum, bin: usize, absolute: bool) -> String {
    let size = spectrum.bins_dbfs.len().max(1) as f64;
    let hz = absolute
        .then(|| spectrum.frequency_hz_at(bin))
        .flatten()
        .or_else(|| spectrum.relative_hz_at(bin));
    match (hz, spectrum.sample_rate_hz) {
        (Some(hz), Some(rate)) if hz.is_finite() && rate.is_finite() && rate > 0.0 => {
            display_axis_value(hz, rate / size, "Hz")
        }
        _ => {
            let normalized = bin as f64 / size - 0.5;
            format!("{normalized:+.5} cy/smp")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_selects_the_peak_rendered_in_each_decimated_column() {
        let bins = [-12.0, -6.0, -90.0, -72.0, -40.0, -28.0, -34.0];
        let rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(3.0, 40.0));
        for bin in 0..bins.len() {
            let expected = if bin < 2 {
                1
            } else if bin < 4 {
                3
            } else {
                5
            };
            assert_eq!(
                displayed_bin(rect, &bins, plotted_bin_fraction(rect, bin, bins.len())),
                Some(expected)
            );
        }
        assert_eq!(displayed_bin(rect, &bins, 1.0), Some(5));
    }

    #[test]
    fn absolute_labels_distinguish_adjacent_bins_at_a_large_center_frequency() {
        let frame = Spectrum {
            samples: 0..512,
            sample_rate_hz: Some(32_768.0),
            center_hz: Some(915_000_000.0),
            crosses_tuning: false,
            finite_samples: 512,
            noise_bandwidth_hz: None,
            bins_dbfs: vec![0.0; 512],
        };
        assert_eq!(frequency_label(&frame, 320, true), "915.0041 MHz");
        assert_ne!(
            frequency_label(&frame, 320, true),
            frequency_label(&frame, 321, true)
        );
        assert_eq!(frequency_label(&frame, 320, false), "4.096 kHz");
    }

    #[test]
    fn degenerate_geometry_and_invalid_frequency_metadata_keep_labels_finite() {
        let rect = Rect::from_min_max(pos2(10.0, 0.0), pos2(10.0, 30.0));
        assert_eq!(sample_at(rect, &(4..4), 10.0), 4);
        assert_eq!(sample_at(rect, &(4..8), 10.0), 4);
        assert_eq!(sample_fraction(&(u64::MAX - 652..u64::MAX), 1.0), u64::MAX);
        let mut frame = Spectrum {
            samples: 0..512,
            sample_rate_hz: Some(0.0),
            center_hz: Some(915_000_000.0),
            crosses_tuning: false,
            finite_samples: 512,
            noise_bandwidth_hz: None,
            bins_dbfs: vec![0.0; 512],
        };
        for invalid in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            frame.sample_rate_hz = Some(invalid);
            frame.noise_bandwidth_hz = Some(invalid);
            assert_eq!(sample_label(1, Some(invalid)), "1 samples");
            assert_eq!(density_offset(&frame), None);
            assert_eq!(frequency_axis(&frame, true), "Normalized baseband");
            assert_eq!(frequency_label(&frame, 256, true), "+0.00000 cy/smp");
        }
    }
}
