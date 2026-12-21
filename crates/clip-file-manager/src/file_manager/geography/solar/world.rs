use super::{
    Body, BodyColor, Id, SUN, SurfaceAxes, assets, body, clock, satellites, scene_day, sunlight,
};
use crate::file_manager::geography::{gpu, map_camera, sky, sky_state::SkyState, timeline};
use eframe::egui::{self, Color32, FontId, Pos2, Rect};
use little_clip_core::{
    geography::basemap::{
        GlobeCamera,
        perspective::{Perspective, coordinates, sphere_distance, unit},
    },
    jobs::task::Task,
};
use std::{path::Path, sync::Arc, time::Duration};

pub(in crate::file_manager::geography) struct World {
    pub body: &'static Body,
    pub camera: GlobeCamera,
    pub venus_radar: bool,
    pub mars: super::mars::Terrain,
    guide: super::info::Panel,
    middle: map_camera::MiddleDrag,
    pub modeled_surface: bool,
    inspected: bool,
    job: Option<Task<Result<Option<assets::Assets>, String>>>,
    assets: Option<assets::Assets>,
    neighbors: Option<Task<()>>,
    neighbors_checked: bool,
    pub error: Option<String>,
}

impl World {
    pub fn new(body: &'static Body) -> Self {
        let mut camera = map_camera::lunar_camera();
        // Quaoar's outer ring spans 7.5 body radii. Even at minimum zoom
        // a low opening angle would clip the near side on a square canvas.
        (camera.center_lat, camera.zoom) = match body.id {
            2_050_000 => (88., little_clip_core::geography::basemap::MIN_MAP_ZOOM),
            2_136_108 => (30., 0.34),
            id if bands(id).is_empty() => (21., 1.),
            _ => (21., 0.42),
        };
        Self {
            body,
            camera,
            venus_radar: false,
            mars: Default::default(),
            middle: Default::default(),
            guide: Default::default(),
            modeled_surface: false,
            inspected: false,
            job: None,
            assets: None,
            neighbors: None,
            neighbors_checked: false,
            error: None,
        }
    }

    pub fn navigate(&mut self, response: &egui::Response) -> bool {
        map_camera::navigate(
            &mut self.camera,
            response,
            Some(radius_m(self.body)),
            &mut self.middle,
        )
    }

    pub fn reload(&mut self) {
        self.job = None;
        self.neighbors = None;
        self.neighbors_checked = false;
        self.inspected = false;
        self.mars.reload();
        self.error = None;
    }

    pub fn poll(&mut self, ctx: &egui::Context, root: &Path, cache: &Arc<assets::MapCache>) {
        if let Some(result) = self.job.as_ref().and_then(Task::poll) {
            self.job = None;
            self.inspected = true;
            match result {
                Ok(Ok(assets)) => self.assets = assets,
                Ok(Err(error)) => self.error = Some(error),
                Err(error) => self.error = Some(format!("World asset worker: {error}")),
            }
        }
        if !self.inspected && self.job.is_none() {
            let root = root.to_owned();
            let id = self.body.id;
            let cache = Arc::clone(cache);
            self.job = Some(Task::start(
                super::super::super::geography_downloader::asset_workers(),
                Duration::from_secs(30),
                move |_| assets::Assets::load(&cache, &root, id),
            ));
        }
        if self.body.id == 499 {
            self.mars.poll(ctx, root, &self.camera);
        }
        self.poll_neighbors(root, cache);
        if self.job.is_some() || self.neighbors.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    fn poll_neighbors(&mut self, root: &Path, cache: &Arc<assets::MapCache>) {
        if self.neighbors.as_ref().and_then(Task::poll).is_some() {
            self.neighbors = None;
        }
        if self.neighbors_checked || !self.inspected {
            return;
        }
        self.neighbors_checked = true;
        let root = root.to_owned();
        let focused = self.body;
        let cache = Arc::clone(cache);
        self.neighbors = Some(Task::start(
            assets::preview_workers(),
            Duration::from_secs(30),
            move |cancel| {
                if let Some(parent) = focused.parent.filter(|id| *id != SUN) {
                    cache.load_map(&root, parent, false).ok();
                }
                if focused.id == SUN {
                    return;
                }
                for moon in satellites(focused.id)
                    .take_while(|_| !cancel.load(std::sync::atomic::Ordering::Relaxed))
                {
                    cache.load_map(&root, moon.id, true).ok();
                }
            },
        ));
    }

    pub fn pending(&self) -> bool {
        !self.inspected
    }

    pub fn installed(&self) -> bool {
        self.assets.as_ref().is_some_and(|assets| assets.preferred)
    }

    fn surface_frame(&mut self, response: &egui::Response, cache: &assets::MapCache) -> Frame {
        let rect = response.rect;
        self.mars
            .align_camera(&mut self.camera, rect.size().into(), radius_m(self.body));
        let mut frame = Frame::new(
            self.body,
            self.camera,
            rect.size().into(),
            self.texture()
                .or_else(|| cache.map(self.body.id, false))
                .or_else(|| cache.preview(self.body.id)),
        );
        self.modeled_surface = frame.material[0] != 0. && frame.texture.is_none();
        frame.venus_radar = self.venus_radar && frame.texture.is_some();
        frame.relief = self.mars.frame(response, &mut frame, &self.camera);
        frame.relief = frame.relief.or_else(|| self.assets.as_ref()?.shape.clone());
        frame
    }

    pub fn paint(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        preview: timeline::Preview,
        sky: &SkyState,
        cache: &Arc<assets::MapCache>,
    ) -> Result<Option<Id>, String> {
        let rect = response.rect;
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0, Color32::from_rgb(7, 10, 17));
        if sky.assets.is_none() && self.camera.globe_blend() > 0. {
            super::paint_stars(&painter, rect);
        }
        let mut frame = self.surface_frame(response, cache);
        let animation = ui.input(|input| input.time);
        let time = preview.time;
        let day = scene_day(time);
        let sun = frame.focus(self.body, day, sky.lighting);
        let layers = sky.magnetic_layers(self.body.id);
        frame.auroras = layers.auroras;
        frame.directional_light = preview.directional_light;
        if frame.map[2] > 0. {
            gpu::paint_world_clipped(ui, rect, rect, frame)?;
            return Ok(None);
        }
        let lights = Backdrop {
            solar_eye: solar_eye(self.body, day, frame.pose),
            dust_chart: [0.; 4],
            axes: frame.pose.axes.map(|axis| axis.map(|v| v as f32)),
            fov: frame.pose.half_fov(),
            sun,
            star_tint: None,
            binary: None,
            stellar: None,
            surface: [0.; 4],
            vega: false,
            spin: 0.,
            day,
            detail_cutoff: 100.0,
            star_target: None,
            directional_light: frame.directional_light,
            star_trail: preview.star_trail,
            clock: clock(time, animation),
            brightness: 1.0,
            sky_gain: 0.,
            assets: sky.assets.clone(),
            constellations: sky.constellations,
            catalog_points: preview.star_trail.abs() < 0.00008,
            star_eye: None,
            epoch: Default::default(),
            deep_stars: None,
        };
        let pose = frame.pose;
        let shape = frame.shape();
        let (neighbors, distant) = self.paint_bodies(ui, rect, frame, day, &lights, cache)?;
        if layers.field {
            super::magnetic::paint(ui, rect, self.body, &self.camera, day);
        }
        label_major_moons(&painter, &neighbors);
        if self.body.id == SUN {
            self.guide
                .star(ui.ctx(), rect, None, lights.assets.as_deref(), |_| {});
        }
        let target = pick_nearby(neighbors.iter().chain(&distant), pose, shape, response)
            .or_else(|| pick_sun(pose, shape, sun, response));
        if target.is_none() {
            let exposed = |point: Pos2| {
                let local = point - rect.center();
                foreground(pose, shape, local).1.is_none()
            };
            lights.hover_star(response, exposed);
        }
        Ok(target.filter(|_| response.clicked()))
    }

