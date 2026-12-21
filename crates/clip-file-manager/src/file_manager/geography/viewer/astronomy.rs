//! Switching between sky, solar-system, and world views.

use super::super::{gpu, map_camera, sky_state::live_scene_time, solar, timeline};
use super::Viewer;
use crate::{file_manager::ui::preview_hovered, ui_appearance::WorkbenchColors};
use chrono::{DateTime, Utc};
use little_clip_core::geography::basemap::GlobeCamera;

impl Viewer {
    pub(super) fn paint_astronomy(&mut self, ui: &mut egui::Ui, colors: WorkbenchColors) -> bool {
        if self.solar_system.is_none() && (self.world.is_none() || self.moon_camera.is_some()) {
            return false;
        }
        self.prepare_solar_scene(ui);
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
        if let Some(system) = self.solar_system.as_mut() {
            if let Some(selection) = system.paint(
                ui,
                &response,
                preview,
                self.sky.assets.clone(),
                self.sky.constellations,
                &self.world_maps,
            ) {
                self.arrive_at_world(selection, time, ui.ctx());
            }
        } else if let Some(world) = self.world.as_mut() {
            let departing = world
                .navigate(&response)
                .then_some((world.body.id, world.camera));
            let result = world.paint(ui, &response, preview, &self.sky, &self.world_maps);
            if let Some((id, camera)) = departing {
                self.depart_solar_body(id, camera, &response, time);
                return true;
            }
            if let Some(guide) = &self.planet_guide {
                guide.show(ui.ctx(), rect, time);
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

    fn prepare_solar_scene(&mut self, ui: &mut egui::Ui) {
        let control_time = self.solar_scene_time(ui.ctx());
        if let Some(system) = self.solar_system.as_mut() {
            self.spacecraft.poll(ui.ctx(), &self.downloader.assets_dir);
            system.tracks = self.spacecraft.tracks.clone();
            system.show_hubble = self.hubble_selected;
            system.poll_maps(
                ui.ctx(),
                &self.downloader.assets_dir,
                self.downloader.pack_limit_bytes,
                self.assets.clone(),
                &self.world_maps,
            );
            if system.center == solar::SUN {
                system.small_body_inspector(ui, control_time);
            }
        }
    }

    pub(super) fn prepare_small_catalog(&mut self, ctx: &egui::Context) {
        let system = self
            .solar_system
            .as_mut()
            .filter(|system| system.center == solar::SUN);
        if self.finder.open || system.is_some() {
            self.small_catalog.poll(ctx, &self.downloader.assets_dir);
        }
        if let Some(system) = system {
            system.configure_small_bodies(
                &self.downloader.assets_dir,
                self.small_catalog.catalog.as_ref(),
            );
        }
    }

    pub(super) fn heliocentric_system(&mut self, ctx: &egui::Context) -> &mut solar::System {
        if self
            .solar_system
            .as_ref()
            .is_none_or(|system| system.center != solar::SUN)
        {
            self.open_solar_system(solar::SUN, ctx);
        }
        self.solar_system
            .as_mut()
            .expect("heliocentric system opened")
    }

    pub(super) fn open_solar_system(&mut self, center: solar::Id, ctx: &egui::Context) {
        let mut system = solar::System::new(center);
        if center == solar::SUN {
            system.set_trajectory(self.trajectory.clone());
        }
        self.show_solar_system(system, ctx);
    }

    fn show_solar_system(&mut self, mut system: solar::System, ctx: &egui::Context) {
        if system.center == solar::SUN {
            system.configure_small_bodies(
                &self.downloader.assets_dir,
                self.small_catalog.catalog.as_ref(),
            );
        }
        if let Some(world) = self.world.take()
            && world.body.parent == Some(system.center)
            && let Some(ephemeris) = world.ephemeris()
        {
            system.show_ephemeris(world.body.id, ephemeris);
        }
        self.solar_system = Some(system);
        self.planet_guide = None;
        self.moon_camera = None;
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
            let day = solar::scene_day(time);
            let camera = if matches!(id, solar::EARTH | solar::MOON) {
                camera
            } else {
                let axes = body.surface_axes(day);
                solar::world::reorient(camera, |v| axes.to_space(v))
            };
            let system = solar::System::departing(
                body,
                camera,
                response.rect,
                now,
                day,
                self.trajectory.clone(),
            );
            self.show_solar_system(system, &response.ctx);
        }
    }

    pub(super) fn show_sky_object(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        frame: &gpu::Frame,
    ) {
        let rect = response.rect;
        if self.paint_hubble(ui, response, frame).is_some() || !preview_hovered(ui, rect) {
            return;
        }
        let Some(target) = ui
            .ctx()
            .pointer_hover_pos()
            .and_then(|pointer| gpu::sky_object_at(frame, rect, pointer))
        else {
            return;
        };
        egui::Tooltip::always_open(
            ui.ctx().clone(),
            ui.layer_id(),
            egui::Id::unique("sky-object-name"),
            egui::PopupAnchor::Pointer,
        )
        .show(|ui| match target {
            gpu::SkyObject::Body(name) => {
                ui.label(name);
                ui.label(match name {
                    "Earth" => "Click to return",
                    "Sun" => "Click to explore the Solar System",
                    _ => "Click to explore",
                });
            }
            gpu::SkyObject::Star(star) => gpu::star_name(ui, star),
        });
        if let gpu::SkyObject::Body(name) = target
            && response.clicked()
        {
            match name {
                "Sun" => self.open_solar_system(solar::SUN, ui.ctx()),
                "Moon" => self.select_solar_target(solar::MOON, ui.ctx()),
                _ => {
                    if let Some(body) = solar::satellites(solar::SUN).find(|body| body.name == name)
                    {
                        self.select_solar_target(body.id, ui.ctx());
                    }
                }
            }
        }
    }

    fn hubble_position(
        &mut self,
        ctx: &egui::Context,
        rect: egui::Rect,
        frame: &gpu::Frame,
    ) -> Option<egui::Pos2> {
        self.spacecraft.poll(ctx, &self.downloader.assets_dir);
        let tracks = self.spacecraft.tracks.as_ref()?;
        let day = solar::scene_day(frame.sky.as_ref()?.time);
        let code = solar::missions::HUBBLE;
        let offset = solar::missions::hubble_km(tracks.get(&code)?, day)?;
        let fixed = solar::body(solar::EARTH)?
            .surface_axes(day)
            .to_surface(offset);
        hubble_projection(&frame.camera, rect, fixed)
    }

    fn paint_hubble(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        frame: &gpu::Frame,
    ) -> Option<()> {
        if !self.hubble_selected
            || frame.moon_view
            || !frame.show_sky
            || frame.camera.globe_blend() < 0.99
        {
            return None;
        }
        let rect = response.rect;
        let p = self.hubble_position(ui.ctx(), rect, frame)?;
        let painter = ui.painter_at(rect);
        let color = egui::Color32::from_rgb(118, 232, 229);
        painter.circle_filled(p, 5., egui::Color32::BLACK);
        painter.circle_stroke(p, 4., egui::Stroke::new(1.5, color));
        let text = painter.layout_no_wrap("Hubble".into(), egui::FontId::proportional(12.), color);
        let anchor = p + egui::vec2(9., -text.size().y / 2.);
        let hit = egui::Rect::from_min_size(anchor, text.size()).expand(3.);
        painter.rect_filled(hit, 3., egui::Color32::from_black_alpha(185));
        painter.galley(anchor, text, color);
        let pointer = response.hover_pos()?;
        if pointer.distance(p) > 8. && !hit.contains(pointer) {
            return None;
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if response.clicked() {
            let m = solar::missions::MISSIONS
                .iter()
                .find(|m| m.code == solar::missions::HUBBLE)?;
            self.heliocentric_system(ui.ctx()).select_mission(m);
            ui.ctx().request_repaint();
        }
        Some(())
    }

    pub(super) fn paint_tranquility_base(&mut self, ui: &egui::Ui, response: &egui::Response) {
        use little_clip_core::geography::basemap::perspective::Perspective;
        let Some(camera) = self.moon_camera else {
            return;
        };
        let [lat, lon] = solar::missions::TRANQUILITY_BASE;
        let rect = response.rect;
        let pose = Perspective::new(&camera, rect.size().into(), map_camera::MOON_RADIUS_M);
        let height = self.tiles.lunar_height_at(lat, lon).unwrap_or_default();
        let Some(pixel) = pose.project(lat, lon, height) else {
            return;
        };
        let point = rect.min + egui::Vec2::from(pixel);
        if !rect.contains(point) {
            return;
        }
        let radius = (4.6 / pose.meters_per_pixel().unwrap_or(f64::INFINITY)) as f32;
        let resolved = radius >= 3.
            && self.paint_lander(
                ui,
                rect,
                gpu::spacecraft::Surface::tranquility(pose, height),
            );
        let painter = ui.painter_at(rect);
        let tint = egui::Color32::from_rgb(255, 215, 132);
        if !resolved {
            painter.circle_filled(point, 5., egui::Color32::BLACK);
            painter.circle_stroke(point, 4., egui::Stroke::new(1.6, tint));
        }
        let mut hit = egui::Rect::from_center_size(point, egui::Vec2::splat(2. * radius.max(10.)));
        if radius < 25. || response.hover_pos().is_some_and(|p| hit.contains(p)) {
            let text = painter.layout_no_wrap(
                "Apollo 11 · Eagle".into(),
                egui::FontId::proportional(13.),
                tint,
            );
            let anchor = point + egui::vec2(radius.max(4.) + 7., -text.size().y / 2.);
            let label = egui::Rect::from_min_size(anchor, text.size()).expand(4.);
            painter.rect_filled(label, 4., egui::Color32::from_black_alpha(195));
            painter.galley(anchor, text, tint);
            hit = hit.union(label);
        }
        if response.hover_pos().is_some_and(|p| hit.contains(p)) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if response.clicked()
                || (camera.zoom >= little_clip_core::geography::basemap::MAX_MAP_ZOOM
                    && map_camera::scroll_zoom(response) > 1.)
            {
                self.heliocentric_system(ui.ctx())
                    .select_mission(&solar::missions::EAGLE);
                ui.ctx().request_repaint();
            }
        }
    }

    fn paint_lander(
        &mut self,
        ui: &egui::Ui,
        rect: egui::Rect,
        surface: gpu::spacecraft::Surface,
    ) -> bool {
        let Some(model) = self
            .spacecraft
            .model
            .get(ui.ctx(), &self.downloader.assets_dir, "eagle")
        else {
            return false;
        };
        let view = gpu::spacecraft::View {
            landed: true,
            surface: Some(surface),
            angles: [0.; 2],
            pan: egui::Vec2::ZERO,
            zoom: 1.,
        };
        gpu::spacecraft::paint(ui, rect, model, view).is_ok()
    }

    fn arrive_at_world(
        &mut self,
        selection: solar::Selection,
        time: DateTime<Utc>,
        ctx: &egui::Context,
    ) {
        if let solar::Selection::MissionDate(date) = selection {
            self.timeline.jump_to(date);
            ctx.request_repaint();
            return;
        }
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
                        let axes = world.body.surface_axes(solar::scene_day(time));
                        world.camera = solar::world::reorient(camera, |v| axes.to_surface(v));
                    }
                }
            }
        }
    }

    pub(super) fn select_solar_target(&mut self, id: solar::Id, ctx: &egui::Context) {
        self.return_to_map();
        self.planet_guide = solar::PlanetGuide::new(id);
        self.moon_camera = (id == solar::MOON).then(map_camera::lunar_camera);
        self.world = solar::body(id)
            .filter(|body| body.id != solar::EARTH)
            .map(solar::world::World::new);
        self.tiles.suspend();
        ctx.request_repaint();
    }
}

