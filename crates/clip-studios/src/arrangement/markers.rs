//! Label edits are staged until confirmed so changing a lane and its
//! selection is a single undo step, even when a new label track is needed.
use super::{
    Studio,
    surface::{Axis, Ink, timecode},
};
use clip_timeline::{Label, LabelLane, MAX_TIME, Project};
use egui::{ComboBox, DragValue, Key, RichText, Ui};
use std::collections::HashSet;

pub(super) struct Draft {
    index: Option<usize>,
    original: Option<Label>,
    label: Label,
    range: bool,
    lane: Option<LabelLane>,
    new_lane: String,
    lanes: Vec<(LabelLane, String)>,
    focus: bool,
    hits: Vec<usize>,
}

enum Action {
    Apply,
    Remove,
    Cancel,
}

impl Draft {
    fn new(p: &Project, start: f64, end: f64, hits: Vec<usize>) -> Self {
        let mut lanes: Vec<_> = p
            .label_tracks
            .iter()
            .enumerate()
            .map(|(i, t)| (LabelLane::Track(t.id), format!("{}   {}", i + 1, t.name)))
            .collect();
        let mut named = HashSet::new();
        for label in &p.labels {
            if let LabelLane::Named(name) = &label.lane
                && named.insert(name)
            {
                lanes.push((label.lane.clone(), name.clone()));
            }
        }
        let index = hits.first().copied();
        let original = index.map(|i| p.labels[i].clone());
        let lane = original
            .as_ref()
            .map(|l| l.lane.clone())
            .or_else(|| lanes.first().map(|l| l.0.clone()));
        let label = original.clone().unwrap_or_else(|| Label {
            start,
            end,
            title: String::new(),
            band: [None; 2],
            lane: "Labels".into(),
        });
        Self {
            index,
            original,
            range: label.end > label.start,
            label,
            lane,
            new_lane: "Labels".into(),
            lanes,
            focus: true,
            hits,
        }
    }

    fn commit(mut self, p: &mut Project, remove: bool) -> Result<(), String> {
        if let Some(i) = self.index {
            if p.labels.get(i) != self.original.as_ref() {
                return Err("This label changed while editing. Select it again.".into());
            }
            if remove {
                p.labels.remove(i);
                return Ok(());
            }
        }
        self.label.lane = self
            .lane
            .unwrap_or_else(|| p.add_label_track(self.new_lane.trim()));
        if !self.range {
            self.label.end = self.label.start;
        }
        if let Some(index) = self.index {
            p.labels[index] = self.label;
        } else {
            p.labels.push(self.label);
        }
        Ok(())
    }