    fn paint_bodies(
        &self,
        ui: &egui::Ui,
        rect: Rect,
        frame: Frame,
        day: f64,
        lights: &Backdrop,
        cache: &Arc<assets::MapCache>,
    ) -> Result<(Vec<Nearby>, Vec<Nearby>), String> {
        let sun_visible = self.body.id == SUN
            || frame.pose.intersects_sphere(
                lights.sun.0.map(|v| f64::from(v) * 1e6),
                f64::from(lights.sun.1) * 1.65e6,
                0.0,
            );
        if sun_visible {
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }
        let mut neighbors = surroundings(self.body, frame.pose, rect, day);
        let mut distant = distant_planets(self.body, frame.pose, rect, day);
        if frame.shape().is_some() {
            for item in neighbors.iter_mut().chain(&mut distant) {
                item.occluded = foreground(frame.pose, frame.shape(), item.point - rect.center())
                    .1
                    .is_some_and(|d| d < item.depth);
            }
        }
        if self.neighbors.is_none() {
            cache.request_maps(
                ui.ctx(),
                true,
                distant
                    .iter()
                    .filter(|item| item.radius >= 2.5 && !item.occluded)
                    .map(|item| item.body.id),
            );
        }
        let view = NearbyView {
            pose: frame.pose,
            canvas: rect,
            viewport: rect,
            day: frame.day,
            directional_light: frame.directional_light,
        };
        gpu::paint_space(ui, rect, lights.clone())?;
        for planet in &distant {
            planet.paint(
                ui,
                &view,
                sunlight(planet.body, day).0,
                cache.preview(planet.body.id).as_ref(),
            )?;
        }
        paint_local_bodies(ui, rect, rect, frame, self.body, &neighbors, cache)?;
        Ok((neighbors, distant))
    }

    pub fn texture(&self) -> Option<sky::Texture> {
        self.assets.as_ref()?.texture.clone()
    }

    pub fn ephemeris(&self) -> Option<&[[f64; 3]]> {
        self.assets.as_ref()?.ephemeris.as_deref()
    }
}

fn paint_local_bodies(
    ui: &egui::Ui,
    canvas: Rect,
    viewport: Rect,
    frame: Frame,
    primary: &Body,
    neighbors: &[Nearby],
    cache: &assets::MapCache,
) -> Result<(), String> {
    let view = NearbyView {
        pose: frame.pose,
        canvas,
        viewport,
        day: frame.day,
        directional_light: frame.directional_light,
    };
    let sun = frame.sun;
    let paint_side = |behind| {
        for moon in neighbors.iter().filter(|moon| moon.behind == behind) {
            moon.paint(
                ui,
                &view,
                sun,
                cache
                    .map(moon.body.id, primary.parent != Some(moon.body.id))
                    .or_else(|| cache.preview(moon.body.id))
                    .as_ref(),
            )?;
        }
        Ok::<_, String>(())
    };
    paint_side(true)?;
    gpu::paint_world_clipped(ui, canvas, viewport, frame)?;
    paint_side(false)?;
    Ok(())
}

/// Carry both the surface target and screen right across a flight boundary.
/// Recomputing north from the target alone would roll the image on arrival.
pub(in crate::file_manager::geography) fn reorient(
    mut camera: GlobeCamera,
    rotate: impl Fn([f64; 3]) -> [f64; 3],
) -> GlobeCamera {
    let target = unit(camera.center_lat, camera.center_lon);
    let east = unit(0., camera.center_lon + 90.);
    let north = unit(camera.center_lat + 90., camera.center_lon);
    let (sin, cos) = camera.orbit.bearing.to_radians().sin_cos();
    let right = rotate(std::array::from_fn(|i| cos * east[i] - sin * north[i]));
    let (lat, lon) = coordinates(rotate(target));
    let dot = |axis: [f64; 3]| right.into_iter().zip(axis).map(|(a, b)| a * b).sum::<f64>();
    camera.center_lat = lat;
    camera.center_lon = lon;
    camera.orbit.bearing = (-dot(unit(lat + 90., lon)))
        .atan2(dot(unit(0., lon + 90.)))
        .to_degrees();
    camera
}

