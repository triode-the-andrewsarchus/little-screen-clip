//! Switching between sky, solar-system, and world views.

use super::super::{gpu, map_camera, sky_state::live_scene_time, solar, timeline};
use super::Viewer;
use crate::{file_manager::ui::preview_hovered, ui_appearance::WorkbenchColors};
use chrono::{DateTime, Utc};
use little_clip_core::geography::basemap::GlobeCamera;

impl Viewer {
    pub(super) fn paint_astronomy(&mut self, ui: &mut egui::Ui, colors: WorkbenchColors) -> bool {
        if self.sight.is_none()
            && self.solar_system.is_none()
            && (self.world.is_none() || self.moon_camera.is_some())
        {
            return false;
        }
        let available = ui.available_rect_before_wrap().intersect(ui.clip_rect());
        if !available.is_positive() {
            return true;
        }
        let (rect, response) =
            ui.allocate_exact_size(available.size(), egui::Sense::click_and_drag());
        let preview = self
            .timeline
            .rendered_time(ui.ctx())
            .unwrap_or_else(|| timeline::Preview::exact(self.solar_scene_time(ui.ctx())));
        let time = preview.time;
        if let Some(sight) = self.sight.as_mut() {
            if sight.navigate(&response) {
                self.open_solar_system(solar::SUN, ui.ctx());
            } else {
                sight.paint(
                    ui,
                    &response,
                    self.sky.assets.clone(),
                    self.sky.constellations,
                    preview.star_trail,
                );
            }
        } else if let Some(system) = self.solar_system.as_mut() {
            system.poll_maps(
                ui.ctx(),
                &self.downloader.assets_dir,
                self.assets.clone(),
                &self.world_maps,
            );
            if let Some(selection) = system.paint(
                ui,
                &response,
                preview,
                self.sky.assets.clone(),
                self.sky.constellations,
                &self.world_maps,
            ) {
                self.arrive_at_world(selection, ui.ctx());
            }
        } else if let Some(world) = self.world.as_mut() {
            let departing = world
                .navigate(&response)
                .then_some((world.body.id, world.camera));
            let result = world.paint(
                ui,
                &response,
                preview,
                self.sky.assets.clone(),
                self.sky.constellations,
                &self.world_maps,
            );
            if let Some((id, camera)) = departing {
                self.depart_solar_body(id, camera, &response, time);
                return true;
            }
            match result {
                Ok(Some(solar::SUN)) => self.open_solar_system(solar::SUN, ui.ctx()),
                Ok(Some(id)) => self.select_solar_target(id, ui.ctx()),
                Ok(None) => {}
                Err(error) => {
                    ui.painter_at(rect).text(
                        rect.left_top() + egui::vec2(8.0, 8.0),
                        egui::Align2::LEFT_TOP,
                        error,
                        egui::FontId::proportional(14.0),
                        colors.warning,
                    );
                }
            }
        }
        true
    }

    pub(super) fn open_solar_system(&mut self, center: solar::Id, ctx: &egui::Context) {
        let mut system = solar::System::new(center);
        if center == solar::SUN {
            system.set_trajectory(self.trajectory.clone());
        }
        self.show_solar_system(system, ctx);
    }

    fn show_solar_system(&mut self, mut system: solar::System, ctx: &egui::Context) {
        if let Some(world) = self.world.take()
            && world.body.parent == Some(system.center)
            && let Some(ephemeris) = world.ephemeris()
        {
            system.show_ephemeris(world.body.id, ephemeris);
        }
        self.solar_system = Some(system);
        self.moon_camera = None;
        self.sight = None;
        self.found_place = None;
        self.tiles.suspend();
        ctx.request_repaint();
    }

    pub(super) fn solar_scene_time(&self, ctx: &egui::Context) -> DateTime<Utc> {
        self.timeline.time().unwrap_or_else(|| live_scene_time(ctx))
    }

    pub(super) fn depart_solar_body(
        &mut self,
        id: solar::Id,
        camera: GlobeCamera,
        response: &egui::Response,
        time: DateTime<Utc>,
    ) {
        if let Some(body) = solar::body(id) {
            let now = response.ctx.input(|input| input.time);
            let system = solar::System::departing(
                body,
                camera,
                response.rect,
                now,
                solar::scene_day(time),
                self.trajectory.clone(),
            );
            self.show_solar_system(system, &response.ctx);
        }
    }

    fn arrive_at_world(&mut self, selection: solar::Selection, ctx: &egui::Context) {
        let solar::Selection::Focus { id, camera } = selection else {
            self.open_solar_system(solar::SUN, ctx);
            return;
        };
        self.select_solar_target(id, ctx);
        if let Some(camera) = camera {
            match id {
                solar::EARTH => self.camera = camera,
                solar::MOON => self.moon_camera = Some(camera),
                _ => {
                    if let Some(world) = &mut self.world {
                        world.camera = camera;
                    }
                }
            }
        }
    }

    pub(super) fn select_solar_target(&mut self, id: solar::Id, ctx: &egui::Context) {
        self.solar_system = None;
        self.sight = None;
        self.found_place = None;
        self.moon_camera = (id == solar::MOON).then(map_camera::lunar_camera);
        self.world = solar::body(id)
            .filter(|body| body.id != solar::EARTH)
            .map(solar::world::World::new);
        self.tiles.suspend();
        ctx.request_repaint();
    }
}

pub(super) fn show_sky_object(ui: &egui::Ui, rect: egui::Rect, frame: &gpu::Frame) {
    let target = ui
        .ctx()
        .pointer_hover_pos()
        .filter(|_| preview_hovered(ui, rect))
        .and_then(|pointer| gpu::sky_object_at(frame, rect, pointer));
    if let Some(target) = target {
        egui::Tooltip::always_open(
            ui.ctx().clone(),
            ui.layer_id(),
            egui::Id::unique("sky-object-name"),
            egui::PopupAnchor::Pointer,
        )
        .show(|ui| match target {
            gpu::SkyObject::Body(name) => {
                ui.label(name);
                match name {
                    "Earth" => {
                        ui.label("Click to return");
                    }
                    "Moon" => {
                        ui.label("Click to explore");
                    }
                    "Sun" => {
                        ui.label("Click to explore the Solar System");
                    }
                    _ => {
                        ui.label("Click to explore");
                    }
                }
            }
            gpu::SkyObject::Star(star) => gpu::star_name(ui, star),
        });
    }
}