    fn timing(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.range, false, "Point");
            if ui
                .selectable_value(&mut self.range, true, "Range")
                .changed()
                && self.label.end <= self.label.start
            {
                self.label.end = (self.label.start + 1.).min(MAX_TIME);
            }
            ui.separator();
            ui.add(
                DragValue::new(&mut self.label.start)
                    .range(-MAX_TIME..=MAX_TIME)
                    .speed(0.001)
                    .min_decimals(3)
                    .suffix(" s"),
            )
            .accessible_name("Label start");
            if self.range {
                ui.label("to");
                ui.add(
                    DragValue::new(&mut self.label.end)
                        .range(-MAX_TIME..=MAX_TIME)
                        .speed(0.001)
                        .min_decimals(3)
                        .suffix(" s"),
                )
                .accessible_name("Label end");
            }
        });
    }

    fn choose_lane(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let name = self
                .lane
                .as_ref()
                .and_then(|sel| self.lanes.iter().find(|l| &l.0 == sel))
                .map_or("New label track", |l| l.1.as_str());
            ComboBox::from_id_salt("lane")
                .selected_text(name)
                .width(164.)
                .show_ui(ui, |ui| {
                    for (lane, name) in &self.lanes {
                        ui.selectable_value(&mut self.lane, Some(lane.clone()), name);
                    }
                    ui.selectable_value(&mut self.lane, None, "+ New label track");
                })
                .response
                .accessible_name("Label track");
            if self.lane.is_none() {
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_lane)
                        .desired_width(160.)
                        .hint_text("Track name"),
                )
                .accessible_name("New label track name");
            }
        });
    }

    fn band(&mut self, ui: &mut Ui, rate: u32) {
        let active = self.label.band.iter().any(Option::is_some);
        let controls = |ui: &mut Ui| {
            ui.horizontal(|ui| {
                for (edge, bound, default) in [("Low", 0, 0.), ("High", 1, f64::from(rate) / 2.)] {
                    let hz = &mut self.label.band[bound];
                    let mut enabled = hz.is_some();
                    if ui.checkbox(&mut enabled, edge).changed() {
                        *hz = enabled.then_some(default);
                    }
                    if let Some(value) = hz {
                        ui.add(
                            DragValue::new(value)
                                .speed(1.)
                                .range(0. ..=f64::MAX)
                                .suffix(" Hz"),
                        )
                        .accessible_name(format!("{edge} frequency"));
                    }
                }
            });
        };
        egui::CollapsingHeader::new("Frequency range")
            .id_salt(("label-band", self.index))
            .default_open(active)
            .show(ui, controls);
    }

    fn error(&self) -> Option<&'static str> {
        if self.range && self.label.end <= self.label.start {
            Some("The end must be later than the start.")
        } else if self.lane.is_none() && self.new_lane.trim().is_empty() {
            Some("Name the new label track.")
        } else if self.label.band[0]
            .zip(self.label.band[1])
            .is_some_and(|(lo, hi)| lo > hi)
        {
            Some("The low frequency must not exceed the high frequency.")
        } else {
            None
        }
    }

    fn pick_overlap(&mut self, ui: &mut Ui, p: &Project) {
        if self.hits.len() < 2 {
            return;
        }
        let mut choice = 0;
        ComboBox::from_id_salt("overlaps")
            .selected_text(format!("{} labels here", self.hits.len()))
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                egui::ScrollArea::vertical().max_height(216.).show_rows(
                    ui,
                    ui.spacing().interact_size.y,
                    self.hits.len(),
                    |ui, rows| {
                        for i in rows {
                            if let Some(l) = p.labels.get(self.hits[i]) {
                                let title: String = l.title.chars().take(48).collect();
                                let name: String = p.lane_name(&l.lane).chars().take(24).collect();
                                ui.selectable_value(
                                    &mut choice,
                                    i,
                                    format!("{}   ·   {name}   ·   {title}", timecode(l.start)),
                                );
                            }
                        }
                    },
                );
            });
        if choice != 0 {
            let mut hits = std::mem::take(&mut self.hits);
            hits.rotate_left(choice);
            *self = Self::new(p, 0., 0., hits);
        }
    }

    fn draw(&mut self, ui: &mut Ui, p: &Project, ink: Ink) -> Option<Action> {
        ui.set_width(390_f32.min(ui.ctx().content_rect().width() - 48.).max(200.));
        let existing = self.index.is_some();
        ui.heading(if existing { "Edit label" } else { "New label" });
        self.pick_overlap(ui, p);
        let title = ui
            .add(
                egui::TextEdit::singleline(&mut self.label.title)
                    .hint_text("Label text")
                    .desired_width(f32::INFINITY),
            )
            .accessible_name("Label text");
        if std::mem::take(&mut self.focus) {
            title.request_focus();
        }
        let enter = title.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        self.timing(ui);
        self.choose_lane(ui);
        self.band(ui, p.rate);
        let error = self.error();
        if let Some(error) = error {
            ui.colored_label(ink.warm, error);
        }
        ui.separator();
        ui.horizontal(|ui| {
            let button = egui::Button::new(if existing { "Apply" } else { "Add label" });
            if (ui.add_enabled(error.is_none(), button).clicked() || enter) && error.is_none() {
                return Some(Action::Apply);
            }
            if ui.button("Cancel").clicked() {
                return Some(Action::Cancel);
            }
            if existing
                && ui
                    .button(RichText::new("Delete label").color(ink.red))
                    .clicked()
            {
                return Some(Action::Remove);
            }
            None
        })
        .inner
    }
}