/// The lens used while an orthographic chart becomes a focused globe.
pub(super) struct Approach {
    pub body: &'static Body,
    pub camera: GlobeCamera,
    pub center: Pos2,
    pub radius: f64,
    pub progress: f64,
}

impl Approach {
    fn canvas(&self, viewport: Rect) -> Rect {
        Rect::from_center_size(
            self.center,
            viewport.size() + (self.center - viewport.center()).abs() * 2.0,
        )
    }

    pub(super) fn pose(&self, viewport: Rect) -> Perspective {
        let radius = radius_m(self.body);
        if self.progress >= 1.0 {
            return Perspective::new(&self.camera, viewport.size().into(), radius);
        }
        let mut camera = self.camera;
        camera.orbit.tilt *= self.progress;
        camera.orbit.bearing *= self.progress;
        camera.orbit.target_height_m *= self.progress;
        camera.orbit.eye_ground_m *= self.progress;
        let mut pose = Perspective::new(&camera, self.canvas(viewport).size().into(), radius);
        // Near-orthographic lens initially, converging to the exact focused
        // camera. Keep the planet's apparent radius independent of that change
        // so the moons move continuously as their depth becomes visible.
        let back = pose.axes[2];
        let focused_distance = pose
            .eye
            .iter()
            .zip(back)
            .map(|(v, axis)| v * axis)
            .sum::<f64>();
        let distance = 1.0 / ((1.0 - self.progress) / 8192.0 + self.progress / focused_distance);
        pose.eye = std::array::from_fn(|i| pose.eye[i] + back[i] * (distance - focused_distance));
        pose.focal = self.radius * (distance * distance - 1.0).sqrt();
        pose
    }

    pub fn paint(
        &self,
        ui: &egui::Ui,
        viewport: Rect,
        day: f64,
        cache: &assets::MapCache,
    ) -> Result<(), String> {
        let canvas = self.canvas(viewport);
        let pose = self.pose(viewport);
        let texture = cache
            .map(self.body.id, false)
            .or_else(|| cache.preview(self.body.id));
        let mut frame = Frame::from_pose(self.body, pose, texture);
        frame.set_day(self.body, day);
        frame.sun = sunlight(self.body, day).0;
        let neighbors = surroundings(self.body, pose, canvas, day);
        paint_local_bodies(ui, canvas, viewport, frame, self.body, &neighbors, cache)?;
        label_major_moons(&ui.painter_at(viewport), &neighbors);
        Ok(())
    }
}

fn label_major_moons(painter: &egui::Painter, bodies: &[Nearby]) {
    let mut majors: Vec<_> = bodies
        .iter()
        .filter(|body| body.major && !body.occluded)
        .collect();
    majors.sort_by(|a, b| b.radius.total_cmp(&a.radius));
    let mut occupied = Vec::new();
    for body in majors {
        body.label(painter, &mut occupied);
    }
}

struct Nearby {
    body: &'static Body,
    point: Pos2,
    radius: f32,
    position: [f64; 3],
    display_radius: f64,
    depth: f64,
    major: bool,
    behind: bool,
    occluded: bool,
}

struct NearbyView {
    pose: Perspective,
    canvas: Rect,
    viewport: Rect,
    day: f64,
    directional_light: f32,
}

impl Nearby {
    fn paint(
        &self,
        ui: &egui::Ui,
        view: &NearbyView,
        sun: [f32; 3],
        texture: Option<&sky::Texture>,
    ) -> Result<(), String> {
        let NearbyView {
            pose,
            canvas,
            viewport,
            day,
            directional_light,
        } = *view;
        if self.display_radius / self.depth * pose.focal < 2.0 && bands(self.body.id).is_empty() {
            ui.painter_at(canvas.intersect(viewport)).circle_filled(
                self.point,
                self.radius,
                self.body.color(),
            );
            return Ok(());
        }
        let mut frame = Frame::from_pose(self.body, pose, texture.cloned());
        frame.pose.eye =
            std::array::from_fn(|i| (pose.eye[i] - self.position[i]) / self.display_radius);
        frame.sun = sun;
        frame.set_day(self.body, day);
        frame.directional_light = directional_light;
        // Preserve the canvas ray projection while restricting shader work to
        // the object's possible silhouette, including the outer edge of its rings.
        let bound = visible_radius(self.body, self.display_radius);
        let clip = projected_bounds(pose, canvas, self.position, bound).intersect(viewport);
        if !clip.is_positive() {
            return Ok(());
        }
        gpu::paint_world_clipped(ui, canvas, clip, frame)
    }

    fn label(&self, painter: &egui::Painter, occupied: &mut Vec<Rect>) {
        let text = painter.layout_no_wrap(
            self.body.name.to_owned(),
            FontId::proportional(11.0),
            Color32::from_rgb(206, 217, 234),
        );
        let position = self.point + egui::vec2(self.radius + 4.0, -text.size().y * 0.5);
        let rect = Rect::from_min_size(position, text.size()).expand2(egui::vec2(3.0, 1.0));
        if painter.clip_rect().contains_rect(rect)
            && !occupied.iter().any(|used| used.intersects(rect))
        {
            occupied.push(rect);
            painter.rect_filled(rect, 2.0, Color32::from_black_alpha(180));
            painter.galley(position, text, Color32::WHITE);
        }
    }
}

