use super::{
    capture::{Band, Capture, Trace, trace_points},
    plot::{self, Projection, Smith},
};
use crate::{
    file_manager::{
        DocumentPosition, display_path,
        filesystem::Entry,
        preview_copy,
        shelf::preview::{Data, Ready},
        ui::{ListColumns, information_strip, preview_hovered},
    },
    ui_appearance::WorkbenchColors,
};
use egui::{Align2, FontId, Id, Painter, Pos2, Rect, Sense, Ui, pos2, vec2};
use little_clip_core::engineering::{
    touchstone::{Metadata, Parameter, TracePoint},
    waveforms::display_value,
};
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

pub(in crate::file_manager) struct Preview {
    metadata: Metadata,
    traces: Vec<(String, Vec<TracePoint>)>,
    band: Band,
    complete: bool,
}

impl Preview {
    pub(in crate::file_manager) fn measurement(&self) -> (&Metadata, Band, bool) {
        (&self.metadata, self.band, self.complete)
    }
}

pub(in crate::file_manager) fn load(path: &Path, cancel: &AtomicBool) -> Data {
    let mut data = Data::new(
        display_path(path),
        "RF measurements".into(),
        crate::icons::Icon::Crosshair,
    );
    let summary = match Capture::open(path, 512, cancel) {
        Ok((_, summary)) => summary,
        Err(error) => {
            data.detail = error;
            return data;
        }
    };
    let mut traces = vec![named_trace(&summary.metadata, &summary.points, [0, 0])];
    if summary.metadata.ports >= 2 {
        traces.push(named_trace(&summary.metadata, &summary.points, [1, 0]));
    }
    let band = plot::domain(&traces[0].1);
    data.detail = format!(
        "{} ports · {} – {}{}",
        summary.metadata.ports,
        display_value(band[0], "Hz"),
        display_value(band[1], "Hz"),
        if summary.complete { "" } else { " · prefix" },
    );
    data.payload = crate::file_manager::media::PreviewPayload::Touchstone(Arc::new(Preview {
        metadata: summary.metadata,
        traces,
        band,
        complete: summary.complete,
    }));
    data
}

fn named_trace(
    metadata: &Metadata,
    points: &[little_clip_core::engineering::touchstone::Point],
    [response, stimulus]: Trace,
) -> (String, Vec<TracePoint>) {
    (
        metadata
            .parameter_label(response, stimulus)
            .unwrap_or_default(),
        trace_points(points, [response, stimulus]),
    )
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
    let detail = ready.map_or("Reading RF measurements…", |ready| {
        ready.data.detail.as_str()
    });
    let rect = information_strip(ui, row, entry, detail, Some(columns), colors);
    let Some(preview) = ready.and_then(|ready| ready.data.touchstone()) else {
        return (None, false);
    };
    if rect.width() < 80.0 {
        return (None, false);
    }
    let painter = ui.painter_at(rect);
    let id = Id::unique(("touchstone-strip", &entry.path, entry.revision));
    let mut plots = preview.draw_strip(&painter, rect, colors).into_iter();
    let Some(magnitude) = plots.next() else {
        return (None, false);
    };
    let (_, engaged, selection) = preview_copy::strip_range(ui, magnitude, id, row_response);
    let pointer = ui
        .ctx()
        .pointer_hover_pos()
        .filter(|_| ui.rect_contains_pointer(rect));
    let frequency_at = |plot: Rect| {
        pointer
            .filter(|pos| plot.x_range().contains(pos.x))
            .map(|pos| plot::hz_at(plot, preview.band, pos.x))
    };
    let mut hovered = frequency_at(magnitude);
    for (index, plot_rect) in plots.enumerate() {
        let hit = ui.interact(
            plot_rect,
            id.with(("frequency-plot", index)),
            Sense::click(),
        );
        *row_response = row_response.union(hit);
        hovered = hovered.or_else(|| frequency_at(plot_rect));
    }
    if pointer.is_some()
        && !engaged
        && !ui.input(|input| input.pointer.any_down())
        && preview_hovered(ui, rect)
    {
        egui::Tooltip::always_open(
            ui.ctx().clone(),
            ui.layer_id(),
            id.with("sweep-preview"),
            egui::PopupAnchor::Pointer,
        )
        .show(|ui| preview.tooltip(ui, colors, hovered));
    }
    let band = if let Some((start, end)) = selection {
        [start, end].map(|fraction| plot::hz_at_fraction(preview.band, fraction))
    } else {
        let Some(hz) = hovered else {
            return (None, engaged);
        };
        let half = (preview.band[1] - preview.band[0]) * 0.12;
        plot::fit_band([hz - half, hz + half], preview.band)
    };
    (
        Some(DocumentPosition::TouchstoneBand {
            start_hz_bits: band[0].to_bits(),
            end_hz_bits: band[1].to_bits(),
            revision: entry.revision,
        }),
        engaged,
    )
}

