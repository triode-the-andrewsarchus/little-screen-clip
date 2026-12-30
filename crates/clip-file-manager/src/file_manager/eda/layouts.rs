//! The project overview remains usable while KiCad imports the chosen PCB.
//! A completed selection gets fresh layer, source, zoom and raster state.
use super::{
    AsyncSlot, BackgroundJobs, Document, FileSource, KeyedJob, ViewerState, index_source_lines,
    source_text_for,
};
use crate::file_manager::read_job::{self, QUERY_REPAINT};
use egui::{ComboBox, Ui};
use little_clip_core::eda::EasyEdaLayout;
use std::{ops::Range, sync::Arc, time::Duration};

type Imported = (Document, Vec<Range<usize>>);

pub(super) struct Selector {
    overview: Arc<Document>,
    current: Option<usize>,
    pending: KeyedJob<usize, Imported>,
    error: Option<String>,
}

impl Selector {
    pub(super) fn new(doc: &Arc<Document>) -> Option<Self> {
        let Document::Drawing(sheet) = doc.as_ref() else {
            return None;
        };
        (!sheet.layouts.is_empty()).then(|| Self {
            overview: Arc::clone(doc),
            current: None,
            pending: None,
            error: None,
        })
    }

    pub(super) fn ui(
        &mut self,
        ui: &mut Ui,
        source: &FileSource,
    ) -> Option<(Arc<Document>, ViewerState)> {
        let Document::Drawing(sheet) = self.overview.as_ref() else {
            return None;
        };
        let pending = self.pending.as_ref().map(|slot| slot.key);
        let selected = pending.or(self.current);
        let choice = ui
            .horizontal_wrapped(|ui| {
                let mut choice = selected;
                picker(ui, &sheet.layouts, &mut choice);
                if pending.is_some() {
                    ui.spinner();
                    if ui.button("Cancel import").clicked() {
                        choice = self.current;
                    }
                }
                if choice.is_some() && ui.button("Overview").clicked() {
                    choice = None;
                }
                choice
            })
            .inner;
        if selected != choice {
            self.pending = None;
            self.error = None;
            if choice != self.current {
                let Some(index) = choice else {
                    self.current = None;
                    return Some((Arc::clone(&self.overview), ViewerState::new(Vec::new())));
                };
                let layout = sheet.layouts[index].clone();
                self.pending = Some(import(ui.ctx(), index, layout, source.clone()));
            }
        }
        self.poll(ui)
    }

    fn poll(&mut self, ui: &mut Ui) -> Option<(Arc<Document>, ViewerState)> {
        if let Some((index, result)) = read_job::keyed_poll(&mut self.pending) {
            match result {
                Ok((board, lines)) => {
                    self.current = Some(index);
                    return Some((Arc::new(board), ViewerState::new(lines)));
                }
                Err(error) => self.error = Some(format!("Layout {} · {error}", index + 1)),
            }
        }
        if self.pending.is_some() {
            ui.ctx().request_repaint_after(QUERY_REPAINT);
        }
        if let Some(error) = &self.error {
            ui.add(egui::Label::new(error).truncate())
                .on_hover_text(error);
        }
        None
    }
}

fn picker(ui: &mut Ui, layouts: &[EasyEdaLayout], selected: &mut Option<usize>) {
    let title = |index: usize| format!("{} · {}", index + 1, layouts[index].name);
    ComboBox::from_label("EasyEDA Pro layout")
        .selected_text(
            selected
                .map(title)
                .unwrap_or_else(|| format!("{} layouts · Choose a PCB", layouts.len())),
        )
        .width(ui.available_width().clamp(80., 280.))
        .truncate()
        .show_ui(ui, |ui| {
            ui.selectable_value(selected, None, "Overview");
            for index in 0..layouts.len() {
                ui.selectable_value(selected, Some(index), title(index));
            }
        });
}

fn import(
    ctx: &egui::Context,
    index: usize,
    layout: EasyEdaLayout,
    source: FileSource,
) -> AsyncSlot<usize, Result<Imported, String>> {
    AsyncSlot::new(
        index,
        read_job::start(
            BackgroundJobs::global(),
            ctx,
            Duration::from_secs(30),
            move |cancel| {
                let board = layout.load(&source, cancel)?;
                let lines = index_source_lines(source_text_for(&board));
                Ok((board, lines))
            },
        ),
    )
}
