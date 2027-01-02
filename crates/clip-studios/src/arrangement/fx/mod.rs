//! A non-modal insert editor. Parameter and routing edits enter the same
//! gesture history as audio clips. Display and A/B state never enter exports.
mod catalog;
mod controls;
mod devices;
mod eq;
mod gesture;
pub(super) mod monitor;
mod patch;
#[cfg(test)]
mod tests;

use super::{Automation, Ink, Studio};
use catalog::{find, insert_name};
use clip_timeline::{
    Id, Project,
    effects::{Insert, Rack, Unit, modulation::Source},
};
use egui::{ComboBox, Context, Rect, RichText, ScrollArea, Ui, vec2};
use monitor::{AnalyzerView, Focus};

#[derive(Default)]
pub(super) struct Editor {
    focus: Option<Focus>,
    pinned: bool,
    bounds: Option<Rect>,
    compare: Option<Insert>,
    on_b: bool,
    patch: patch::Patch,
    eq: eq::Graph,
    view: AnalyzerView,
    drag: Option<gesture::Live>,
}

#[derive(Clone, Copy)]
struct Scene<'a> {
    owner: Id,
    slot: usize,
    project: &'a Project,
    rack: &'a Rack,
    ink: Ink,
    cursor: f64,
    span: (f64, f64),
}

enum SourceChange {
    Create(Source),
    Edit(usize, Source),
    Remove(usize),
    Lane(usize),
}

struct Edit {
    item: Insert,
    key: Option<Id>,
    source: Option<SourceChange>,
}

impl Editor {
    pub(super) fn dismiss(&mut self) -> bool {
        self.bounds = None;
        self.focus.take().is_some()
    }
    pub(super) fn owns_keys(&self, ctx: &Context) -> bool {
        self.focus.is_some()
            && self
                .bounds
                .zip(ctx.pointer_hover_pos())
                .is_some_and(|(rect, p)| rect.contains(p))
    }
    fn select(&mut self, focus: Focus) {
        if self.focus.is_none_or(|(id, _)| id != focus.0) {
            self.patch = Default::default();
        }
        self.focus = Some(focus);
        self.compare = None;
        self.on_b = false;
        self.eq.reset();
    }
    fn close_channel(&mut self, id: Id) {
        if self.focus.is_some_and(|(owner, _)| owner == id) {
            self.dismiss();
        }
    }
    fn follow(&mut self, p: &Project, track: Option<Id>) {
        let Some((id, slot)) = self.focus else {
            return;
        };
        if id != 0
            && !self.pinned
            && let Some(to) = track
            && to != id
        {
            if let Some(n) = find(p, to).and_then(|r| r.entries.len().checked_sub(1)) {
                self.select((to, slot.min(n)));
            } else {
                self.dismiss();
            }
        }
        if self
            .focus
            .is_some_and(|(id, i)| find(p, id).and_then(|r| r.entries.get(i)).is_none())
        {
            self.dismiss();
        }
    }
    fn window(&mut self, ctx: &Context, scene: Scene<'_>) -> Option<Edit> {
        let Scene {
            owner,
            slot,
            rack,
            project,
            ink,
            ..
        } = scene;
        let name = project.track(owner).map_or("Master", |t| &t.name);
        let mut edit = Edit {
            item: rack.entries[slot].clone(),
            key: rack.key,
            source: None,
        };
        if self.compare.as_ref().is_some_and(|entry| {
            entry.links.iter().any(|l| l.source >= rack.sources.len())
                || std::mem::discriminant(&entry.unit) != std::mem::discriminant(&edit.item.unit)
        }) {
            self.compare = None;
            self.on_b = false;
        }
        let mut shown = true;
        let viewport = ctx.content_rect();
        let size = viewport.size() * 0.93;
        let preferred = vec2(942., 522.).min(size);
        let title = format!("{}   /   {}", name, insert_name(&edit.item));
        let window = egui::Window::new(title)
            .id(egui::Id::unique("timeline-insert"))
            .open(&mut shown)
            .collapsible(false)
            .resizable(true)
            .default_pos(viewport.center() - preferred * 0.5)
            .default_size(preferred)
            .min_size(vec2(410., 280.).min(size))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = vec2(6., 5.);
                self.header(ui, scene, &mut edit);
                ui.separator();
                let room = ui.available_size();
                ui.horizontal_top(|ui| {
                    if self.patch.visible {
                        let width = if room.x > 760. { 221. } else { 189. };
                        ui.allocate_ui_with_layout(
                            vec2(width, room.y),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_max_width(width);
                                ScrollArea::vertical()
                                    .id_salt("modulation")
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        self.patch.panel(ui, scene, &mut edit, &self.view.levels)
                                    });
                            },
                        );
                        ui.separator();
                    }
                    ui.allocate_ui_with_layout(
                        ui.available_size(),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ScrollArea::vertical()
                                .id_salt("device")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    let mut controls = controls::Controls {
                                        ink,
                                        levels: self.view.levels,
                                        mapping: self.patch.mapping(rack),
                                        links: &mut edit.item.links,
                                    };
                                    match &mut edit.item.unit {
                                        Unit::Equalizer(eq) => {
                                            let removed = self.eq.panel(
                                                ui,
                                                scene,
                                                eq,
                                                &mut controls,
                                                &mut self.view,
                                            );
                                            for i in removed {
                                                edit.item.remove_band(i);
                                            }
                                        }
                                        Unit::Utility(u) => devices::utility(ui, u, &mut controls),
                                        Unit::Compressor(c) => devices::compressor(
                                            ui,
                                            c,
                                            &mut edit.item.external,
                                            &mut controls,
                                        ),
                                        Unit::Compatible(e) => devices::stock(ui, e, ink),
                                    }
                                });
                        },
                    );
                });
            });
        self.bounds = window.map(|w| w.response.rect);
        if !shown {
            self.dismiss();
        }
        (edit.item != rack.entries[slot] || edit.key != rack.key || edit.source.is_some())
            .then_some(edit)
    }

    fn header(&mut self, ui: &mut Ui, scene: Scene<'_>, edit: &mut Edit) {
        let Scene {
            owner,
            slot,
            rack,
            ink,
            ..
        } = scene;
        ui.horizontal_wrapped(|ui| {
            ui.toggle_value(&mut edit.item.active, "On")
                .on_hover_text("Bypass this insert");
            ComboBox::from_id_salt("fx-current")
                .width(184.)
                .truncate()
                .selected_text(format!("{:02}   {}", slot + 1, insert_name(&edit.item)))
                .show_ui(ui, |ui| {
                    for (i, entry) in rack.entries.iter().enumerate() {
                        if ui
                            .selectable_label(
                                slot == i,
                                format!("{:02}   {}", i + 1, insert_name(entry)),
                            )
                            .clicked()
                        {
                            self.select((owner, i));
                        }
                    }
                });
            if ui
                .button(if self.on_b {
                    "B   ⇄   A"
                } else {
                    "A   ⇄   B"
                })
                .on_hover_text(
                    "Switch settings. B starts as a copy of A. Only the audible version is saved.",
                )
                .clicked()
            {
                let alternate = self.compare.get_or_insert_with(|| edit.item.clone());
                std::mem::swap(&mut edit.item, alternate);
                self.on_b = !self.on_b;
                self.eq.reset();
            }
            if ui
                .button("Copy →")
                .on_hover_text("Copy this version to the other A/B slot")
                .clicked()
            {
                self.compare = Some(edit.item.clone());
            }
            ui.separator();
            let count = rack.sources.len();
            ui.toggle_value(&mut self.patch.visible, format!("Mod  ·  {count}"))
                .on_hover_text("Share LFOs, audio followers and drawn envelopes between inserts");
            key_menu(ui, scene, &mut edit.key);
            ui.toggle_value(&mut self.pinned, "Pin")
                .on_hover_text("Keep this insert open when the selected track changes");
            controls::meters(ui, self.view.levels.peaks, ink);
            if !rack.active {
                ui.label(RichText::new("Chain bypassed").color(ink.warm));
            }
        });
    }
}