impl Preview {
    fn magnitude(&self) -> Projection {
        if self.metadata.parameter == Parameter::S {
            Projection::Decibels
        } else {
            Projection::Magnitude
        }
    }

    fn draw_strip(&self, painter: &Painter, rect: Rect, colors: WorkbenchColors) -> Vec<Rect> {
        let (name, values) = &self.traces[0];
        let mut left = rect.left();
        let scattering = self.metadata.parameter == Parameter::S;
        if scattering && rect.width() >= 260.0 {
            let side = rect.height();
            let square = Rect::from_min_size(rect.min, vec2(side, side));
            let smith_plot = square
                .shrink2(vec2(2.0, 0.0))
                .with_min_y(square.top() + 14.0);
            let smith = Smith::fit(smith_plot);
            let paint = painter.with_clip_rect(square);
            paint.rect_filled(square, 2.0, colors.recessed);
            strip_label(
                &paint,
                pos2(square.center().x, square.top() + 1.0),
                "Z/Z₀",
                Align2::CENTER_TOP,
                colors,
            );
            smith.grid(&paint, colors.text_muted);
            smith.trace(&paint, values, colors.accent);
            left = square.right() + 6.0;
        }
        let projections = [self.magnitude(), Projection::Phase, Projection::Vswr];
        let available = rect.right() - left;
        let count = if available < 175.0 {
            1
        } else if scattering && available >= 240.0 {
            3
        } else {
            2
        };
        let width = available / count as f32;
        projections[..count]
            .iter()
            .enumerate()
            .map(|(index, &projection)| {
                let bounds = Rect::from_min_size(
                    pos2(left + index as f32 * width, rect.top()),
                    vec2(width - 4.0, rect.height()),
                );
                let paint = painter.with_clip_rect(bounds);
                paint.rect_filled(bounds, 2.0, colors.recessed);
                let plot_rect =
                    Rect::from_min_max(bounds.min + vec2(3.0, 16.0), bounds.max - vec2(3.0, 14.0));
                let caption = match projection {
                    Projection::Decibels => format!("{name} magnitude (dB)"),
                    Projection::Magnitude => format!(
                        "|{name}|{}",
                        match (self.metadata.normalized(), self.metadata.parameter) {
                            (false, Parameter::Z | Parameter::H) => " (Ω)",
                            (false, Parameter::Y | Parameter::G) => " (S)",
                            _ => "",
                        }
                    ),
                    Projection::Phase => "Phase (°)".into(),
                    Projection::Vswr => "VSWR".into(),
                    Projection::Smith => unreachable!(),
                };
                strip_label(
                    &paint,
                    bounds.center_top() + vec2(0.0, 1.0),
                    &caption,
                    Align2::CENTER_TOP,
                    colors,
                );
                if plot_rect.width() >= 125.0 {
                    plot::axes(&paint, plot_rect, self.band, colors.text_muted);
                } else {
                    strip_label(
                        &paint,
                        plot_rect.center_bottom(),
                        "Frequency (Hz)",
                        Align2::CENTER_TOP,
                        colors,
                    );
                }
                let [low, high] = plot::trace(
                    &paint,
                    plot_rect,
                    self.band,
                    values,
                    projection,
                    colors.accent,
                    false,
                );
                let limits = if projection == Projection::Vswr && high < 1.0 {
                    "Unavailable".into()
                } else {
                    format!("{low:.2} … {high:.2}")
                };
                strip_label(
                    &paint,
                    if plot_rect.width() >= 230.0 {
                        bounds.right_top() + vec2(-4.0, 1.0)
                    } else {
                        plot_rect.right_top()
                    },
                    &limits,
                    Align2::RIGHT_TOP,
                    colors,
                );
                plot_rect
            })
            .collect()
    }