impl Studio {
    pub(super) fn markers(&self, ui: &Ui, axis: Axis, ink: Ink) {
        let r = axis.child(axis.rect.top() + 33., 21.).rect;
        let p = ui.painter().with_clip_rect(r);
        let mut visible = Vec::new();
        for label in &self.doc.project().labels {
            let x = axis.x(label.start);
            let end = axis.x(label.end).max(x + 5.);
            if end < r.left() - 210. || x > r.right() {
                continue;
            }
            p.rect_filled(
                egui::Rect::from_x_y_ranges(x..=end, r.y_range()),
                2,
                ink.warm.gamma_multiply(0.18),
            );
            if x >= r.left() - 210. {
                visible.push((x, label));
            }
        }
        visible.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut right = r.right();
        for group in visible.chunk_by(|a, b| a.0.round() == b.0.round()).rev() {
            let (x, label) = group[0];
            p.vline(x, r.y_range(), (2., ink.warm));
            let width = (right - x - 8.).min(200.);
            right = x;
            if width < 12. {
                continue;
            }
            let mut text: String = label.title.chars().take(80).collect();
            if group.len() > 1 {
                text = format!("×{}  {text}", group.len());
            }
            let mut job = egui::text::LayoutJob::simple_singleline(
                text,
                egui::FontId::proportional(12.),
                ink.warm,
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(width);
            let galley = p.layout_job(job);
            p.galley(
                egui::pos2(x + 5., r.center().y - galley.size().y * 0.5),
                galley,
                ink.warm,
            );
        }
    }

    pub(super) fn label_tip(&self, ui: &mut Ui, axis: Axis, x: f32) {
        let p = self.doc.project();
        let hits = hit_labels(p, ui, axis, x);
        for &i in hits.iter().take(5) {
            let l = &p.labels[i];
            ui.strong(&l.title);
            ui.small(format!(
                "{}    {} – {}",
                p.lane_name(&l.lane),
                timecode(l.start),
                timecode(l.end)
            ));
        }
        if hits.len() > 5 {
            ui.small(format!("{} more labels", hits.len() - 5));
        }
        ui.separator();
        ui.label("Click to cue a label. Right-click to add or edit. Ctrl+B marks the selection.");
    }

    pub(super) fn new_label(&mut self, point: f64) {
        let (a, b) = self.selection.unwrap_or((point, point));
        self.marker = Some(Draft::new(self.doc.project(), a, b, vec![]));
    }

    pub(super) fn new_band_label(&mut self, e: &clip_timeline::spectral::Edit) {
        let mut draft = Draft::new(self.doc.project(), e.start, e.end, vec![]);
        draft.label.band = [Some(e.low_hz.into()), Some(e.high_hz.into())];
        self.marker = Some(draft);
    }

    pub(super) fn marker_click(
        &mut self,
        ui: &Ui,
        axis: Axis,
        x: f32,
        time: f64,
        edit: bool,
    ) -> bool {
        let hits = hit_labels(self.doc.project(), ui, axis, x);
        if let Some(&i) = hits.first() {
            let label = &self.doc.project().labels[i];
            if edit {
                self.marker = Some(Draft::new(self.doc.project(), 0., 0., hits));
            } else {
                let (start, end) = (label.start, label.end);
                self.selection = (end > start).then_some((start, end));
                self.clip = None;
                let band = label.band;
                self.recall_band(start, end, band);
                self.seek(start);
            }
        } else if edit {
            self.new_label(time);
        } else {
            return false;
        }
        true
    }

    pub(super) fn label_dialog(&mut self, ui: &mut Ui, ink: Ink) {
        let Some(mut draft) = self.marker.take() else {
            return;
        };
        let response = egui::Modal::new(ui.make_persistent_id("timeline-label"))
            .show(ui.ctx(), |ui| draft.draw(ui, self.doc.project(), ink));
        match response.inner {
            Some(action @ (Action::Apply | Action::Remove)) => {
                let result = self
                    .doc
                    .finish()
                    .and_then(|()| {
                        draft.commit(
                            &mut self.doc.edit().project,
                            matches!(action, Action::Remove),
                        )
                    })
                    .and_then(|()| self.doc.finish());
                if let Err(e) = result {
                    self.doc.cancel();
                    self.warning = Some(e);
                }
            }
            None if !response.should_close() => self.marker = Some(draft),
            _ => {}
        }
    }
}

fn hit_labels(project: &Project, ui: &Ui, axis: Axis, x: f32) -> Vec<usize> {
    let mut hits = Vec::new();
    for (i, l) in project.labels.iter().enumerate() {
        let start = axis.x(l.start);
        if x < start - 3. {
            continue;
        }
        if x > axis.x(l.end) + 5. {
            if x > start + 210. {
                continue;
            }
            let width = ui
                .painter()
                .layout_no_wrap(
                    l.title.chars().take(80).collect(),
                    egui::FontId::proportional(12.),
                    egui::Color32::WHITE,
                )
                .size()
                .x;
            if x > start + 6. + width {
                continue;
            }
        }
        hits.push(i);
    }
    hits.sort_by(|&i, &j| project.labels[j].start.total_cmp(&project.labels[i].start));
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editing_a_label_keeps_its_lane_and_bounds_in_one_undo_step() {
        let mut studio = Studio::blank(".".into());
        studio.selection = Some((1., 2.));
        studio.new_label(3.);
        let mut draft = studio.marker.take().unwrap();
        draft.label.title = "Room".into();
        draft.label.band = [Some(440.), None];
        draft.commit(&mut studio.doc.edit().project, false).unwrap();
        studio.doc.finish().unwrap();
        let p = studio.doc.project();
        assert_eq!((p.labels[0].start, p.labels[0].end), (1., 2.));
        let original = p.labels[0].clone();
        let mut edit = Draft::new(p, 0., 0., vec![0]);
        edit.label.title = "New".into();
        edit.range = false;
        edit.commit(&mut studio.doc.edit().project, false).unwrap();
        studio.doc.finish().unwrap();
        let saved = &studio.doc.project().labels[0];
        assert_eq!(saved.band, original.band);
        assert_eq!(saved.lane, original.lane);
        assert_eq!(saved.end, saved.start);
        studio.doc.undo();
        assert_eq!(studio.doc.project().labels, [original]);
        studio.doc.undo();
        assert!(studio.doc.project().label_tracks.is_empty());
    }
}