// Use the Earth's own projection, including the limb test for a satellite
// that can remain visible just beyond the disk.
fn hubble_projection(
    camera: &GlobeCamera,
    rect: egui::Rect,
    offset_km: [f64; 3],
) -> Option<egui::Pos2> {
    use little_clip_core::geography::basemap::perspective::{
        EARTH_RADIUS_M, Perspective, coordinates, unit,
    };
    let fixed = offset_km.map(|x| x * 1000. / EARTH_RADIUS_M);
    let pixel = if camera.orbit.active() {
        let pose = Perspective::new(camera, rect.size().into(), EARTH_RADIUS_M);
        let (lat, lon) = coordinates(fixed);
        let [x, y, z] = fixed;
        rect.min
            + egui::Vec2::from(pose.project(
                lat,
                lon,
                (x.hypot(y).hypot(z) - 1.) * EARTH_RADIUS_M,
            )?)
    } else {
        let (lat, lon) = (camera.center_lat, camera.center_lon);
        let basis = [unit(0., lon + 90.), unit(lat + 90., lon), unit(lat, lon)];
        let [x, y, z] = basis.map(|v| v.iter().zip(fixed).map(|(a, b)| a * b).sum::<f64>());
        if z < 0. && x.hypot(y) < 1. {
            return None;
        }
        rect.center()
            + egui::vec2(x as f32, -y as f32) * camera.scale_px(rect.width(), rect.height()) as f32
    };
    rect.contains(pixel).then_some(pixel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earth_occludes_only_the_far_side_of_hubbles_orbit() {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200., 800.));
        for tilt in [0., 12.] {
            let mut camera = GlobeCamera {
                center_lat: 0.,
                center_lon: 0.,
                ..Default::default()
            };
            camera.orbit.tilt = tilt;
            assert!(hubble_projection(&camera, rect, [6900., 0., 0.]).is_some());
            assert!(hubble_projection(&camera, rect, [-6900., 0., 0.]).is_none());
        }
    }
}