fn projected_bounds(pose: Perspective, canvas: Rect, position: [f64; 3], radius: f64) -> Rect {
    let relative = std::array::from_fn::<_, 3, _>(|i| position[i] - pose.eye[i]);
    let [x, y, z] = pose
        .axes
        .map(|axis| axis.iter().zip(relative).map(|(a, b)| a * b).sum::<f64>());
    let depth = -z;
    if depth <= radius {
        return canvas;
    }
    // Extrema of x/depth and y/depth over the view-space bounding sphere.
    let range = |offset: f64| {
        let denominator = depth * depth - radius * radius;
        let delta = radius * (offset * offset + denominator).sqrt();
        [
            (offset * depth - delta) / denominator,
            (offset * depth + delta) / denominator,
        ]
        .map(|slope| (slope * pose.focal) as f32)
    };
    let [left, right] = range(x);
    let [top, bottom] = range(-y);
    Rect::from_min_max(
        canvas.center() + egui::vec2(left, top),
        canvas.center() + egui::vec2(right, bottom),
    )
    .expand(2.0)
    .intersect(canvas)
}

/// Use the same affine ray transform as the triaxial globe shader.
fn foreground(
    pose: Perspective,
    shape: Option<(SurfaceAxes, [f64; 3])>,
    offset: egui::Vec2,
) -> ([f64; 3], Option<f64>) {
    let [right, up, back] = pose.axes;
    let ray = std::array::from_fn::<_, 3, _>(|i| {
        (right[i] * f64::from(offset.x) - up[i] * f64::from(offset.y)) / pose.focal - back[i]
    });
    let norm = ray.iter().map(|v| v * v).sum::<f64>().sqrt();
    let ray = ray.map(|v| v / norm);
    let Some((surface, axes)) = shape else {
        return (ray, sphere_distance(pose.eye, ray, 1.));
    };
    let scaled = |p| {
        let local = surface.to_surface(p);
        std::array::from_fn::<_, 3, _>(|i| local[i] / axes[i])
    };
    let direction = scaled(ray);
    let k = direction.iter().map(|v| v * v).sum::<f64>().sqrt();
    let hit = sphere_distance(scaled(pose.eye), direction.map(|v| v / k), 1.);
    (ray, hit.map(|t| t / k))
}

fn pick_nearby<'a>(
    bodies: impl Iterator<Item = &'a Nearby>,
    pose: Perspective,
    shape: Option<(SurfaceAxes, [f64; 3])>,
    response: &egui::Response,
) -> Option<Id> {
    let pointer = response
        .hover_pos()
        .or_else(|| response.interact_pointer_pos())?;
    let (ray, front) = foreground(pose, shape, pointer - response.rect.center());
    let foreground = front.unwrap_or(f64::INFINITY);
    let hit = bodies
        .filter_map(|moon| {
            let eye = std::array::from_fn(|i| pose.eye[i] - moon.position[i]);
            let depth = sphere_distance(eye, ray, moon.display_radius).or_else(|| {
                (moon.radius < 6.0 && !moon.occluded && moon.point.distance(pointer) <= 6.0)
                    .then_some(moon.depth)
            })?;
            (depth < foreground).then_some((moon, depth))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))?
        .0;
    response.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    response.clone().on_hover_text_at_pointer(hit.body.name);
    Some(hit.body.id)
}

fn pick_sun(
    pose: Perspective,
    shape: Option<(SurfaceAxes, [f64; 3])>,
    sun: ([f32; 3], f32),
    response: &egui::Response,
) -> Option<Id> {
    let (direction, radius) = sun;
    if radius <= 0.0 {
        return None;
    }
    let pointer = response
        .hover_pos()
        .or_else(|| response.interact_pointer_pos())?;
    let point = pointer - response.rect.min;
    let center = pose.project_position(direction.map(|v| f64::from(v) * 1.0e7))?;
    let depth = -pose.axes[2]
        .iter()
        .zip(direction)
        .map(|(a, b)| a * f64::from(b))
        .sum::<f64>();
    let radius_px = (pose.focal * f64::from(radius) / depth.max(0.001)) as f32;
    if (point - egui::vec2(center[0], center[1])).length() > radius_px.max(5.0)
        || foreground(pose, shape, pointer - response.rect.center())
            .1
            .is_some()
    {
        return None;
    }
    response.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    response.clone().on_hover_text_at_pointer("Solar System");
    Some(SUN)
}

fn surroundings(primary: &Body, pose: Perspective, rect: Rect, day: f64) -> Vec<Nearby> {
    let moons = satellites(primary.id)
        .filter(|moon| moon.parent != Some(SUN))
        .map(|moon| (moon, moon.at(day)));
    let parent = primary
        .parent
        .and_then(body)
        .filter(|parent| parent.id != SUN)
        .map(|parent| (parent, primary.at(day).map(|x| -x)));
    let mut visible: Vec<_> = moons
        .chain(parent)
        .filter_map(|(moon, orbit)| project_moon(primary, moon, orbit, pose, rect))
        .collect();
    visible.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    visible
}

fn project_moon(
    primary: &Body,
    moon: &'static Body,
    orbit: [f64; 3],
    pose: Perspective,
    rect: Rect,
) -> Option<Nearby> {
    let primary_km = radius_m(primary) / 1000.0;
    let position = orbit.map(|v| v / primary_km);
    let display_radius = moon.radius.unwrap_or(3.0) / primary_km;
    project_body(
        moon,
        position,
        display_radius,
        major_moon(primary, moon),
        pose,
        rect,
    )
}

pub(super) fn major_moon(primary: &Body, moon: &Body) -> bool {
    primary.parent == Some(moon.id)
        || moon
            .radius
            .is_some_and(|radius| radius >= (radius_m(primary) * 1e-6).max(3.0))
}

pub(super) fn moon_marker_radius(physical: f32, major: bool) -> f32 {
    let minimum = if major { 1.9 } else { 0.9 };
    physical.max(minimum)
}

