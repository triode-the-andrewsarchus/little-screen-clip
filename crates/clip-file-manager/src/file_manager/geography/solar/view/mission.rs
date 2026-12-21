//! Inspection camera and chart marker for the spacecraft selected in Find.
use super::{Projection, STAR_JOBS, SUN, Selection, System, gpu, map_camera, probes};
use crate::file_manager::geography::solar::{info::Info, missions::Mission, spacecraft::Assets};
use clip_geography::solar::{MOON, missions::TRANQUILITY_BASE};
use egui::{self, Color32, Rect, Stroke, Vec2};
use little_clip_core::jobs::task::Task;
use std::ops::ControlFlow::{self, Break, Continue};
use std::{path::Path, time::Duration};

// At the top of the Moon map zoom range the 9 m footprint fills ~15% of the short side.
const HANDOFF: f32 = 0.17;
const PROBE_HANDOFF: f32 = 0.045;

pub(super) struct Inspector {
    mission: &'static Mission,
    job: Option<Task<Result<Assets, String>>>,
    assets: Option<Assets>,
    record: Option<egui::TextureHandle>,
    error: Option<String>,
    camera: gpu::spacecraft::View,
    photo: bool,
    chart: bool,
    chart_zoom: f64,
    follow: bool,
    check_epoch: bool,
    adjusted: bool,
    closed: bool,
}

pub(super) fn initial_camera(mission: &Mission) -> gpu::spacecraft::View {
    let zoom = match mission.model {
        "voyager" => 1.36,
        "webb" => 1.20,
        "parker" | "horizons" => 1.06,
        "eagle" => 0.98,
        _ => 0.89,
    };
    gpu::spacecraft::View {
        landed: mission.host() == Some(MOON),
        surface: None,
        angles: mission.view,
        zoom,
        pan: Vec2::ZERO,
    }
}

impl System {
    pub fn select_mission(&mut self, mission: &'static Mission) {
        self.prepare_star_focus();
        [self.yaw, self.elevation] = self.star_camera.return_to_solar([self.yaw, self.elevation]);
        self.fit_requested = false;
        self.mission = Some(Inspector {
            mission,
            job: None,
            assets: None,
            record: None,
            error: None,
            camera: initial_camera(mission),
            photo: false,
            chart: false,
            chart_zoom: 0.,
            follow: false,
            check_epoch: true,
            adjusted: false,
            closed: false,
        });
    }

