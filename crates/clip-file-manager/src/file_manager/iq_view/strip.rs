//! Bounded spectrogram and range selection in a file-list strip.
use super::{plot, spectrum, waterfall};
use crate::{
    file_manager::{
        DocumentPosition, display_path,
        filesystem::Entry,
        preview_copy,
        shelf::preview::{Data, Ready},
        ui::{ListColumns, information_strip},
    },
    ui_appearance::WorkbenchColors,
};
use egui::{Align2, Color32, FontId, Id, Painter, Rect, Stroke, Ui, pos2, vec2};
use little_clip_core::engineering::{
    iq::Recording,
    waveforms::{display_axis_value, display_value},
};
use std::{
    ops::Range,
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

pub(in crate::file_manager) struct Preview {
    pub samples: Range<u64>,
    pub rate: Option<f64>,
    pub center_hz: Option<f64>,
    pub retuned: bool,
    sampled: bool,
    time: Option<Range<f64>>,
}

pub(in crate::file_manager) fn load(path: &Path, cancel: &AtomicBool) -> Data {
    let mut data = Data::new(
        display_path(path),
        "I/Q recording".into(),
        crate::icons::Icon::Waves,
    );
    let result = Recording::open_preview(path, cancel).and_then(|recording| {
        recording.checked(cancel, |capture| {
            let metadata = capture.metadata();
            let samples = 0..capture.sample_count();
            let center = spectrum::shared_center(capture, &samples);
            let frame = if samples.end >= 2 {
                let fft = (samples.end.min(512) as usize).next_power_of_two();
                Some(capture.waterfall(samples.clone(), fft, 192, cancel)?)
            } else {
                None
            };
            let preview = Preview {
                samples,
                rate: metadata.sample_rate_hz,
                center_hz: center.unwrap_or_default(),
                retuned: center.is_err(),
                sampled: frame.as_ref().is_some_and(|frame| frame.sampled),
                time: frame.as_ref().map(waterfall::window_edges),
            };
            Ok((
                preview,
                metadata.encoding.name(),
                frame.as_ref().map(waterfall::strip_pixels),
            ))
        })
    });
    match result {
        Ok((capture, encoding, image)) => {
            let duration = plot::sample_label(capture.samples.end, capture.rate);
            let coverage = if capture.sampled { " · sampled" } else { "" };
            let tuning = if capture.retuned { " · retuned" } else { "" };
            let hint = if little_clip_core::engineering::iq::is_sigmf_path(path) {
                ""
            } else {
                "Assumed "
            };
            data.detail = format!("{hint}{encoding} · {duration}{coverage}{tuning}");
            data.image = image;
            data.payload = crate::file_manager::media::PreviewPayload::Iq(Arc::new(capture));
        }
        Err(error) => data.detail = error,
    }
    data
}

impl Preview {
    fn frequency(&self, fraction: f64) -> String {
        let Some(rate) = self.rate else {
            return format!("{:+.2} cyc/sample", fraction - 0.5);
        };
        let center = self.center_hz.unwrap_or(0.0);
        display_axis_value((fraction - 0.5).mul_add(rate, center), rate / 512.0, "Hz")
    }

    fn paint(
        &self,
        painter: &Painter,
        outer: Rect,
        texture: &egui::TextureHandle,
        colors: WorkbenchColors,
    ) -> Rect {
        let rect = Rect::from_min_max(outer.min + vec2(91.0, 4.0), outer.max - vec2(0.0, 4.0));
        painter.rect_filled(rect, 2.0, colors.recessed);
        if let Some(time) = &self.time {
            let x = |offset: f64| {
                rect.left() + (offset / self.samples.end as f64) as f32 * rect.width()
            };
            let image = Rect::from_min_max(
                pos2(x(time.start), rect.top()),
                pos2(x(time.end), rect.bottom()),
            );
            painter.with_clip_rect(rect).image(
                texture.id(),
                image,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        for fraction in [1.0, 0.5, 0.0] {
            let y = egui::lerp(rect.y_range(), 1.0 - fraction as f32);
            painter.text(
                pos2(rect.left() - 6.0, y),
                Align2::RIGHT_CENTER,
                self.frequency(fraction),
                FontId::monospace(9.0),
                colors.text_primary,
            );
            painter.line_segment(
                [pos2(rect.left() - 3.0, y), pos2(rect.left() + 3.0, y)],
                Stroke::new(1.0, colors.text_muted),
            );
        }
        rect
    }
}

pub(in crate::file_manager) fn show(
    ui: &mut Ui,
    row: Rect,
    entry: &Entry,
    columns: ListColumns,
    colors: WorkbenchColors,
    ready: Option<&Ready>,
    row_response: &mut egui::Response,
) -> (Option<DocumentPosition>, bool) {
    let detail = ready.map_or("Reading I/Q recording…", |ready| {
        ready.data.detail.as_str()
    });
    let outer = information_strip(ui, row, entry, detail, Some(columns), colors);
    let Some(capture) = ready.and_then(|ready| ready.data.iq()) else {
        return (None, false);
    };
    let Some(texture) = ready
        .and_then(|ready| ready.texture.as_ref())
        .filter(|_| outer.width() > 96.0)
    else {
        return (None, false);
    };
    let rect = capture.paint(&ui.painter_at(outer), outer, texture, colors);
    let span = &capture.samples;
    let id = Id::unique(("iq-strip", &entry.path, entry.revision));
    let (response, engaged, selection) = preview_copy::strip_range(ui, rect, id, row_response);
    let pointer = response.hover_pos();
    let hovered = pointer.map(|position| plot::sample_at(rect, span, position.x));
    if !response.dragged() {
        response.on_hover_ui(|ui| {
            if let Some(rate) = capture.rate {
                ui.strong(display_value(rate, "Sa/s"));
            }
            if let Some(center) = capture.center_hz {
                ui.label(format!("RF center {}", display_value(center, "Hz")));
            } else if capture.rate.is_some() {
                ui.label(if capture.retuned {
                    "Frequency relative to each tuning center"
                } else {
                    "Frequency relative to tuning center"
                });
            }
            if let Some((position, sample)) = pointer.zip(hovered) {
                let fraction = f64::from((rect.bottom() - position.y) / rect.height());
                ui.monospace(format!(
                    "{} · {}",
                    plot::sample_label(sample, capture.rate),
                    capture.frequency(fraction)
                ));
            }
            if capture.sampled {
                ui.weak("Sampled FFT windows across the recording");
            }
            ui.weak("Drag to select · Double-click to view");
        });
    }
    let position = selection
        .map(|(first, end)| plot::sample_fraction(span, first)..plot::sample_fraction(span, end))
        .or_else(|| {
            hovered.map(|center| {
                let half = ((span.end - span.start) / 20).max(1);
                center.saturating_sub(half).max(span.start)
                    ..center.saturating_add(half).min(span.end)
            })
        })
        .filter(|range| range.start < range.end)
        .map(|range| DocumentPosition::IqSamples {
            first: range.start,
            end: range.end,
            revision: entry.revision,
            pair_revision: entry.sigmf_pair_revision(),
        });
    (position, engaged)
}
