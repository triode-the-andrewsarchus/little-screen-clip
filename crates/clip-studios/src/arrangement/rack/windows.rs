//! Opening a second viewport moves the editor surface. The private X11
//! connection stays alive and no external process ever owns a desktop window.
use super::{
    Ink, Rack, Slot, Studio, Tile, Track,
    editor::{Editor, Settings},
};
use crate::icons::Icon;
use egui::{Context, Ui, ViewportBuilder, ViewportId};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Window {
    live: Option<Editor>,
    controls_only: bool,
    error: Option<String>,
    floating: bool,
    pinned: bool,
    height: f32,
    last_seen: Option<Instant>,
}

impl Window {
    fn poll(
        &mut self,
        ctx: &Context,
        s: &Slot,
        selected: bool,
    ) -> Result<Option<Settings>, String> {
        if !selected && !self.pinned {
            self.floating = false;
        }
        let Some(editor) = self.live.as_mut() else {
            return Ok(None);
        };
        if !editor.synced(s) {
            self.live = None;
            return Ok(None);
        }
        let reply = editor.poll(ctx)?;
        if !editor.pending()
            && (!selected && !self.pinned
                || self.controls_only
                || self
                    .last_seen
                    .is_some_and(|seen| seen.elapsed() > Duration::from_secs(2)))
        {
            self.live = None;
        }
        Ok(reply)
    }

    fn toolbar(&mut self, ui: &mut Ui, ink: Ink, native: bool) {
        ui.horizontal_wrapped(|ui| {
            if native {
                ui.selectable_value(&mut self.controls_only, false, "Panel")
                    .on_hover_text(
                        "Drag the divider for a larger view. Alt + wheel adjusts a control.",
                    );
                ui.selectable_value(&mut self.controls_only, true, "Controls");
            }
            if self.floating {
                self.pin_and_dock(ui, ink);
            } else if ink
                .icon(ui, Icon::Resize, "Pop out into its own window", false, true)
                .clicked()
            {
                self.floating = true;
            }
        });
    }
    fn dock(&mut self) {
        self.pinned = false;
        self.floating = false;
    }
    fn placeholder(&mut self, ui: &mut Ui, ink: Ink) {
        ui.horizontal_wrapped(|ui| {
            ui.label(if self.pinned {
                "Pinned window"
            } else {
                "Separate window"
            });
            self.pin_and_dock(ui, ink);
        });
    }
    fn pin_and_dock(&mut self, ui: &mut Ui, ink: Ink) {
        if ink
            .icon(
                ui,
                Icon::Pin,
                "Keep open when changing track",
                self.pinned,
                true,
            )
            .clicked()
        {
            self.pinned = !self.pinned;
        }
        if ui.small_button("Dock").clicked() {
            self.dock();
        }
    }
}

impl Rack {
    pub(in crate::arrangement) fn pending(&self) -> bool {
        self.tiles
            .values()
            .any(|tile| tile.window.live.as_ref().is_some_and(Editor::pending))
    }
}

impl Studio {
    pub(super) fn poll_editors(&mut self, ctx: &Context) {
        if self.rack.tiles.is_empty() || self.doc.editing() {
            return;
        }
        let current = self.doc.snapshot();
        let tiles = &mut self.rack.tiles;
        let slots = current
            .project
            .tracks
            .iter()
            .flat_map(|t| t.rack.iter().map(move |s| (s.id, (t, s))))
            .collect::<std::collections::BTreeMap<_, _>>();
        tiles.retain(|id, _| slots.contains_key(id));
        for (&id, tile) in tiles {
            let (track, slot) = slots[&id];
            let window = &mut tile.window;
            match window.poll(ctx, slot, self.track == Some(track.id)) {
                Ok(Some(settings)) if !settings.matches(slot) => {
                    if let Some(device) = self
                        .doc
                        .track(track.id)
                        .and_then(|t| t.rack.iter_mut().find(|s| s.id == id))
                    {
                        device.values = settings.values;
                        device.state = settings.state;
                    }
                }
                Err(e) => {
                    window.error = Some(e.clone());
                    if window.live.as_ref().is_some_and(Editor::pending) {
                        self.files.waiting = None;
                        self.warning =
                            Some(format!("{} · Edit not applied · {e}", slot.device.name));
                        self.status.clear();
                    }
                    window.live = None;
                    window.controls_only = true;
                }
                _ => (),
            }
        }
        if let Err(e) = self.doc.finish() {
            self.warning = Some(e);
        }
    }