    fn tooltip(&self, ui: &mut Ui, colors: WorkbenchColors, frequency: Option<f64>) {
        ui.set_width(384.0);
        ui.horizontal(|ui| {
            ui.strong(format!(
                "Touchstone {} · {} ports",
                self.metadata.version.label(),
                self.metadata.ports
            ));
            if !self.complete {
                ui.weak("Start of sweep");
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (index, (name, _)) in self.traces.iter().enumerate() {
                ui.colored_label([colors.accent, colors.warning][index], name);
            }
            if let Some(hz) = frequency {
                ui.monospace(display_value(hz, "Hz"));
            }
        });
        let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), 140.0), Sense::hover());
        let rect = Rect::from_min_max(outer.min + vec2(58.0, 4.0), outer.max - vec2(6.0, 18.0));
        let painter = ui.painter_at(outer);
        painter.rect_filled(rect, 2.0, colors.recessed);
        plot::axes(&painter, rect, self.band, colors.text_muted);
        for (index, (_, points)) in self.traces.iter().enumerate() {
            let lane = crate::file_manager::scope_view::plot::lane(rect, index, self.traces.len());
            plot::trace(
                &painter,
                lane.shrink2(vec2(0.0, 2.0)),
                self.band,
                points,
                self.magnitude(),
                [colors.accent, colors.warning][index],
                true,
            );
        }
        if let Some(reference) = super::marker_value(&self.metadata, [0, 0]) {
            ui.weak(format!("Smith chart normalized to {reference} Ω"));
        }
        if let Some(hz) = frequency {
            plot::marker(&painter, rect, self.band, hz, "", colors.focus);
        }
        ui.weak("Drag on magnitude to select a band · Double-click to inspect");
    }
}

fn strip_label(painter: &Painter, at: Pos2, label: &str, align: Align2, colors: WorkbenchColors) {
    painter.text(
        at,
        align,
        label,
        FontId::proportional(10.0),
        colors.text_secondary,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entire_preview_strip_shows_the_popout_while_moving_between_plots() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("fixture.s1p");
        std::fs::write(&path, "# MHz S RI R 50\n100 0.1 0.1\n200 0.2 -0.1\n").unwrap();
        let cancel = AtomicBool::new(false);
        let directory =
            crate::file_manager::filesystem::read_directory(folder.path(), &cancel).unwrap();
        let entry = &directory.entries[0];
        let ready = Ready {
            data: load(&path, &cancel),
            texture: None,
            spectrum_texture: None,
            hash_textures: [None, None],
        };
        assert!(ready.data.touchstone().is_some(), "{}", ready.data.detail);
        let ctx = egui::Context::default();
        let colors =
            WorkbenchColors::from_palette(&little_clip_core::palette::AppPalette::default());
        let row = Rect::from_min_size(pos2(10.0, 20.0), vec2(980.0, 108.0));
        let frame = |time, events| {
            clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    time: Some(time),
                    events,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 500.0))),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        let mut response = ui.interact(row, Id::unique("file row"), Sense::click());
                        show(
                            ui,
                            row,
                            entry,
                            ListColumns::new(row),
                            colors,
                            Some(&ready),
                            &mut response,
                        );
                    });
                },
            )
        };

        let shows_sweep = |output: &egui::FullOutput| {
            output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text().starts_with("Touchstone "))
            })
        };
        frame(0.0, vec![]);
        let hovered = [
            ("Smith", pos2(46.0, 85.0)),
            ("magnitude", pos2(235.0, 88.0)),
            ("panel gap", pos2(385.0, 88.0)),
            ("phase heading", pos2(535.0, 56.0)),
            ("VSWR axis", pos2(835.0, 114.0)),
        ];
        for (index, (panel, pos)) in hovered.into_iter().enumerate() {
            let time = 1.0 + index as f64 / 30.0;
            frame(time, vec![egui::Event::PointerMoved(pos)]);
            assert!(
                shows_sweep(&frame(time + 1.0 / 60.0, vec![])),
                "hovering {panel} should show the sweep pop-out without a pause"
            );
        }
        assert!(!shows_sweep(&frame(
            2.0,
            vec![egui::Event::PointerMoved(pos2(835.0, 180.0))]
        )));
    }
}