    pub(super) fn inspect_mission(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        preview: super::timeline::Preview,
        stars: Option<&std::sync::Arc<super::sky::Assets>>,
        root: &Path,
    ) -> ControlFlow<Option<Selection>> {
        let Some(state) = &self.mission else {
            return Continue(());
        };
        if state.closed || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.mission = None;
            return Continue(());
        }
        if state.chart {
            return Continue(());
        }
        let rect = response.rect;
        if state.camera.landed {
            ui.painter_at(rect).rect_filled(rect, 0., Color32::BLACK);
        } else {
            let projection = self.projection(rect);
            let mut sky = self.backdrop(
                rect,
                projection,
                super::clock(preview.time, ui.input(|i| i.time)),
                stars.cloned(),
                false,
                0.,
            );
            sky.dust_chart = [0.; 4];
            self.paint_backdrop(ui, &ui.painter_at(rect), response, projection, &sky);
        }
        let day = self.star_camera.day;
        let Some(state) = &mut self.mission else {
            return Continue(());
        };
        state.show(ui, response, day, root);
        if let Some(date) = state.initial_date(day) {
            if state.chart {
                self.enter_probe_chart(rect, super::scene_day(date));
            }
            return Break(Some(Selection::MissionDate(date)));
        }
        if !state.chart {
            return Break(None);
        }
        if state.camera.landed {
            let [center_lat, center_lon] = TRANQUILITY_BASE;
            return Break(Some(Selection::Focus {
                id: MOON,
                camera: Some(super::GlobeCamera {
                    center_lat,
                    center_lon,
                    zoom: if state.camera.zoom <= HANDOFF {
                        little_clip_core::geography::basemap::MAX_MAP_ZOOM
                    } else {
                        32.
                    },
                    ..map_camera::lunar_camera()
                }),
            }));
        }
        self.enter_probe_chart(rect, day);
        ui.ctx().request_repaint();
        Break(None)
    }

    fn enter_probe_chart(&mut self, rect: Rect, day: f64) {
        let Some(mut state) = self.mission.take() else {
            return;
        };
        if let Some(point) = state
            .position(day)
            .and_then(|p| probes::relative(p, self.center, day))
        {
            if state.code() == clip_geography::solar::missions::HUBBLE {
                // View perpendicular to the radius so Earth cannot hide Hubble on entry.
                if let Some([x, y, _]) = state
                    .assets
                    .as_ref()
                    .and_then(|a| clip_geography::solar::missions::hubble_km(&a.track, day))
                {
                    self.yaw = -y.atan2(x);
                    self.elevation = 0.;
                }
            }
            self.locate_mission(rect, point, state.context_radius_km());
            state.chart_zoom = self.zoom;
            state.follow = true;
        } else if state.assets.is_none() && state.error.is_none() {
            state.chart = false;
        } else {
            state.closed = true;
        }
        self.mission = Some(state);
    }

    pub(super) fn follow_probe(&mut self, response: &egui::Response, day: f64) {
        let Some(state) = self.mission.as_mut().filter(|m| m.follow) else {
            return;
        };
        if response.dragged_by(egui::PointerButton::Primary)
            || self.star_camera.active()
            || self.flight.is_some()
        {
            state.follow = false;
            return;
        }
        if let Some(pos) = state
            .position(day)
            .and_then(|p| probes::relative(p, self.center, day))
        {
            let [x, y, _] = self.projection(response.rect).relative(pos);
            self.pan = [-x, -y];
        }
    }

    fn locate_mission(&mut self, rect: Rect, position: [f64; 3], radius_km: Option<f64>) {
        let [x, y, z] = position;
        let distance =
            radius_km.map_or_else(|| x.hypot(y).hypot(z).max(0.12), |km| km / self.unit_km());
        self.zoom = 1.;
        let projection = self.projection(rect);
        let pixels = f64::from(rect.size().min_elem()) * 0.34;
        self.zoom = (pixels / (distance * projection.scale))
            .clamp(super::MIN_ORBIT_ZOOM, super::MAX_ORBIT_ZOOM);
        // Distant probes can be well outside the normal chart even at minimum zoom.
        let [dx, dy, _] = projection.relative(position);
        self.pan = [-dx * self.zoom, -dy * self.zoom];
    }
}

impl Inspector {
    pub fn radius(&self, rect: Rect, zoom: f64) -> f32 {
        (rect.size().min_elem() * PROBE_HANDOFF * 0.5 * (zoom / self.chart_zoom) as f32)
            .clamp(5., 42.)
    }
    pub fn code(&self) -> i32 {
        self.mission.code
    }

    /// Searching a modern craft from a historic trajectory should still lead
    /// to a real position. Only adjust on entry, never while scrubbing.
    fn initial_date(&mut self, day: f64) -> Option<chrono::DateTime<chrono::Utc>> {
        let data = self.assets.as_ref()?;
        if !std::mem::take(&mut self.check_epoch)
            || data.track.is_empty()
            || self.position(day).is_some()
        {
            return None;
        }
        let now = chrono::Utc::now();
        let target = super::scene_day(now).clamp(data.track.first()?[0], data.track.last()?[0]);
        self.adjusted = true;
        chrono::DateTime::from_timestamp((946728000. + target * 86400.).round() as i64, 0)
    }

    pub fn approach(&mut self) {
        self.camera.zoom = 0.095;
    }

    fn context_radius_km(&self) -> Option<f64> {
        match self.mission.model {
            "hubble" => Some(13000.),
            "roman" | "webb" => Some(2_000_000.),
            _ => None,
        }
    }

    pub fn reset_model(&mut self) {
        self.chart = false;
        self.follow = false;
        self.camera = initial_camera(self.mission);
    }

    pub fn reload(&mut self) {
        if self.chart {
            return;
        }
        self.photo = false;
        self.error = None;
        self.job = None;
        self.assets = None;
        self.record = None;
    }