fn distant_planets(primary: &Body, pose: Perspective, rect: Rect, day: f64) -> Vec<Nearby> {
    if primary.id == SUN {
        return Vec::new();
    }
    let origin = super::position_au(primary, day);
    let mut planets: Vec<_> = satellites(SUN)
        .filter(|planet| {
            planet.kind() == super::Kind::Planet
                && planet.id != primary.id
                && Some(planet.id) != primary.parent
        })
        .filter_map(|planet| {
            let target = super::position_au(planet, day);
            let delta: [f64; 3] = std::array::from_fn(|i| target[i] - origin[i]);
            let au = delta.iter().map(|v| v * v).sum::<f64>().sqrt();
            let angular = (planet.radius? / (super::AU_KM * au) * 120.0).min(0.045);
            let sky_distance = 1e6;
            let position = delta.map(|v| v * sky_distance / au);
            project_body(planet, position, angular * sky_distance, false, pose, rect)
        })
        .collect();
    planets.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    planets
}

fn project_body(
    body: &'static Body,
    position: [f64; 3],
    display_radius: f64,
    major: bool,
    pose: Perspective,
    rect: Rect,
) -> Option<Nearby> {
    let offset = pose.project_position(position)?;
    let point = rect.min + egui::vec2(offset[0], offset[1]);
    let ray = std::array::from_fn(|i| position[i] - pose.eye[i]);
    let depth = ray.iter().map(|v| v * v).sum::<f64>().sqrt();
    let ray = ray.map(|v| v / depth);
    let radius = (pose.focal * display_radius / depth) as f32;
    if !pose.intersects_sphere(position, visible_radius(body, display_radius), 2.0) {
        return None;
    }
    let occluded = sphere_distance(pose.eye, ray, 1.0).is_some_and(|t| t < depth);
    let behind = pose.axes[2]
        .iter()
        .zip(position)
        .map(|(a, b)| a * b)
        .sum::<f64>()
        < 0.0;
    Some(Nearby {
        body,
        point,
        radius: moon_marker_radius(radius, major),
        position,
        display_radius,
        depth,
        major,
        behind,
        occluded,
    })
}

fn visible_radius(body: &Body, display_radius: f64) -> f64 {
    display_radius * f64::from(outer_radius_factor(body))
}

pub(super) fn outer_radius_factor(body: &Body) -> f32 {
    let halo = body
        .axis_ratios()
        .into_iter()
        .fold(effect_radius(body.id), |r, a| r.max(a as f32))
        .max(atmosphere(body.id).map_or(1.0, |air| 1.0 + air.depth_km / air.radius_km));
    bands(body.id).last().map_or(halo, |band| {
        halo.max(band[1] / (radius_m(body) / 1000.0) as f32)
    })
}

// Rendering bounds for enhanced emissions and jets, in body radii.
pub(in crate::file_manager::geography) fn effect_radius(id: Id) -> f32 {
    match id {
        199 => 3.6,
        501 => 1.23,
        502 => 1.16,
        503 => 1.09,
        602 => 2.35,
        _ => 1.,
    }
}

pub(in crate::file_manager::geography) struct Atmosphere {
    pub radius_km: f32,
    pub depth_km: f32,
}

pub(in crate::file_manager::geography) fn atmosphere(id: Id) -> Option<Atmosphere> {
    // Same outer boundary for ray integration, culling and approach. On Venus
    // the opaque 3D disk represents the clouds at ~68 km, not the radar map.
    let depth_km = match id {
        299 => 32.,
        399 => 96.,
        499 => 80.,
        606 => 600.,
        801 => 36.,
        999 => 235.,
        _ => return None,
    };
    let radius_km = super::body(id)?.radius? as f32 + if id == 299 { 68. } else { 0. };
    Some(Atmosphere {
        radius_km,
        depth_km,
    })
}

fn radius_m(body: &Body) -> f64 {
    body.radius.unwrap_or(5.0) * 1000.0
}

#[derive(Clone, Copy)]
pub(in crate::file_manager::geography) struct BinaryScene {
    pub focus: sky::binary::Focus,
    /// Local inertial rays in AU, indexed A/B. Keep distance for occultation.
    pub rays: [[f32; 3]; 2],
    pub center: [f32; 3],
    pub angular: [f32; 2],
}

impl BinaryScene {
    pub fn near(&self) -> usize {
        let depth = self
            .rays
            .map(|ray| ray.into_iter().map(|v| v * v).sum::<f32>());
        usize::from(depth[1] < depth[0])
    }

    pub fn direction(&self, i: usize) -> [f32; 3] {
        let [x, y, z] = self.rays[i];
        let r = x.hypot(y).hypot(z).max(1e-20);
        [x, 0.917482 * y + 0.397777 * z, -0.397777 * y + 0.917482 * z].map(|v| v / r)
    }
}

pub(super) fn solar_eye(body: &Body, day: f64, pose: Perspective) -> [f32; 3] {
    let center = super::position_au(body, day);
    let radius_au = pose.radius_m / (1000. * super::AU_KM);
    std::array::from_fn(|i| (center[i] + pose.eye[i] * radius_au) as f32)
}

#[derive(Clone)]
pub(in crate::file_manager::geography) struct Backdrop {
    pub dust_chart: [f32; 4],
    pub solar_eye: [f32; 3],
    pub axes: [[f32; 3]; 3],
    pub fov: [f32; 2],
    pub sun: ([f32; 3], f32),
    pub star_tint: Option<[f32; 3]>,
    pub spin: f32,
    pub surface: [f32; 4],
    pub vega: bool,
    pub binary: Option<BinaryScene>,
    pub stellar: Option<sky::stellar::Scene>,
    pub day: f64,
    pub detail_cutoff: f32,
    pub star_target: Option<([f32; 4], [f32; 3])>,
    pub directional_light: f32,
    pub star_trail: f32,
    pub clock: [f32; 2],
    pub brightness: f32,
    pub sky_gain: f32,
    pub assets: Option<std::sync::Arc<sky::Assets>>,
    pub constellations: bool,
    pub catalog_points: bool,
    pub epoch: sky::cosmos::Epoch,
    pub star_eye: Option<[f32; 3]>,
    pub deep_stars: Option<Arc<[[f32; 8]]>>,
}