fn key_menu(ui: &mut Ui, scene: Scene<'_>, key: &mut Option<Id>) {
    let p = scene.project;
    let label = key.and_then(|id| p.track(id)).map_or("None", |t| &t.name);
    let response = ComboBox::from_id_salt("fx-key")
        .width(120.)
        .truncate()
        .selected_text(format!("Key · {label}"))
        .show_ui(ui, |ui| {
            ui.selectable_value(key, None, "No sidechain");
            for t in &p.tracks {
                if t.id != scene.owner {
                    ui.selectable_value(key, Some(t.id), &t.name);
                }
            }
        });
    response.response.on_hover_text("Pre-fader sidechain for the whole chain. Enable Key on a follower, compressor or band to listen to this input.");
}

impl Studio {
    pub(super) fn effect_window(&mut self, ctx: &Context, ink: Ink) {
        let p = self.doc.project();
        self.fx.follow(p, self.track);
        let selected = self.fx.focus;
        let current = selected.and_then(|(id, i)| Some((id, i, find(p, id)?)));
        let plot = current.is_some_and(|(_, i, r)| matches!(r.entries[i].unit, Unit::Equalizer(_)));
        self.fx.view.update(ctx, &self.runtime.feed, selected, plot);
        let Some((owner, slot, rack)) = current else {
            return;
        };
        let scene = Scene {
            owner,
            slot,
            rack,
            project: p,
            cursor: self.cursor,
            span: self.duration(),
            ink,
        };
        if let Some(edit) = self.fx.window(ctx, scene) {
            self.edit_live((owner, slot), edit);
        }
    }

    fn apply_fx(&mut self, (id, i): Focus, edit: Edit) {
        if let Some(SourceChange::Lane(index)) = edit.source {
            self.automation.toggle(Automation::Modulator(id, index));
            self.fx.dismiss();
            return;
        }
        let Some(rack) = self.fx_rack(id) else {
            return;
        };
        rack.entries[i] = edit.item;
        rack.key = edit.key;
        match edit.source {
            Some(SourceChange::Create(s)) => {
                let index = rack.sources.len();
                rack.sources.push(s);
                self.fx.patch.focus(index, true);
            }
            Some(SourceChange::Edit(index, s)) => rack.sources[index] = s,
            Some(SourceChange::Remove(index)) => {
                rack.remove_source(index);
                self.fx.compare = None;
                self.fx.on_b = false;
                self.fx.patch.focus(index.saturating_sub(1), false);
                if let Automation::Modulator(owner, n) = self.automation
                    && owner == id
                    && n >= index
                {
                    self.automation = if n == index {
                        Automation::Off
                    } else {
                        Automation::Modulator(id, n - 1)
                    };
                }
            }
            _ => {}
        }
    }
}