    fn poll(&mut self, ctx: &egui::Context, root: &Path) {
        if self.assets.is_some() || self.error.is_some() {
            return;
        }
        let job = self.job.get_or_insert_with(|| {
            let root = root.to_owned();
            let mission = self.mission;
            Task::start(&STAR_JOBS, Duration::from_secs(30), move |_| {
                Assets::load(&root, mission)
            })
        });
        let Some(result) = job.poll() else {
            ctx.request_repaint_after(Duration::from_millis(33));
            return;
        };
        self.job = None;
        match result {
            Ok(Ok(mut assets)) => {
                self.record = assets.photo.take().map(|image| {
                    ctx.load_texture("Voyager Golden Record", image, egui::TextureOptions::LINEAR)
                });
                self.assets = Some(assets);
            }
            Ok(Err(error)) => self.error = Some(error),
            Err(_) => self.error = Some("Model loading interrupted".into()),
        }
    }

    fn position(&self, day: f64) -> Option<[f64; 3]> {
        self.mission.position(&self.assets.as_ref()?.track, day)
    }

    fn navigate(&mut self, response: &egui::Response, rect: Rect) {
        let factor = map_camera::scroll_zoom(response) as f32;
        let camera = &mut self.camera;
        if response.double_clicked() {
            *camera = initial_camera(self.mission);
            return;
        }
        if factor != 1.
            && let Some(pointer) = response.hover_pos()
        {
            let old = camera.zoom;
            camera.zoom = (old * factor).min(16.);
            let offset = pointer - rect.center();
            camera.pan = offset + (camera.pan - offset) * (camera.zoom / old);
        }
        // Retry the handoff when a pending model finishes loading, even
        // if the user stopped scrolling before its track was available.
        if camera.zoom
            <= if camera.landed {
                HANDOFF
            } else {
                PROBE_HANDOFF
            }
            && (camera.landed || self.assets.is_some() || self.error.is_some())
        {
            self.chart = true;
            response.ctx.request_repaint();
        }
        let delta = response.drag_delta();
        if response.dragged_by(egui::PointerButton::Secondary)
            || response.ctx.input(|i| i.modifiers.shift)
        {
            camera.pan += delta;
        } else {
            camera.angles[0] -= delta.x * 0.009;
            let minimum = if camera.landed { 0.015 } else { -1.57 };
            camera.angles[1] = (camera.angles[1] + delta.y * 0.009).clamp(minimum, 1.57);
        }
    }

    fn show(&mut self, ui: &egui::Ui, response: &egui::Response, day: f64, root: &Path) {
        self.poll(ui.ctx(), root);
        let rect = response.rect;
        let mut canvas = rect;
        canvas.min.x += ((rect.width() - 24.) * 0.29)
            .clamp(228., 342.)
            .min(rect.width() * 0.42);
        if self.photo
            && let Some(photo) = &self.record
        {
            let side = canvas.size().min_elem() * 0.91;
            ui.painter_at(canvas).image(
                photo.id(),
                Rect::from_center_size(canvas.center(), Vec2::splat(side)),
                Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::WHITE,
            );
        } else {
            self.navigate(response, canvas);
            let mut view = self.camera;
            if view.landed {
                // Continue the terrain behind the translucent info panel while
                // keeping the lander and pointer zoom centered in the clear area.
                let approach = ((view.zoom - HANDOFF) / 0.32).clamp(0., 1.);
                view.angles[0] *= approach;
                view.angles[1] = 1.57 + (view.angles[1] - 1.57) * approach;
                view.pan =
                    (view.pan + canvas.center().to_vec2() - rect.center().to_vec2()) * approach;
                view.zoom *=
                    1. + approach * (canvas.size().min_elem() / rect.size().min_elem() - 1.);
                canvas = rect;
            } else if view.zoom < 0.45 {
                let t = ((view.zoom - PROBE_HANDOFF) / (0.45 - PROBE_HANDOFF)).clamp(0., 1.);
                view.pan = (view.pan + (canvas.center() - rect.center())) * t;
                canvas = rect;
            }
            if let Some(assets) = &self.assets
                && let Err(e) = gpu::spacecraft::paint(ui, canvas, assets.model.clone(), view)
            {
                self.error = Some(e);
            }
        }
        if self.camera.zoom < 0.36 && !self.photo && self.error.is_none() {
            return;
        }
        let info = self.info(day);
        info.show(
            ui.ctx(),
            rect,
            |_| {},
            |ui| {
                self.photo_control(ui);
                self.controls(ui, day);
            },
        );
    }