    pub(super) fn device_panel(
        &mut self,
        ui: &mut Ui,
        t: &Track,
        s: &Slot,
        tile: &mut Tile,
        ink: Ink,
    ) {
        if tile.window.floating {
            tile.window.placeholder(ui, ink);
        } else {
            self.device_content(ui, t, s, tile, ink);
        }
    }

    fn device_content(&mut self, ui: &mut Ui, t: &Track, s: &Slot, tile: &mut Tile, ink: Ink) {
        let auth = self.runtime.approved(s).filter(|_| s.format != "LV2");
        let w = &mut tile.window;
        w.toolbar(ui, ink, auth.is_some());
        if let Some(e) = &w.error {
            ui.colored_label(ink.warm, e);
            if ui.small_button("Retry panel").clicked() {
                w.error = None;
                w.controls_only = false;
            }
        }
        if let Some(auth) = auth
            && !w.controls_only
            && w.error.is_none()
        {
            let expected = w.height.max(90.);
            let bounds = egui::Rect::from_min_size(
                ui.cursor().min,
                egui::vec2(ui.available_width(), expected),
            );
            if ui.is_rect_visible(bounds) {
                w.last_seen = Some(Instant::now());
                if w.live.is_none() && !self.doc.editing() {
                    let rate = self.doc.project().rate.clamp(8000, 192000);
                    w.live = Some(Editor::start(ui.ctx(), auth.clone(), s, rate));
                }
            }
            if let Some(live) = w.live.as_mut() {
                let first = ui.cursor().top();
                live.draw(ui, w.floating);
                w.height = ui.cursor().top() - first;
            } else {
                ui.add_space(expected);
            }
            self.device_mix(ui, t, s);
        } else {
            self.plugin_controls(ui, t, s, &mut tile.controls, ink);
        }
    }

    pub(in crate::arrangement) fn device_windows(&mut self, ctx: &Context, ink: Ink) {
        if !self.rack.tiles.values().any(|tile| tile.window.floating) {
            return;
        }
        let snapshot = self.doc.snapshot();
        for t in &snapshot.project.tracks {
            for s in &t.rack {
                if !self
                    .rack
                    .tiles
                    .get(&s.id)
                    .is_some_and(|tile| tile.window.floating)
                {
                    continue;
                }
                let mut tile = self.rack.tiles.remove(&s.id).unwrap();
                self.device_window(ctx, t, s, &mut tile, ink);
                self.rack.tiles.insert(s.id, tile);
            }
        }
    }
    fn device_window(&mut self, ctx: &Context, t: &Track, s: &Slot, tile: &mut Tile, ink: Ink) {
        let id = ViewportId::from_hash_of(("timeline-device", t.id, s.id));
        let title = format!("{} · {}", s.device.name, t.name);
        let builder = ViewportBuilder::default()
            .with_title(title)
            .with_app_id("timeline-device")
            .with_inner_size([620., 440.])
            .with_min_inner_size([224., 140.])
            .with_resizable(true);
        ctx.show_viewport_immediate(id, builder, |root, _| {
            if root.ctx().input(|i| i.viewport().close_requested()) {
                tile.window.dock();
                ctx.request_repaint_of(ViewportId::ROOT);
                return;
            }
            egui::CentralPanel::default().show(root, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.device_content(ui, t, s, tile, ink);
                    });
            });
        });
    }
}