impl Backdrop {
    pub(super) fn sun_ray(&self) -> Option<[f32; 3]> {
        let eye = self.star_eye?;
        Some(std::array::from_fn(|i| self.epoch.sun[i] - eye[i]))
    }

    pub(super) fn object_ray(&self, object: &sky::deep_sky::Object) -> [f32; 3] {
        let shift = self.epoch.shift(object);
        let eye = self
            .star_eye
            .map(|v| std::array::from_fn(|i| v[i] - shift[i]));
        gpu::star_direction(object.direction(), Some(object.pc), eye)
    }

    pub(in crate::file_manager::geography) fn inertial_axes(&self) -> [[f32; 3]; 3] {
        self.axes.map(to_inertial)
    }

    pub(in crate::file_manager::geography) fn sun_inertial(&self) -> [f32; 3] {
        to_inertial(self.sun.0)
    }

    pub(in crate::file_manager::geography) fn sky_opacity(&self) -> f32 {
        ((850. - self.distance_pc()) / 760.).clamp(0., 1.)
    }

    pub(in crate::file_manager::geography) fn distance_pc(&self) -> f32 {
        self.star_eye.map_or(0., |[x, y, z]| x.hypot(y).hypot(z))
    }

    pub(in crate::file_manager::geography) fn star_exposure(&self) -> f32 {
        let aperture = self.fov[0].min(self.fov[1]);
        2.2 * (0.60 / aperture).max(1.0).powi(3).min(500_000.0)
    }

    pub(in crate::file_manager::geography) fn star_view(&self, rect: Rect) -> gpu::StarView {
        gpu::StarView {
            axes: self.inertial_axes(),
            focal: rect.width() / (2.0 * self.fov[0]),
        }
    }

    pub(super) fn hover_star(&self, response: &egui::Response, exposed: impl Fn(Pos2) -> bool) {
        let Some(pointer) = response.hover_pos().filter(|point| exposed(*point)) else {
            return;
        };
        let Some(catalog) = self.assets.as_deref().and_then(sky::Assets::star_catalog) else {
            return;
        };
        if let Some(star) =
            self.star_view(response.rect)
                .pick(catalog, response.rect, pointer, exposed)
        {
            egui::Tooltip::for_widget(response)
                .at_pointer()
                .show(|ui| gpu::star_name(ui, star));
        }
    }
}

pub(super) fn to_inertial([x, y, z]: [f32; 3]) -> [f32; 3] {
    [x, 0.917482 * y - 0.397777 * z, 0.397777 * y + 0.917482 * z]
}

pub(in crate::file_manager::geography) struct Frame {
    pub id: Id,
    pub pose: Perspective,
    pub color: [f32; 3],
    pub material: [f32; 4],
    pub texture: Option<sky::Texture>,
    pub bands: &'static [[f32; 4]],
    pub gas: bool,
    pub venus_radar: bool,
    pub relief: Option<super::mars::Relief>,
    pub sun: [f32; 3],
    pub day: f64,
    pub surface: SurfaceAxes,
    pub map: [f32; 4],
    pub lighting: bool,
    pub auroras: bool,
    pub animation_seconds: f32,
    pub ratios: [f64; 3],
    pub directional_light: f32,
}

impl Frame {
    fn shape(&self) -> Option<(SurfaceAxes, [f64; 3])> {
        (self.ratios != [1.; 3]).then_some((self.surface, self.ratios))
    }

    pub fn new(
        body: &Body,
        camera: GlobeCamera,
        size: [f32; 2],
        texture: Option<sky::Texture>,
    ) -> Self {
        let mut frame = Self::from_pose(
            body,
            Perspective::new(&camera, size, radius_m(body)),
            texture,
        );
        if camera.globe_blend() == 0. {
            let [width, height] = size;
            // Match the Earth camera's wrapped local equirectangular projection.
            frame.map = [
                camera.center_lon.to_radians(),
                camera.center_lat.to_radians(),
                std::f64::consts::PI * f64::from(width) / camera.world_width_px(width, height),
                f64::from(height) / (2. * camera.scale_px(width, height)),
            ]
            .map(|n| n as f32);
        }
        frame
    }

    pub(super) fn set_day(&mut self, body: &Body, day: f64) {
        self.day = day;
        self.surface = body.surface_axes(day);
    }

    pub(in crate::file_manager::geography) fn focus(
        &mut self,
        body: &Body,
        day: f64,
        lighting: bool,
    ) -> ([f32; 3], f32) {
        self.set_day(body, day);
        self.lighting = lighting;
        let sun = sunlight(body, day);
        self.sun = sun.0;
        if self.ratios != [1.; 3] {
            // Anchor the lens to the actual radial surface, including at the
            // ends of the long axis. Keep the far-field framing centered.
            let dot =
                |a: [f64; 3], b: [f64; 3]| a.into_iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
            let [_, _, back] = self.pose.axes;
            let distance = dot(self.pose.eye, back);
            let target = std::array::from_fn(|i| self.pose.eye[i] - back[i] * distance);
            let z = (1. - dot(target, target)).max(0.).sqrt();
            let radial: [f64; 3] = std::array::from_fn(|i| target[i] + z * back[i]);
            let scaled = std::array::from_fn(|i| radial[i] / self.ratios[i]);
            let offset = if let Some(shape) = &self.relief {
                let (lat, lon) = coordinates(radial);
                shape.height(lat, lon) / self.pose.radius_m
            } else {
                1. / dot(scaled, scaled).sqrt() - 1.
            };
            let weight = (3. - distance).clamp(0., 1.);
            self.pose.eye = std::array::from_fn(|i| self.pose.eye[i] + weight * radial[i] * offset);
            let outside = if let Some(shape) = &self.relief {
                let (lat, lon) = coordinates(self.pose.eye);
                (1.000004 + shape.height(lat, lon) / self.pose.radius_m)
                    / dot(self.pose.eye, self.pose.eye).sqrt()
            } else {
                let scaled = std::array::from_fn(|i| self.pose.eye[i] / self.ratios[i]);
                1.000004 / dot(scaled, scaled).sqrt()
            }
            .max(1.);
            self.pose.eye = self.pose.eye.map(|v| v * outside);
        }
        self.pose.eye = self.surface.to_space(self.pose.eye);
        self.pose.axes = self.pose.axes.map(|axis| self.surface.to_space(axis));
        sun
    }