    fn info(&self, day: f64) -> Info {
        let m = self.mission;
        let mut rows = vec![
            ("Launch", m.launch.into()),
            ("Mission", m.destination.into()),
        ];
        if self.adjusted {
            rows.push(("Timeline", "Moved into mission coverage".into()));
        }
        if self.camera.landed {
            let [lat, lon] = TRANQUILITY_BASE;
            rows.push(("Landing site", format!("{lat:.5}° N, {lon:.5}° E")));
        } else if let Some([x, y, z]) = self.position(day) {
            if m.host().is_some() {
                rows.push(("Low Earth orbit", "Modeled · JPL elements".into()));
            } else {
                rows.push(("From Sun", format!("{:.3} AU", x.hypot(y).hypot(z))));
                rows.push(("Position", "JPL Horizons · sampled".into()));
            }
        } else if self.assets.is_some() {
            rows.push(("Chart marker", "Outside mission coverage".into()));
        }
        Info {
            title: m.name.into(),
            subtitle: if self.camera.landed {
                "Tranquility Base   ·   20 July 1969"
            } else if self.photo {
                "Voyager Golden Record"
            } else {
                "Spacecraft   ·   3D model"
            }
            .into(),
            text: m.story.into(),
            rows,
            credit: if self.camera.landed {
                format!(
                    "{}\nModeled lunar terrain and landing-day lighting. Site coordinates from NASA LRO.",
                    m.credit
                )
            } else {
                format!(
                    "{}\nIllustrative lighting and orientation. Horizons tracks include predictions.",
                    m.credit
                )
            },
            ..Default::default()
        }
    }

    fn photo_control(&mut self, ui: &mut egui::Ui) {
        if let Some(photo) = &self.record {
            ui.horizontal(|ui| {
                let thumb = egui::Image::new((photo.id(), Vec2::splat(66.)));
                let clicked = ui
                    .add(egui::Button::image(thumb))
                    .on_hover_text("Voyager Golden Record · NASA / JPL")
                    .clicked();
                let label = if self.photo {
                    "Back to model"
                } else {
                    "Golden Record"
                };
                if ui.button(label).clicked() || clicked {
                    self.photo = !self.photo;
                }
            });
            ui.small("Gold-plated copper · 30 cm · NASA / JPL");
            ui.add_space(6.);
        }
    }

    fn controls(&mut self, ui: &mut egui::Ui, day: f64) {
        ui.add_space(8.);
        if let Some(error) = &self.error {
            ui.label("Download Spacecraft and telescopes from Assets & Licenses → Astronomy.")
                .on_hover_text(error);
            if ui.button("Retry").clicked() {
                self.reload();
            }
        } else if self.assets.is_none() {
            ui.spinner();
        } else if !self.photo {
            ui.small("Drag to rotate · Scroll to zoom · Shift-drag to pan");
            if ui.button("Reset view").clicked() {
                self.camera = initial_camera(self.mission);
            }
        }
        ui.horizontal_wrapped(|ui| {
            if self.camera.landed {
                self.chart |= ui.button("View site on Moon").clicked();
            } else if self.position(day).is_some() && ui.button("Locate on chart").clicked() {
                self.photo = false;
                self.chart = true;
            }
            if ui.button("Return to chart").clicked() {
                self.closed = true;
            }
        });
    }

