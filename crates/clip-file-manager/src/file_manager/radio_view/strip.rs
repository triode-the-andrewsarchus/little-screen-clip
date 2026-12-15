use super::frequency::View;
use crate::{
    file_manager::{
        DocumentPosition, display_path,
        filesystem::Entry,
        shelf::preview::{Data, Ready},
        ui::{ListColumns, information_strip},
    },
    ui_appearance::WorkbenchColors,
};
use egui::{Id, Rect, Sense, Ui, vec2};
use little_clip_core::engineering::radio::{self, Summary};
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

pub(in crate::file_manager) struct Preview {
    plan: Summary,
    map: View,
}

pub(in crate::file_manager) fn load(path: &Path, cancel: &AtomicBool) -> Data {
    let mut data = Data::new(
        display_path(path),
        "Radio programming".into(),
        crate::icons::Icon::Waves,
    );
    match radio::preview(path, cancel) {
        Ok(plan) => {
            let model = plan.model.as_deref().unwrap_or(plan.format.title());
            data.detail = if plan.count > 0 {
                format!("{model} · {} channels", plan.count)
            } else {
                format!("{model} · {} clone records", plan.records)
            };
            let mut map = View::default();
            map.set_ticks(
                plan.channels
                    .iter()
                    .enumerate()
                    .map(|(index, channel)| (index, channel.receive_hz, channel.transmit_hz)),
            );
            data.payload =
                crate::file_manager::media::PreviewPayload::Radio(Arc::new(Preview { plan, map }));
        }
        Err(error) => data.detail = error,
    }
    data
}

pub(in crate::file_manager) fn show(
    ui: &mut Ui,
    row: Rect,
    entry: &Entry,
    columns: ListColumns,
    colors: WorkbenchColors,
    ready: Option<&Ready>,
    response: &mut egui::Response,
) -> (Option<DocumentPosition>, bool) {
    let detail = ready.map_or("Reading radio memories…", |ready| {
        ready.data.detail.as_str()
    });
    let rect = information_strip(ui, row, entry, detail, Some(columns), colors);
    let Some(preview) = ready.and_then(|ready| ready.data.radio()) else {
        return (None, false);
    };
    let plan = &preview.plan;
    let painter = ui.painter_at(rect);
    let ordinal = if plan.channels.is_empty() {
        painter.rect_filled(rect, 2.0, colors.recessed);
        if let Some([start, end]) = plan.address_span {
            painter.text(
                rect.left_center() + vec2(6.0, 0.0),
                egui::Align2::LEFT_CENTER,
                format!("0x{start:X} – 0x{end:X}"),
                egui::FontId::monospace(11.0),
                colors.text_primary,
            );
        }
        None
    } else {
        let plot = View::plot_rect(rect);
        let hit = ui.interact(
            plot,
            Id::unique(("radio-strip", &entry.path, entry.revision)),
            Sense::click(),
        );
        *response = response.union(hit.clone());
        preview.map.paint(painter.clone(), plot, None, colors);
        let ordinal = preview.map.probe(
            painter.with_clip_rect(plot),
            plot,
            &hit,
            None,
            colors,
            |index| {
                let channel = &plan.channels[index];
                format!("{} {} · {}", channel.number, channel.name, channel.mode)
            },
        );
        let frequencies = ordinal.map(|index| {
            let channel = &plan.channels[index];
            (channel.receive_hz, channel.transmit_hz)
        });
        if let Some((rx, tx)) = frequencies {
            preview
                .map
                .paint_selected(&painter.with_clip_rect(plot), plot, rx, tx, colors.focus);
        }
        ordinal
    };
    (
        ordinal.map(|ordinal| DocumentPosition::RadioChannel {
            ordinal,
            revision: entry.revision,
        }),
        false,
    )
}