    fn from_pose(body: &Body, mut pose: Perspective, texture: Option<sky::Texture>) -> Self {
        let color = body.color().to_array();
        pose.radius_m = radius_m(body);
        Self {
            id: body.id,
            pose,
            color: [color[0], color[1], color[2]].map(|value| value as f32 / 255.0),
            material: super::surface::model(body),
            texture,
            bands: bands(body.id),
            venus_radar: false,
            relief: None,
            gas: matches!(body.id, 599 | 699 | 799 | 899),
            sun: [0.811, 0.324, 0.487],
            day: 0.0,
            surface: SurfaceAxes::IDENTITY,
            map: [0.; 4],
            lighting: true,
            auroras: true,
            animation_seconds: 0.0,
            ratios: body.axis_ratios(),
            directional_light: 1.0,
        }
    }
}

// Inner and outer radii (km), representative normal optical depth, and
// full thickness (km). Zero thickness denotes an unresolved sheet. The
// source tables and uncertain parameters are in docs/examples/solar-system.
pub(in crate::file_manager::geography) fn bands(id: Id) -> &'static [[f32; 4]] {
    static RINGS: std::sync::LazyLock<std::collections::HashMap<Id, Vec<[f32; 4]>>> =
        std::sync::LazyLock::new(|| {
            serde_json::from_str(include_str!("rings.json")).expect("embedded ring profiles")
        });
    RINGS.get(&id).map_or(&[], Vec::as_slice)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optical_profiles_fit_the_shader_and_cover_the_known_systems() {
        for id in [599, 699, 799, 899, 2_050_000, 2_136_108] {
            let table = bands(id);
            assert!((1..=16).contains(&table.len()));
            assert!(table.windows(2).all(|pair| pair[0][1] <= pair[1][1]));
            for &[inner, outer, tau, height] in table {
                assert!(inner > body(id).unwrap().radius.unwrap() as f32);
                assert!(outer > inner && tau > 0. && height >= 0.);
            }
        }
        assert_eq!(bands(799).len(), 13);
        assert_eq!(bands(699)[1][3], 0.01);
        assert_eq!(bands(599)[0][3], 10000.);
        assert!(bands(599).iter().all(|b| b[2] < 0.00001));
        assert!(
            bands(699)
                .iter()
                .all(|b| b[0] >= 133745. || b[1] <= 133423.)
        );
        assert!(bands(399).is_empty());
    }

    #[test]
    fn dwarf_planet_entry_frames_the_outer_ring() {
        // Haumea's ring is equatorial. Quaoar's ring pole lies within
        // 13 degrees of the approximate spin axis used by the globe.
        for (id, tilt) in [(2_050_000, 13), (2_136_108, 0)] {
            let world = World::new(body(id).unwrap());
            let pose = Perspective::new(&world.camera, [800., 800.], radius_m(world.body));
            let outer = f64::from(outer_radius_factor(world.body));
            for lat in -tilt..=tilt {
                for lon in 0..360 {
                    let point = unit(f64::from(lat), f64::from(lon)).map(|v| v * outer);
                    let pixel = pose.project_position(point).unwrap();
                    assert!(
                        pixel.iter().all(|v| (0.0..800.).contains(v)),
                        "{id} {pixel:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn giant_cloud_tops_have_rings_without_an_extra_atmospheric_shell() {
        for id in [599, 699, 799, 899] {
            assert!(atmosphere(id).is_none());
            assert!(!bands(id).is_empty());
        }
        assert!(atmosphere(super::super::EARTH).is_some());
    }

    #[test]
    fn triaxial_camera_clears_each_axis_and_picks_the_matching_surface() {
        for target in super::super::bodies()
            .iter()
            .filter(|b| b.semiaxes_km.is_some())
        {
            for (i, (lat, lon)) in [(0., 0.), (0., 90.), (90., 0.)].into_iter().enumerate() {
                let mut camera = map_camera::lunar_camera();
                camera.center_lat = lat;
                camera.center_lon = lon;
                camera.zoom = 150.;
                let mut frame = Frame::new(target, camera, [800., 600.], None);
                frame.focus(target, 1234., true);
                let eye = frame.surface.to_surface(frame.pose.eye);
                let altitude = eye[i] - target.axis_ratios()[i];
                assert!(altitude > 0. && altitude < 0.1);
                let hit = foreground(frame.pose, frame.shape(), egui::Vec2::ZERO)
                    .1
                    .unwrap();
                assert!((hit - altitude).abs() < 1e-7);
            }
        }
    }

    #[test]
    fn focused_view_tracks_the_surface_and_preserves_flight_roll() {
        let mut camera = map_camera::lunar_camera();
        camera.center_lat = 58.;
        camera.center_lon = -142.;
        camera.orbit.tilt = 37.;
        camera.orbit.bearing = 105.;
        camera.zoom = 32.;
        let size = [1280., 720.];
        for id in [199, 299, 499, 599, 699, 799, 899, 999] {
            let target = body(id).unwrap();
            let arrival = target.surface_axes(9250.);
            let local = reorient(camera, |v| arrival.to_surface(v));
            let first = Perspective::new(&camera, size, radius_m(target));
            let mut frame = Frame::new(target, local, size, None);
            for day in [9250., 9250.1, 9230.] {
                frame.pose = Perspective::new(&local, size, radius_m(target));
                frame.focus(target, day, true);
                let fixed = frame.surface;
                for (actual, expected) in frame
                    .pose
                    .axes
                    .into_iter()
                    .chain([frame.pose.eye])
                    .zip(first.axes.into_iter().chain([first.eye]))
                {
                    let projected = arrival.to_space(fixed.to_surface(actual));
                    assert!(
                        projected
                            .into_iter()
                            .zip(expected)
                            .all(|(x, y)| (x - y).abs() < 1e-10)
                    );
                }
            }
        }
    }

    #[test]
    fn flat_world_matches_earth_pan_scale_and_wrap_at_high_latitude() {
        use little_clip_core::geography::basemap::ProjectionMode;
        let camera = GlobeCamera {
            mode: ProjectionMode::Map2D,
            center_lat: 72.,
            center_lon: 179.,
            zoom: 18.,
            ..Default::default()
        };
        let size = [1024., 768.];
        let frame = Frame::new(body(499).unwrap(), camera, size, None);
        let [lon, lat, w, h] = frame.map;
        let [x, y] = camera.project(70., -178., size[0], size[1]).unwrap();
        assert!(((lon + w * (2. * x / size[0] - 1.)).to_degrees() - 182.).abs() < 0.0001);
        assert!(((lat + h * (1. - 2. * y / size[1])).to_degrees() - 70.).abs() < 0.0001);
    }

    #[test]
    fn jupiter_approach_preserves_io_scale_and_ends_on_the_focused_camera() {
        let mut camera = map_camera::lunar_camera();
        camera.zoom = 0.18;
        camera.center_lat = 72.0;
        let viewport = Rect::from_min_size(Pos2::ZERO, egui::vec2(1500.0, 800.0));
        let planet = body(599).unwrap();
        let io = body(501).unwrap();
        let final_radius = camera.scale_px(viewport.width(), viewport.height());
        let body_pose = Perspective::new(&camera, viewport.size().into(), radius_m(planet));
        let world = project_moon(planet, io, [0.0, 421_800.0, 0.0], body_pose, viewport).unwrap();
        let mut previous: Option<Pos2> = None;
        for step in 0..=100 {
            let progress = f64::from(step) / 100.0;
            let lens = Approach {
                body: planet,
                camera,
                center: viewport.center(),
                radius: 28.0 * (final_radius / 28.0).powf(progress),
                progress,
            };
            let pose = lens.pose(viewport);
            let point = project_moon(planet, io, [0.0, 421_800.0, 0.0], pose, viewport).unwrap();
            if let Some(previous) = previous {
                assert!(point.point.distance(previous) < 8.0);
            }
            previous = Some(point.point);
            let distance_squared = pose.eye.iter().map(|v| v * v).sum::<f64>();
            assert!((pose.focal / (distance_squared - 1.0).sqrt() - lens.radius).abs() < 1e-7);
            if step == 100 {
                assert_eq!(point.point, world.point);
                assert_eq!(point.radius, world.radius);
                assert_eq!(pose.half_fov(), body_pose.half_fov());
            }
        }
    }

    #[test]
    fn saturn_keeps_minor_satellites_in_a_wide_view() {
        let mut camera = map_camera::lunar_camera();
        camera.zoom = 0.14;
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1800.0, 720.0));
        let saturn = body(699).unwrap();
        let pose = Perspective::new(&camera, rect.size().into(), radius_m(saturn));
        let visible = surroundings(saturn, pose, rect, 8_100.0);
        assert!(visible.len() > 48);
        assert!(visible.iter().any(|m| m.major));
        assert!(visible.iter().any(|m| !m.major && m.radius <= 1.0));
    }

    #[test]
    fn a_parent_uses_the_viewers_projection_and_its_own_ring_scale() {
        let camera = map_camera::lunar_camera();
        let europa = body(502).unwrap();
        let jupiter = body(599).unwrap();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1200.0, 800.0));
        let pose = Perspective::new(&camera, rect.size().into(), radius_m(europa));
        let neighbor =
            project_moon(europa, jupiter, [-671_100.0, 25_000.0, 0.0], pose, rect).unwrap();
        let frame = Frame::from_pose(jupiter, pose, None);
        assert_eq!(frame.pose.half_fov(), pose.half_fov());
        assert_eq!(frame.pose.radius_m, radius_m(jupiter));
        assert_eq!(frame.bands, bands(jupiter.id));
        let radius = visible_radius(jupiter, neighbor.display_radius);
        let clip = projected_bounds(pose, rect, neighbor.position, radius);
        assert!(clip.is_positive() && clip.width() > neighbor.radius * 2.0);
    }

    #[test]
    fn major_moons_keep_relative_sizes_and_globe_occlusion() {
        let mut camera = map_camera::lunar_camera();
        camera.zoom = 0.18;
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1100.0, 720.0));
        let jupiter = body(599).unwrap();
        let pose = Perspective::new(&camera, rect.size().into(), radius_m(jupiter));
        let io = body(501).unwrap();
        let europa = body(502).unwrap();
        let position = [0.0, 421_800.0, 0.0];
        let larger = project_moon(jupiter, io, position, pose, rect).unwrap();
        let smaller = project_moon(jupiter, europa, position, pose, rect).unwrap();
        assert!(larger.display_radius > smaller.display_radius && larger.radius >= smaller.radius);
        assert!(!larger.occluded);
        let behind = project_moon(jupiter, io, [-421_800.0, 0.0, 0.0], pose, rect).unwrap();
        assert!(behind.occluded && behind.behind);
    }
}