    pub fn marker(
        &mut self,
        ui: &egui::Ui,
        rect: Rect,
        projection: Projection,
        layout: &super::OrbitLayout<'_>,
        center: i32,
        zoom: f64,
    ) {
        let day = layout.day;
        let color = Color32::from_rgb(118, 232, 229);
        let painter = ui.painter_at(rect);
        let location = self
            .position(day)
            .and_then(|p| probes::relative(p, center, day));
        if let Some(point) = location {
            if let Some(data) = &self.assets
                && center == SUN
                && self.mission.host().is_none()
                && data.track.first().is_some_and(|r| r[0] < day)
            {
                let step = data.track.len().div_ceil(2000);
                let points = data
                    .track
                    .iter()
                    .step_by(step)
                    .take_while(|r| r[0] < day)
                    .map(|r| projection.project([r[1], r[2], r[3]]).0)
                    .chain([projection.project(point).0])
                    .collect();
                painter.add(egui::Shape::line(
                    points,
                    Stroke::new(1.3, color.gamma_multiply(0.75)),
                ));
            }
            let (p, depth) = projection.project(point);
            if rect.contains(p) && !probes::occulted(p, depth, &layout.marks) {
                let radius = self.radius(rect, zoom);
                if radius > 6.
                    && let Some(data) = &self.assets
                {
                    probes::symbol(ui, rect, p, data.model.clone(), self.camera, radius);
                } else {
                    painter.circle_stroke(p, 8., Stroke::new(1.6, color));
                }
            }
        }
        egui::Area::new(egui::Id::unique("mission-chart"))
            .fixed_pos(rect.left_top() + egui::vec2(12., 12.))
            .movable(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.strong(self.mission.name);
                    if location.is_none() {
                        ui.small("Outside mission coverage");
                    } else if self.mission.host().is_some() {
                        ui.small("Modeled low Earth orbit · JPL elements");
                    } else {
                        ui.small("Sampled JPL track · includes predictions");
                    }
                    ui.horizontal(|ui| {
                        if ui.button("3D model").clicked() {
                            self.reset_model();
                        }
                        if ui.button("Dismiss").clicked() {
                            self.closed = true;
                        }
                    });
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wheel_releases_eagle_into_the_lunar_map() {
        use clip_geography::solar::missions::EAGLE;
        let ctx = egui::Context::default();
        let mut system = System::new(SUN);
        system.select_mission(&EAGLE);
        let state = system.mission.as_mut().unwrap();
        state.camera.zoom = HANDOFF * 1.01;
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(850., 600.));
        for delta in [0., -120.] {
            let input = egui::RawInput {
                screen_rect: Some(rect),
                events: vec![
                    egui::Event::PointerMoved(rect.center()),
                    clip_ui::test_support::scroll(egui::vec2(0., delta)),
                ],
                ..Default::default()
            };
            clip_ui::test_support::run_frame(&ctx, input, |ctx| {
                ctx.root_ui(|ui| {
                    let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
                    state.navigate(&response, rect);
                })
            });
        }
        assert!(state.chart && state.camera.zoom <= HANDOFF);
    }

    #[test]
    #[ignore = "requires installed spacecraft pack"]
    fn installed_spacecraft_handoffs_follow_the_selected_day() {
        use clip_geography::solar::missions::MISSIONS;
        let root = std::path::PathBuf::from(std::env::var_os("LITTLE_CLIP_STAR_FIXTURE").unwrap());
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280., 720.));
        let mut system = System::new(SUN);
        for m in MISSIONS.iter().filter(|m| m.code != MOON) {
            system.select_mission(m);
            let state = system.mission.as_mut().unwrap();
            state.assets = Some(Assets::load(&root, m).unwrap());
            let point = state.position(9849.5).unwrap();
            if m.code == clip_geography::solar::missions::HUBBLE {
                let date = state.initial_date(-5479.).expect("before launch");
                assert!(state.position(super::super::scene_day(date)).is_some());
                assert!(
                    state.initial_date(-5479.).is_none(),
                    "allow manual scrubbing"
                );
            }
            assert!(state.initial_date(9849.5).is_none());
            state.chart = true;
            system.enter_probe_chart(rect, 9849.5);
            assert!(system.mission.as_ref().unwrap().follow);
            assert!(
                system
                    .projection(rect)
                    .project(point)
                    .0
                    .distance(rect.center())
                    < 0.1,
                "{}",
                m.name
            );
        }
    }

    #[test]
    fn locate_centers_near_and_interstellar_probes() {
        let mut system = System::new(super::super::SUN);
        for size in [egui::vec2(1600., 800.), egui::vec2(500., 900.)] {
            let rect = Rect::from_min_size(egui::pos2(15., 45.), size);
            for point in [[0.05, 0., 0.], [1.01, 0., 0.], [-165., 24., 95.]] {
                system.locate_mission(rect, point, None);
                let (marker, _) = system.projection(rect).project(point);
                assert!(marker.distance(rect.center()) < 0.01);
            }
        }
    }
}
