//! An orbit pivot selected directly in the Solar System camera.
use super::{AU_KM, Projection, world};
use crate::file_manager::geography::{finder::Sight, gpu, map_camera};
use clip_geography::sky::{
    catalog::Star,
    cosmos::{AU_PER_PC as AU_PER_PARSEC, GALACTIC},
};
use egui::{self, Rect};

#[derive(Default)]
pub(super) struct Camera {
    pub selected: Option<Star>,
    pub day: f64,
    pub clock: super::stellar::Clock,
    pub sight: Option<Sight>,
    orbit: Option<Orbit>,
    aperture: Option<f32>,
    solar_direction: Option<[f64; 2]>,
    parked_eye: [f32; 3],
    approach: Option<Approach>,
    travel: Option<SkyTravel>,
}

const WIDE_APERTURE: f32 = 0.60;
pub(super) const MAX_RANGE_PC: f32 = 1_100_000_000.;

struct SkyTravel {
    eye: [f32; 3],
    chart_distance: f32,
    anchor: egui::Vec2,
    zoom: f32,
}

impl SkyTravel {
    fn distance(&self) -> f32 {
        (self.chart_distance * (self.zoom.powi(7) - 1.0)).min(30.0)
    }

    // The overview is an orthographic chart. Project it as a nearby plane
    // only until the forward-moving camera crosses it.
    fn foreground(&self, rect: Rect, mut projection: Projection) -> Option<(Projection, f32)> {
        let remaining = 1.0 - self.distance() / self.chart_distance;
        if remaining <= 0.05 {
            return None;
        }
        let magnification = f64::from(self.zoom / remaining);
        let anchor = rect.center() + self.anchor * rect.size().min_elem();
        for (center, origin) in projection.center.iter_mut().zip([anchor.x, anchor.y]) {
            let origin = f64::from(origin);
            *center = origin + (*center - origin) * magnification;
        }
        projection.scale *= magnification;
        Some((projection, remaining))
    }

    fn move_to(&mut self, zoom: f32, forward: [f32; 3]) {
        let before = self.distance();
        self.zoom = zoom;
        let after = self.distance();
        if after < before {
            self.eye = self.eye.map(|v| v * (after / before));
        } else {
            self.eye = std::array::from_fn(|i| self.eye[i] + (after - before) * forward[i]);
        }
    }
}

struct Approach {
    start: f64,
    range: [f32; 2],
}

impl Approach {
    fn sample(&self, now: f64) -> (f32, bool) {
        let progress = ((now - self.start) / 1.6).clamp(0.0, 1.0) as f32;
        let eased = progress * progress * (3.0 - 2.0 * progress);
        let [start, end] = self.range;
        (start * (end / start).powf(eased), progress >= 1.0)
    }
}

struct Orbit {
    pivot: [f32; 3],
    eye: [f32; 3],
    radius: f32,
    outward: [f32; 3],
    pan: [f32; 3],
}

impl Orbit {
    fn place_eye(&mut self) {
        self.eye = std::array::from_fn(|i| self.pivot[i] + self.radius * self.outward[i]);
    }

    // Keep the local offset from the star available even when the camera's
    // absolute position rounds to the star's catalog position on the GPU.
    fn star_offset(&self) -> [f32; 3] {
        std::array::from_fn(|i| -self.outward[i] * self.radius - self.pan[i])
    }
}

#[derive(Clone, Copy)]
pub(super) enum VegaView {
    Surface,
    Equator,
    Disk,
}

impl VegaView {
    pub(super) fn controls(ui: &mut egui::Ui) -> Option<Self> {
        let mut choice = None;
        ui.horizontal_wrapped(|ui| {
            for (text, view) in [
                ("Surface", Self::Surface),
                ("Equator", Self::Equator),
                ("Dust disk", Self::Disk),
            ] {
                if ui.button(text).clicked() {
                    choice = Some(view);
                }
            }
        });
        ui.small("Dust shown in enhanced infrared colors · spin and disk axes assumed aligned");
        ui.add_space(5.);
        choice
    }
}

impl Camera {
    pub(super) fn vega_view(&mut self, view: VegaView, direction: &mut [f64; 2], now: f64) {
        let Some(star) = self.selected.as_ref().filter(|s| s.hip == Some(91262)) else {
            return;
        };
        let (Some(orbit), Some(distance), Some(radius)) = (
            self.orbit.as_mut(),
            star.distance_parsecs,
            star.estimated_radius_parsecs(),
        ) else {
            return;
        };
        // Unit vector in Vega’s equatorial plane, normal to the apparent
        // spin axis (position angle −58° east of north).
        let ray = match view {
            VegaView::Equator => [0.437804, 0.6093584, 0.6610673],
            _ => star.direction,
        };
        aim(ray, direction);
        let end = match view {
            VegaView::Disk => 390. / AU_PER_PARSEC as f32,
            _ => radius * 5.2,
        };
        orbit.pivot = star.direction.map(|v| v * distance);
        orbit.pan = [0.; 3];
        orbit.outward = ray.map(|v| -v);
        orbit.place_eye();
        self.aperture = None;
        self.approach = Some(Approach {
            start: now,
            range: [orbit.radius, end],
        });
    }

    pub fn region(&mut self, outward: [f32; 3], radius: f32, direction: &mut [f64; 2]) {
        let original = self.return_to_solar(*direction);
        self.solar_direction = Some(original);
        let norm = aim(outward.map(|v| -v), direction);
        self.set_overview([0.; 3], outward.map(|v| v / norm), radius);
    }

    pub fn look_at(&mut self, sight: Sight, direction: &mut [f64; 2]) {
        let original = self.return_to_solar(*direction);
        self.solar_direction = Some(original);
        if let Some(object) = &sight.object
            && let Some(extent) = object.extent_pc()
        {
            let radius = if object.pc == 0. { 560. } else { extent * 2.25 };
            let outward = if object.pc == 0. || object.galaxy.as_ref().is_some_and(|g| g.primary) {
                GALACTIC[2]
            } else if object.medium.is_some() && object.pc - radius < 100. {
                // A head-on approach here lands the eye back inside the
                // solar-neighborhood fade. Start broadside to the sightline.
                let [x, y, _] = sight.target;
                let length = x.hypot(y);
                [-y / length, x / length, 0.]
            } else {
                sight.target.map(|v| -v)
            };
            aim(outward.map(|v| -v), direction);
            self.set_overview(sight.target.map(|v| v * object.pc), outward, radius);
        } else {
            aim(sight.target, direction);
            self.aperture = Some(sight.aperture());
        }
        self.sight = Some(sight);
    }

    fn set_overview(&mut self, pivot: [f32; 3], outward: [f32; 3], radius: f32) {
        let mut orbit = Orbit {
            pivot,
            outward,
            radius,
            pan: [0.; 3],
            eye: [0.; 3],
        };
        orbit.place_eye();
        self.orbit = Some(orbit);
        self.aperture = Some(WIDE_APERTURE);
    }

    fn boundary(rect: Rect, projection: Projection) -> f32 {
        rect.size().min_elem() / (2. * WIDE_APERTURE * (projection.scale * AU_PER_PARSEC) as f32)
    }

    pub fn leave_chart(&mut self, rect: Rect, projection: Projection, direction: [f64; 2]) {
        self.solar_direction = Some(direction);
        let [right, up, outward] = projection.axes().map(world::to_inertial);
        let [x, y] = projection.center.map(|v| v as f32);
        let pan = egui::pos2(x, y) - rect.center();
        let pivot = std::array::from_fn(|i| {
            (-right[i] * pan.x + up[i] * pan.y) / (projection.scale * AU_PER_PARSEC) as f32
        });
        self.set_overview(pivot, outward, Self::boundary(rect, projection));
    }

    pub fn range(&self) -> Option<f32> {
        self.orbit.as_ref().map(|orbit| orbit.radius)
    }

    pub fn select(&mut self, star: &Star, direction: &mut [f64; 2]) {
        self.approach = None;
        self.sight = None;
        self.solar_direction.get_or_insert(*direction);
        let eye = self.eye().unwrap_or_default();
        self.travel = None;
        let local = self
            .binary_scene(0.)
            .zip(star.binary)
            .filter(|(scene, focus)| focus.pair.name == scene.focus.pair.name);
        let visit = self.local_target(star);
        self.clock = Default::default();
        let relative = visit.unwrap_or_else(|| {
            match (&self.orbit, &self.selected, star.distance_parsecs, local) {
                (Some(_), _, Some(distance), Some((scene, focus))) => {
                    // After a flight from A to B the camera looks straight along
                    // the separation vector. Restore the sky perspective on return.
                    let scale = AU_PER_PARSEC as f32 * distance;
                    let offset = focus.member.map_or_else(
                        || {
                            let [x, y, z] = scene.center;
                            focus.pair.direction().map(|v| v * x.hypot(y).hypot(z))
                        },
                        |i| scene.rays[i],
                    );
                    offset.map(|v| v / scale)
                }
                (Some(orbit), Some(previous), Some(distance), _)
                    if previous.id == star.id && previous.gaia_id == star.gaia_id =>
                {
                    orbit.star_offset().map(|v| v / distance)
                }
                _ => gpu::star_direction(star.direction, star.distance_parsecs, Some(eye)),
            }
        });
        let radius = aim(relative, direction);
        self.parked_eye = eye;
        self.orbit = star.distance_parsecs.map(|distance| Orbit {
            pivot: star.direction.map(|v| v * distance),
            eye,
            radius: radius * distance,
            outward: relative.map(|v| -v / radius.max(f32::MIN_POSITIVE)),
            pan: [0.0; 3],
        });
        self.selected = Some(star.clone());
    }

    fn local_target(&self, star: &Star) -> Option<[f32; 3]> {
        let goal = star.stellar.as_ref()?;
        let current = self.selected.as_ref()?.stellar.as_ref()?;
        if current.system.name != goal.system.name {
            return None;
        }
        let orbit = self.orbit.as_ref()?;
        let scale = AU_PER_PARSEC as f32;
        let distance = star.distance_parsecs?;
        if let Some(i) = goal.member {
            let offset = orbit.star_offset().map(|v| v * scale);
            return Some(current.rays(self.day, offset)[i].map(|v| v / (scale * distance)));
        }
        Some(star.direction.map(|v| v * orbit.radius / distance))
    }

    pub fn stellar_scene(&self) -> Option<clip_geography::sky::stellar::Scene> {
        let focus = self.selected.as_ref()?.stellar.as_ref()?;
        let offset = self
            .orbit
            .as_ref()?
            .star_offset()
            .map(|v| v * AU_PER_PARSEC as f32);
        Some(clip_geography::sky::stellar::Scene::new(
            focus,
            self.clock.day.unwrap_or(self.day),
            offset,
            self.clock.phase,
        ))
    }

    pub fn start_approach(&mut self, start: f64) {
        let (Some(orbit), Some(star)) = (&self.orbit, &self.selected) else {
            return;
        };
        let end = if let Some(visit) = &star.stellar {
            visit.range_pc()
        } else if let Some(focus) = star.binary.filter(|f| f.member.is_none()) {
            1.72 * (focus.pair.axis_au * (1. + focus.pair.eccentricity)) as f32
                / AU_PER_PARSEC as f32
        } else if let Some(radius) = star.estimated_radius_parsecs() {
            6.5 * radius
        } else {
            return;
        };
        if orbit.radius > end || star.binary.is_some() || star.stellar.is_some() {
            self.approach = Some(Approach {
                start,
                range: [orbit.radius.max(1e-13), end],
            });
            self.aperture = None;
        }
    }

    pub fn binary_scene(&self, pixel: f32) -> Option<world::BinaryScene> {
        let focus = self.selected.as_ref()?.binary?;
        let offset = self
            .orbit
            .as_ref()?
            .star_offset()
            .map(|v| v * AU_PER_PARSEC as f32);
        let positions = focus.pair.positions(self.day);
        let pivot = focus.member.map_or([0.; 3], |i| positions[i]);
        let center = std::array::from_fn(|k| offset[k] - pivot[k]);
        // Subtract the two orbital offsets before adding the camera range.
        // Otherwise we lose the disk of Sirius B even in local coordinates.
        let rays: [[f32; 3]; 2] =
            positions.map(|p| std::array::from_fn(|k| offset[k] + (p[k] - pivot[k])));
        let angular = std::array::from_fn(|i| {
            let [x, y, z] = rays[i];
            let radius = focus.pair.components[i].radius * 0.00465047;
            (radius / x.hypot(y).hypot(z))
                .clamp(0., 0.65)
                .max(pixel * 3.2)
        });
        Some(world::BinaryScene {
            focus,
            rays,
            center,
            angular,
        })
    }

    pub fn return_to_solar(&mut self, current: [f64; 2]) -> [f64; 2] {
        let previous = self.solar_direction.unwrap_or(current);
        *self = Self::default();
        previous
    }

    pub fn eye(&self) -> Option<[f32; 3]> {
        let eye = self
            .orbit
            .as_ref()
            .map(|orbit| orbit.eye)
            .or_else(|| self.travel.as_ref().map(|travel| travel.eye))
            .unwrap_or(self.parked_eye);
        (eye != [0.0; 3]).then_some(eye)
    }

    pub fn active(&self) -> bool {
        self.selected.is_some() || self.aperture.is_some()
    }

    pub fn sky_only(&self) -> bool {
        self.sight.is_some() || self.selected.is_some() || self.eye().is_some()
    }

    pub fn aperture(&self, default: f32) -> f32 {
        self.aperture.unwrap_or(default)
    }

    pub fn foreground(&self, rect: Rect, projection: Projection) -> Option<(Projection, f32)> {
        if self.selected.is_none()
            && self.sight.is_none()
            && let Some(orbit) = &self.orbit
        {
            let distance = f64::from(orbit.radius) * AU_PER_PARSEC;
            let opacity = ((2500. - distance) / 1800.).clamp(0., 1.) as f32;
            if opacity <= 0. {
                return None;
            }
            let mut chart = projection;
            chart.scale = f64::from(rect.size().min_elem() / (2. * WIDE_APERTURE)) / distance;
            let axes = chart.axes().map(world::to_inertial);
            let offset = |axis: [f32; 3]| {
                axis.into_iter()
                    .zip(orbit.pivot)
                    .map(|(a, b)| f64::from(a * b))
                    .sum::<f64>()
                    * AU_PER_PARSEC
                    * chart.scale
            };
            chart.center = [
                f64::from(rect.center().x) - offset(axes[0]),
                f64::from(rect.center().y) + offset(axes[1]),
            ];
            return Some((chart, opacity));
        }
        self.travel.as_ref()?.foreground(rect, projection)
    }

    pub fn target(&self) -> Option<([f32; 4], [f32; 3])> {
        let orbit = self.orbit.as_ref()?;
        let star = self.selected.as_ref()?;
        let distance = star.distance_parsecs?;
        let [x, y, z] = star.direction;
        Some((
            [x, y, z, distance],
            orbit.star_offset().map(|v| v / distance),
        ))
    }

    pub fn resolved_star(&self, rect: Rect, aperture: f32) -> Option<([f32; 3], f32, [f32; 3])> {
        let orbit = self.orbit.as_ref()?;
        let star = self.selected.as_ref()?;
        let size = star.estimated_radius_parsecs()?;
        let ray = orbit.star_offset();
        let range = ray.into_iter().map(|v| v * v).sum::<f32>().sqrt();
        if range <= 0.0 {
            return None;
        }
        let angular = (size / range).min(0.65);
        let projected = angular * rect.size().min_elem() / (2.0 * aperture);
        if projected < 4.0 {
            return None;
        }
        let [x, y, z] = ray.map(|v| v / range);
        let direction = [x, 0.917482 * y + 0.397777 * z, -0.397777 * y + 0.917482 * z];
        Some((direction, angular, star.display_color()))
    }

    pub fn lens_zoom(response: &egui::Response) -> f32 {
        if response.hovered() {
            response.ctx.input(|input| input.zoom_delta())
        } else {
            1.0
        }
    }

    pub fn navigate(
        &mut self,
        response: &egui::Response,
        projection: Projection,
        unit_km: f64,
        direction: &mut [f64; 2],
        middle: &mut map_camera::MiddleDrag,
    ) {
        let delta = middle.update(response);
        let lens_zoom = Self::lens_zoom(response);
        let scroll = if lens_zoom != 1.0 {
            lens_zoom
        } else {
            map_camera::scroll_zoom(response) as f32
        };
        if delta.is_some() || scroll != 1.0 {
            self.approach = None;
        }
        if self.sight.is_some() && self.orbit.is_none() {
            self.navigate_sight(response, direction, delta, scroll);
            return;
        }
        if self.orbit.is_none() {
            if scroll != 1.0 {
                if self.parked_eye != [0.0; 3] {
                    self.aperture = Some((self.aperture(WIDE_APERTURE) / scroll).clamp(0.001, 1.2));
                } else {
                    self.zoom_sky(response, scroll, projection, direction, unit_km);
                }
            }
            if let Some(delta) = delta {
                rotate(direction, delta * (self.aperture(0.60) / 0.60));
            }
            return;
        }

        self.navigate_orbit(response, projection, direction, delta, scroll);
        if self.selected.is_none()
            && self.sight.is_none()
            && scroll > 1.
            && self
                .range()
                .is_some_and(|radius| radius <= Self::boundary(response.rect, projection))
        {
            *self = Self::default();
        }
    }

    fn navigate_orbit(
        &mut self,
        response: &egui::Response,
        projection: Projection,
        direction: &mut [f64; 2],
        delta: Option<egui::Vec2>,
        scroll: f32,
    ) {
        let modifiers = response.ctx.input(|input| input.modifiers);
        let orbit = self.orbit.as_mut().expect("distance checked above");
        if let Some(approach) = &self.approach {
            let (radius, finished) = approach.sample(response.ctx.input(|input| input.time));
            orbit.radius = radius;
            orbit.place_eye();
            if finished {
                self.approach = None;
            } else {
                response.ctx.request_repaint();
            }
        }
        if let Some(delta) = delta.filter(|_| modifiers.shift) {
            let [right, up, _] = projection.axes().map(world::to_inertial);
            let scale = 2.0 * self.aperture.unwrap_or(0.60) * orbit.radius
                / response.rect.size().min_elem().max(1.0);
            for i in 0..3 {
                let shift = (-delta.x * right[i] + delta.y * up[i]) * scale;
                orbit.pivot[i] += shift;
                orbit.pan[i] += shift;
                orbit.eye[i] += shift;
            }
        } else if delta.is_some() || scroll != 1.0 {
            if let Some(delta) = delta {
                rotate(direction, delta * (self.aperture.unwrap_or(0.60) / 0.60));
            }
            let (sy, cy) = direction[0].sin_cos();
            let (se, ce) = direction[1].sin_cos();
            let outward = world::to_inertial([-ce * sy, -ce * cy, se].map(|v| v as f32));
            let floor = if let Some(visit) = self.selected.as_ref().and_then(|s| s.stellar.as_ref())
            {
                visit
                    .body()
                    .map_or(1e-16, |b| b.radius * 1.7 / AU_PER_PARSEC as f32)
            } else if let Some(focus) = self
                .selected
                .as_ref()
                .and_then(|s| s.binary)
                .filter(|f| f.member.is_none())
            {
                focus.pair.axis_au as f32 * 0.005 / AU_PER_PARSEC as f32
            } else if self.selected.is_none() {
                self.sight
                    .as_ref()
                    .and_then(|s| s.object.as_ref()?.extent_pc())
                    .map_or(1e-8, |r| r * 0.025)
            } else {
                self.selected
                    .as_ref()
                    .and_then(Star::estimated_radius_parsecs)
                    .map_or(1e-5, |radius| {
                        let aperture = self.aperture.unwrap_or(WIDE_APERTURE);
                        radius * (1.0 / aperture).max(1.65)
                    })
            };
            let speed = if self.selected.is_none() {
                1.8 + 4.2
                    * ((orbit.radius / Self::boundary(response.rect, projection)).ln() / 5.)
                        .clamp(0., 1.)
            } else {
                1.8 + 4.2 * ((orbit.radius / floor).ln() / 10.0).clamp(0.0, 1.0)
            };
            orbit.radius = (orbit.radius / scroll.powf(speed)).clamp(floor, MAX_RANGE_PC);
            orbit.outward = outward;
            orbit.place_eye();
        }
    }

    fn navigate_sight(
        &mut self,
        response: &egui::Response,
        direction: &mut [f64; 2],
        middle: Option<egui::Vec2>,
        scroll: f32,
    ) {
        let aperture = self.aperture(WIDE_APERTURE);
        if aperture >= 1.2 && scroll < 1.0 {
            *direction = self.return_to_solar(*direction);
            return;
        }
        let floor = if self.sight.as_ref().is_some_and(|s| s.object.is_some()) {
            0.00005
        } else {
            0.001
        };
        let next = (aperture / scroll).clamp(floor, 1.2);
        if let Some(pointer) = response.hover_pos() {
            let span = response.rect.size().min_elem().max(1.0);
            let offset = (pointer - response.rect.center()) * (2.0 / span);
            let drag = if response.dragged_by(egui::PointerButton::Primary) {
                response.drag_delta() * (2.0 / span)
            } else {
                egui::Vec2::ZERO
            };
            if drag != egui::Vec2::ZERO || next != aperture {
                anchor_sky(direction, (offset - drag) * aperture, offset * next);
            }
        }
        if let Some(delta) = middle {
            rotate(direction, delta * (next / WIDE_APERTURE));
        }
        self.aperture = Some(next);
    }

    fn zoom_sky(
        &mut self,
        response: &egui::Response,
        factor: f32,
        projection: Projection,
        angles: &mut [f64; 2],
        unit_km: f64,
    ) {
        let previous = self.travel.as_ref().map_or(1.0, |travel| travel.zoom);
        let zoom = (previous * factor).clamp(1.0, 600.0);
        let rect = response.rect;
        let span = rect.size().min_elem().max(1.0);
        let anchor = (response.hover_pos().unwrap_or(rect.center()) - rect.center()) / span;
        let slope = anchor * (2.0 * WIDE_APERTURE);
        self.solar_direction.get_or_insert(*angles);
        anchor_sky(angles, slope / previous, slope / zoom);
        if zoom <= 1.0 {
            self.travel = None;
            self.aperture = None;
            if self.selected.is_none() {
                self.solar_direction = None;
            }
            return;
        }
        let focal = f64::from(span / (2.0 * WIDE_APERTURE));
        let chart_distance = (focal / projection.scale * unit_km / AU_KM / AU_PER_PARSEC) as f32;
        let travel = self.travel.get_or_insert(SkyTravel {
            eye: [0.0; 3],
            chart_distance,
            anchor,
            zoom: 1.0,
        });
        let view = gpu::StarView {
            axes: projection.axes().map(world::to_inertial),
            focal: focal as f32 * previous,
        };
        travel.move_to(zoom, view.ray(anchor * span));
        self.aperture = Some(WIDE_APERTURE / zoom);
    }
}

fn aim([x, y, z]: [f32; 3], direction: &mut [f64; 2]) -> f32 {
    let ecliptic_y = 0.917482 * y + 0.397777 * z;
    let ecliptic_z = -0.397777 * y + 0.917482 * z;
    let radius = x.hypot(ecliptic_y).hypot(ecliptic_z);
    if radius > 0.0 {
        direction[0] = f64::from(x.atan2(ecliptic_y));
        direction[1] = f64::from((-ecliptic_z).atan2(x.hypot(ecliptic_y)));
    }
    radius
}

// Match the old and new pointer rays in the camera's ecliptic basis.
fn anchor_sky([yaw, elevation]: &mut [f64; 2], before: egui::Vec2, after: egui::Vec2) {
    let [x, y] = [before.x, before.y].map(f64::from);
    let [u, v] = [after.x, after.y].map(f64::from);
    let (sin, cos) = elevation.sin_cos();
    let heading = *yaw + x.atan2(cos - y * sin);
    let south = (sin + y * cos) / (1.0 + x * x + y * y).sqrt();
    let tilt = south * ((1.0 + u * u + v * v) / (1.0 + v * v)).sqrt();
    *elevation = (tilt.clamp(-1.0, 1.0).asin() - v.atan()).clamp(-1.569, 1.569);
    *yaw = heading - u.atan2(elevation.cos() - v * elevation.sin());
}

fn rotate(direction: &mut [f64; 2], delta: egui::Vec2) {
    direction[0] -= f64::from(delta.x) * 0.008;
    direction[1] = (direction[1] + f64::from(delta.y) * 0.007).clamp(-1.569, 1.569);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_manager::geography::{finder, sky};
    use egui::{Pos2, vec2};

    fn constellation(name: &str) -> Sight {
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let hits = finder::search(name, None, None, None, &[], &cancel);
        let hit = hits
            .iter()
            .find(|hit| matches!(hit.target, finder::Target::Constellation(_)))
            .unwrap();
        Sight::from_hit(hit).unwrap()
    }

    #[test]
    fn constellation_zoom_keeps_the_pointer_ray_and_reaches_deep_gaia_tiles() {
        let mut system = super::super::System::new(super::super::SUN);
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0));
        let sight = constellation("orion");
        let target = sight.target;
        system.look_at_sky(sight);
        let backdrop = system.backdrop(rect, system.projection(rect), [0.0; 2], None, true, 0.0);
        assert!(system.star_camera.sky_only() && backdrop.catalog_points);
        let view = backdrop.star_view(rect);
        assert!(view.offset(target).unwrap().length() < 0.01);
        let offset = vec2(-75.0, 60.0);
        let ray = view.ray(offset);
        navigate_frame(
            &ctx,
            &mut system,
            rect,
            None,
            vec![egui::Event::PointerMoved(rect.center() + offset)],
        );
        navigate_frame(
            &ctx,
            &mut system,
            rect,
            None,
            vec![egui::Event::Zoom(200.0)],
        );
        let backdrop = system.backdrop(rect, system.projection(rect), [0.0; 2], None, true, 0.0);
        assert!((backdrop.star_view(rect).offset(ray).unwrap() - offset).length() < 0.1);
        let tiles =
            clip_geography::sky::gaia::Tile::for_view(ray, backdrop.fov[0].hypot(backdrop.fov[1]));
        assert!(tiles.iter().any(|tile| tile.file().starts_with("7-")));
    }

    #[test]
    #[ignore = "requires the cached Orion Nebula Gaia tiles in LITTLE_CLIP_STAR_FIXTURE"]
    fn zooming_in_orion_loads_pickable_faint_gaia_stars() {
        let root = std::env::var_os("LITTLE_CLIP_STAR_FIXTURE").expect("Set the fixture root");
        let mut system = super::super::System::new(super::super::SUN);
        system.gaia.configure(std::path::Path::new(&root), 0);
        system.look_at_sky(constellation("orion"));
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0));
        let field = system.backdrop(rect, system.projection(rect), [0.0; 2], None, true, 0.0);
        let (ra, dec) = (83.82_f32.to_radians(), (-5.39_f32).to_radians());
        let nebula = [ra.cos() * dec.cos(), ra.sin() * dec.cos(), dec.sin()];
        let pointer = rect.center() + field.star_view(rect).offset(nebula).unwrap();
        navigate_frame(
            &ctx,
            &mut system,
            rect,
            None,
            vec![egui::Event::PointerMoved(pointer)],
        );
        navigate_frame(
            &ctx,
            &mut system,
            rect,
            None,
            vec![egui::Event::Zoom(180.0)],
        );
        let deep = system.backdrop(rect, system.projection(rect), [0.0; 2], None, true, 0.0);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while system.gaia.sources().is_none() {
            system.gaia.poll(&ctx, &deep);
            assert!(
                std::time::Instant::now() < deadline,
                "waiting for the local tiles"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let sources = system.gaia.sources().unwrap();
        assert_eq!(system.gaia.vertices().unwrap().len(), sources.len());
        let (star, position) = sources
            .iter()
            .filter(|source| source.phot_g_mean_mag > 15.0)
            .find_map(|source| {
                let position = rect.center() + deep.star_view(rect).offset(source.direction())?;
                rect.contains(position).then_some((source, position))
            })
            .expect("faint source in the Orion Nebula field");
        let (picked, _) = system
            .gaia
            .frame
            .as_ref()
            .unwrap()
            .pick(&deep, rect, position)
            .unwrap();
        assert_eq!(picked.gaia_id, Some(star.source_id));
    }

    #[test]
    #[ignore = "uses the installed star catalog in LITTLE_CLIP_STAR_FIXTURE"]
    fn picking_vega_in_lyra_and_scrolling_reaches_the_tinted_photosphere() {
        let root = std::env::var_os("LITTLE_CLIP_STAR_FIXTURE").expect("Set the fixture root");
        let assets = std::sync::Arc::new(sky::Assets::load(std::path::Path::new(&root)).unwrap());
        let vega = assets
            .star_catalog()
            .unwrap()
            .stars()
            .find(|star| star.hip == Some(91262))
            .unwrap();
        let mut system = super::super::System::new(super::super::SUN);
        system.look_at_sky(constellation("lyra"));
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0));
        let backdrop = system.backdrop(
            rect,
            system.projection(rect),
            [0.0; 2],
            Some(assets.clone()),
            true,
            0.0,
        );
        let point = rect.center() + backdrop.star_view(rect).offset(vega.direction).unwrap();
        let button = |pressed| egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for events in [
            vec![egui::Event::PointerMoved(point)],
            vec![button(true)],
            vec![button(false)],
        ] {
            camera_frame(&ctx, rect, None, events, |response| {
                system.navigate_camera(response);
                system.inspect_stars(&backdrop, response, &[]);
            });
        }
        assert_eq!(system.star_camera.selected.as_ref().unwrap().hip, vega.hip);
        for _ in 0..16 {
            navigate_frame(&ctx, &mut system, rect, None, vec![egui::Event::Zoom(1.5)]);
        }
        let close = system.backdrop(rect, system.projection(rect), [0.0; 2], None, true, 0.0);
        assert_eq!(close.star_tint, Some(vega.display_color()));
        assert!(close.sun.1 > 0.05);
    }

    fn navigate_frame(
        ctx: &egui::Context,
        system: &mut super::super::System,
        rect: Rect,
        time: Option<f64>,
        events: Vec<egui::Event>,
    ) {
        camera_frame(ctx, rect, time, events, |response| {
            system.navigate_camera(response);
        });
    }

    fn camera_frame(
        ctx: &egui::Context,
        rect: Rect,
        time: Option<f64>,
        events: Vec<egui::Event>,
        mut draw: impl FnMut(&egui::Response),
    ) {
        let _ = clip_ui::test_support::run_frame(
            ctx,
            egui::RawInput {
                time,
                screen_rect: Some(rect),
                events,
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
                    draw(&response);
                });
            },
        );
    }

    #[test]
    fn wheel_moves_from_the_chart_to_local_group_and_back() {
        let mut system = super::super::System::new(super::super::SUN);
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1200., 800.));
        navigate_frame(
            &ctx,
            &mut system,
            rect,
            None,
            vec![egui::Event::PointerMoved(rect.center())],
        );
        let wheel = |delta| clip_ui::test_support::scroll(vec2(0., delta));
        for _ in 0..100 {
            navigate_frame(&ctx, &mut system, rect, None, vec![wheel(-35.)]);
            if system.star_camera.range().unwrap_or_default() >= MAX_RANGE_PC {
                break;
            }
        }
        assert_eq!(system.star_camera.range(), Some(MAX_RANGE_PC));
        assert!(system.galactic_view());
        for _ in 0..100 {
            navigate_frame(&ctx, &mut system, rect, None, vec![wheel(35.)]);
            if !system.star_camera.active() {
                break;
            }
        }
        assert!(!system.star_camera.active());
        assert!(!system.galactic_view());
        assert_eq!(system.zoom, super::super::MIN_ORBIT_ZOOM);
    }

    #[test]
    fn web_stop_needs_a_fresh_scroll_and_escape_restores_the_same_camera() {
        let mut system = super::super::System::new(super::super::SUN);
        system
            .star_camera
            .set_overview([0.; 3], [0., 0., 1.], MAX_RANGE_PC * 0.99);
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(900., 600.));
        let wheel = || clip_ui::test_support::scroll(vec2(0., -40.));
        navigate_frame(
            &ctx,
            &mut system,
            rect,
            Some(1.),
            vec![egui::Event::PointerMoved(rect.center())],
        );
        for frame in 1..=12 {
            navigate_frame(
                &ctx,
                &mut system,
                rect,
                Some(1. + frame as f64 / 60.),
                vec![wheel()],
            );
            assert!(!system.beyond_web());
        }
        assert_eq!(system.star_camera.range(), Some(MAX_RANGE_PC));
        let mut momentum = wheel();
        if let egui::Event::MouseWheel { source, .. } = &mut momentum {
            *source = egui::MouseWheelSource::Momentum;
        }
        navigate_frame(&ctx, &mut system, rect, Some(1.6), vec![momentum]);
        assert!(!system.beyond_web());
        navigate_frame(&ctx, &mut system, rect, Some(2.), vec![wheel()]);
        assert!(system.beyond_web());
        let escape = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        camera_frame(&ctx, rect, Some(2.4), vec![escape], |response| {
            system.navigate_camera(response);
            assert!(!ctx.input(|i| i.key_pressed(egui::Key::Escape)));
        });
        assert!(!system.beyond_web());
        assert_eq!(system.star_camera.range(), Some(MAX_RANGE_PC));
    }

    #[test]
    fn chart_handoff_preserves_scale_and_pan() {
        let mut system = super::super::System::new(super::super::SUN);
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1200., 800.));
        system.pan = [73., -103.];
        let projection = system.projection(rect);
        let mut camera = Camera::default();
        camera.leave_chart(rect, projection, [system.yaw, system.elevation]);
        let (plane, _) = camera.foreground(rect, projection).unwrap();
        assert!((plane.scale - projection.scale).abs() < 1e-4);
        assert!(
            plane
                .project([0.; 3])
                .0
                .distance(projection.project([0.; 3]).0)
                < 0.01
        );
    }

    #[test]
    #[ignore = "Requires the local neighborhood pack"]
    fn find_galaxies_places_camera_outside_the_disk() {
        let root = std::env::var_os("LITTLE_CLIP_STAR_FIXTURE").unwrap();
        let assets = sky::Assets::load(std::path::Path::new(&root)).unwrap();
        let catalog = assets.star_catalog().unwrap();
        let volume = &catalog.deep.volume;
        assert_eq!(volume.disk.as_ref().unwrap().size, [1024, 1024]);
        assert_eq!(volume.dust.as_ref().unwrap().len(), 256usize.pow(3));
        assert!(volume.voyager(0, -10000.).is_none());
        assert!(volume.voyager(1, 0.).is_some());
        assert!(catalog.deep.member_ids.len() > 300000);
        assert_eq!(volume.neighbors.as_ref().unwrap().size, [2304, 1536]);
        assert_eq!(
            volume
                .web
                .iter()
                .filter(|v| (-1.0..0.).contains(&v[3]))
                .count(),
            275599
        );
        for q in [
            "local group",
            "laniakea",
            "cosmic web",
            "galactic filaments",
        ] {
            let hits = finder::search(
                q,
                Some(catalog),
                None,
                None,
                &[],
                &std::sync::atomic::AtomicBool::new(false),
            );
            let finder::Target::Region(axis, radius) = hits[0].target else {
                panic!("missing {q}")
            };
            let mut camera = Camera::default();
            camera.region(axis, radius, &mut [0.; 2]);
            assert_eq!(camera.range(), Some(radius));
            assert!(camera.eye().is_some());
        }
        let modeled = volume.web.iter().filter(|v| v[3] < -1.).collect::<Vec<_>>();
        assert!(modeled.len() > 100_000);
        for axis in 0..3 {
            assert!(modeled.iter().any(|v| v[axis] > 350.));
            assert!(modeled.iter().any(|v| v[axis] < -350.));
        }
        assert_eq!(volume.medium.as_ref().unwrap().len(), 320usize.pow(3));
        for q in [
            "local bubble",
            "orion a",
            "taurus molecular cloud",
            "ophiuchus and pipe clouds",
            "coma cluster",
            "virgo cluster",
        ] {
            let hits = finder::search(
                q,
                Some(catalog),
                None,
                None,
                &[],
                &std::sync::atomic::AtomicBool::new(false),
            );
            let sight =
                Sight::from_hit(hits.first().unwrap_or_else(|| panic!("missing {q}"))).unwrap();
            let object = sight.object.as_ref().unwrap();
            assert!(object.medium.is_some() || object.plasma.is_some(), "{q}");
            let mut camera = Camera::default();
            camera.look_at(sight, &mut [0.; 2]);
            let [x, y, z] = camera.eye().unwrap();
            assert!(x.hypot(y).hypot(z) > 90., "{q}");
        }
        assert!(volume.tracers.len() > 55_000 * 4);
        assert!(volume.globular.len() >= 160 * 3001 * 3);
        for q in [
            "milky way",
            "m31",
            "m33",
            "large magellanic cloud",
            "ngc4414",
            "dusty spiral galaxy",
            "andromeda xxi",
            "kkh 98",
        ] {
            let hits = finder::search(
                q,
                Some(catalog),
                None,
                None,
                &[],
                &std::sync::atomic::AtomicBool::new(false),
            );
            let sense = Sight::from_hit(&hits[0]).unwrap();
            let object = sense.object.clone().unwrap();
            let model = object.galaxy.as_ref().unwrap();
            if matches!(q, "ngc4414" | "dusty spiral galaxy") {
                assert_eq!(object.names[0], "NGC 4414");
                assert_eq!(model.morph, "Flocculent spiral");
            }
            assert_eq!(
                object.in_m31_group(),
                matches!(q, "m31" | "m33" | "andromeda xxi")
            );
            let mut camera = Camera::default();
            let mut direction = [0., 0.];
            camera.look_at(sense, &mut direction);
            assert!(camera.range().unwrap() > model.radius * 2.);
            assert!(camera.eye().is_some());
            assert_eq!(camera.return_to_solar(direction), [0., 0.]);
            assert!(!camera.active());
        }
    }

    #[test]
    fn sky_zoom_passes_local_orbits_and_zooming_out_restores_the_overview() {
        let mut system = super::super::System::new(super::super::SUN);
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0));
        let initial = system.projection(rect);
        let pointer = rect.center() + vec2(180.0, -40.0);
        let mut frame = |events| {
            navigate_frame(&ctx, &mut system, rect, None, events);
            (
                system.star_camera.eye(),
                system
                    .star_camera
                    .foreground(rect, system.projection(rect))
                    .map(|(plane, _)| (plane.scale, plane.project([0.0; 3]).0)),
                system.star_camera.aperture(WIDE_APERTURE),
            )
        };
        assert_eq!(frame(vec![egui::Event::PointerMoved(pointer)]).0, None);
        let (eye, foreground, aperture) = frame(vec![egui::Event::Zoom(1.05)]);
        assert!(eye.is_some());
        let (scale, sun) = foreground.unwrap();
        assert!(scale > initial.scale);
        assert!(sun.distance(pointer) > rect.center().distance(pointer));
        assert!(aperture < WIDE_APERTURE);
        let (eye, foreground, _) = frame(vec![egui::Event::Zoom(1.06)]);
        assert!(eye.is_some());
        assert!(foreground.is_none());
        assert_eq!(
            frame(vec![egui::Event::Zoom(0.5)]),
            (None, None, WIDE_APERTURE)
        );
    }

    #[test]
    fn selecting_a_star_places_the_pivot_at_its_catalog_distance_without_moving_the_eye() {
        let star = clip_geography::sky::gaia::Source {
            source_id: 42,
            ra: 0.0,
            dec: 0.0,
            phot_g_mean_mag: 4.67,
            bp_rp: Some(0.95),
            parallax: Some(100.0),
            parallax_error: Some(0.1),
            pmra: None,
            pmdec: None,
            has_xp_sampled: false,
        }
        .star();
        let mut camera = Camera::default();
        let mut angles = [0.0; 2];
        camera.select(&star, &mut angles);
        assert!(camera.eye().is_none());
        assert!((angles[0] - std::f64::consts::FRAC_PI_2).abs() < 1e-7);
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0));
        assert!(camera.resolved_star(rect, 0.60).is_none());
        let orbit = camera.orbit.as_mut().unwrap();
        assert_eq!(orbit.pivot, [10.0, 0.0, 0.0]);
        orbit.radius = 2.0 * star.estimated_radius_parsecs().unwrap();
        let (direction, angular, color) = camera.resolved_star(rect, 0.60).unwrap();
        assert_eq!(direction, [1.0, 0.0, 0.0]);
        assert!((angular - 0.5).abs() < 1e-6);
        assert_eq!(color, star.display_color());
    }

    #[test]
    fn binary_approach_frames_orbits_tracks_each_disk_and_returns_to_pair() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1200., 800.));
        for pair in sky::binary::PAIRS {
            let mut system = super::super::System::new(super::super::SUN);
            let ctx = egui::Context::default();
            let mut initial = [egui::Vec2::ZERO; 2];
            for (n, member) in [None, Some(0), Some(1), None].into_iter().enumerate() {
                let start = 1. + n as f64 * 3.;
                system.select_star(&pair.star(member));
                system.star_camera.start_approach(start);
                navigate_frame(&ctx, &mut system, rect, Some(start + 2.), Vec::new());
                for day in [0., pair.period * 0.31, -pair.period * 0.15] {
                    system.star_camera.day = day;
                    let sky = system.backdrop(
                        rect,
                        system.projection(rect),
                        [day as f32, 0.],
                        None,
                        false,
                        0.,
                    );
                    let scene = sky.binary.unwrap();
                    let view = sky.star_view(rect);
                    if let Some(i) = member {
                        assert!(
                            (scene.angular[i] - 1. / 6.5).abs() < 0.001,
                            "{} {i}",
                            pair.name
                        );
                        assert!(view.offset(scene.rays[i]).unwrap().length() < 0.01);
                    } else {
                        for (i, ray) in scene.rays.into_iter().enumerate() {
                            let offset = view.offset(ray).unwrap();
                            if day == 0. {
                                if n == 0 {
                                    initial[i] = offset;
                                } else {
                                    assert!((initial[i] - offset).length() < 0.1, "{}", pair.name);
                                }
                            }
                            assert!(rect.contains(rect.center() + offset), "{}", pair.name);
                        }
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "uses installed exoplanet and ATNF packs under LITTLE_CLIP_STAR_FIXTURE"]
    fn finder_to_surface_and_back_for_stellar_systems() {
        let assets = std::sync::Arc::new(
            sky::Assets::load(std::path::Path::new(
                &std::env::var_os("LITTLE_CLIP_STAR_FIXTURE").unwrap(),
            ))
            .unwrap(),
        );
        let catalog = assets.star_catalog().unwrap();
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1200., 800.));
        let mut system = super::super::System::new(super::super::SUN);
        let mut start = 1.;
        for query in [
            "trappist-1",
            "trappist-1 e",
            "trappist-1",
            "proxima centauri b",
            "55 cancri e",
            "kepler-16 b",
            "hr 8799 b",
            "crab pulsar",
            "sgr 1806-20",
            "sagittarius a*",
            "s2",
            "m87*",
            "hl tau",
            "cygnus x-1",
            "w uma",
            "tycho",
            "luhman 16",
            "cas a",
            "alpha centauri triple",
        ] {
            let hits = finder::search(
                query,
                Some(catalog),
                None,
                None,
                &[],
                &std::sync::atomic::AtomicBool::new(false),
            );
            let hit = hits.first().unwrap_or_else(|| panic!("missing {query}"));
            let finder::Target::CatalogStar(star) = &hit.target else {
                panic!("{query}: {}", hit.label)
            };
            let focus = star
                .stellar
                .as_ref()
                .unwrap_or_else(|| panic!("{query}: {}", hit.label));
            if query == "trappist-1" {
                assert_eq!(focus.system.bodies.len(), 8);
                assert_eq!(focus.member, None);
            }
            if query == "trappist-1 e" {
                let model = focus.body().unwrap().appearance.unwrap();
                assert_eq!(model[0], 1.);
                assert!(model[3] >= 0.5);
            }
            if query == "kepler-16 b" {
                assert_eq!(focus.body().unwrap().kind, sky::stellar::Kind::Planet);
            }
            system.select_star(star);
            system.star_camera.start_approach(start);
            navigate_frame(&ctx, &mut system, rect, Some(start + 2.), Vec::new());
            start += 3.;
            let frame = system.backdrop(
                rect,
                system.projection(rect),
                [0.; 2],
                Some(assets.clone()),
                false,
                0.,
            );
            let scene = frame.stellar.as_ref().unwrap();
            let view = frame.star_view(rect);
            if let Some(i) = focus.member {
                assert!(
                    view.offset(scene.rays[i]).unwrap().length() < 0.1,
                    "{query}"
                );
                assert!(scene.angular(i) > 0.01, "{query}");
            } else {
                for &ray in &scene.rays {
                    assert!(
                        rect.contains(rect.center() + view.offset(ray).unwrap()),
                        "{query}"
                    );
                }
            }
            camera_frame(&ctx, rect, Some(start), vec![], |response| {
                system.star_guide(&response.ctx, rect, &frame)
            });
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires a private surfaceless EGL context"]
    fn stellar_production_frames_reach_the_gpu() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(512., 384.));
        let mut system = super::super::System::new(super::super::SUN);
        let frames = sky::stellar::FEATURED
            .iter()
            .enumerate()
            .map(|(n, target)| {
                let start = 3. * n as f64 + 1.;
                system.select_star(&target.target(Some(0)));
                system.star_camera.start_approach(start);
                navigate_frame(&ctx, &mut system, rect, Some(start + 2.), Vec::new());
                system.backdrop(rect, system.projection(rect), [0.; 2], None, false, 0.)
            });
        gpu::tests::check_stellar_frames(frames);
    }

    #[test]
    fn vega_approach_resolves_the_disk_and_leaves_the_sun_behind() {
        let star = Star {
            stellar: None,
            binary: None,
            id: 90979,
            gaia_id: None,
            gaia_spectrum: false,
            gaia_color: None,
            parallax_mas: None,
            direction: [0.1251, -0.7694, 0.6264],
            name: "Vega".into(),
            hip: Some(91262),
            hr: Some(7001),
            magnitude: 0.03,
            color_index: Some(-0.001),
            luminosity_solar: Some(49.93),
            spectral_type: "A0Vvar".into(),
            distance_parsecs: Some(7.6787),
            proper_motion_mas_yr: [None; 2],
        };
        let mut system = super::super::System::new(super::super::SUN);
        system.select_star(&star);
        system.star_camera.start_approach(1.0);
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0));
        navigate_frame(&ctx, &mut system, rect, Some(3.0), Vec::new());
        let projection = system.projection(rect);
        let backdrop = system.backdrop(rect, projection, [0.0; 2], None, false, 0.0);
        assert_eq!(backdrop.star_tint, Some(star.display_color()));
        assert!((backdrop.sun.1 - 1.0 / 6.5).abs() < 1e-6);
        let eye = backdrop.star_eye.unwrap();
        assert!((eye.into_iter().map(|v| v * v).sum::<f32>().sqrt() - 7.6787).abs() < 1e-3);
        let view = backdrop.star_view(rect);
        let (_, target_ray) = backdrop.star_target.unwrap();
        assert!(view.offset(target_ray).unwrap().length() < 0.1);
        assert!(view.offset(eye.map(|v| -v)).is_none());
        for (step, preset) in [VegaView::Disk, VegaView::Equator, VegaView::Surface]
            .into_iter()
            .enumerate()
        {
            let start = 4. + 3. * step as f64;
            let mut direction = [system.yaw, system.elevation];
            system.star_camera.vega_view(preset, &mut direction, start);
            [system.yaw, system.elevation] = direction;
            navigate_frame(&ctx, &mut system, rect, Some(start + 2.), Vec::new());
            let view = system.backdrop(rect, system.projection(rect), [0.; 2], None, false, 0.);
            let (_, ray) = view.star_target.unwrap();
            assert!(view.vega && view.star_view(rect).offset(ray).unwrap().length() < 0.1);
            if step == 0 {
                assert!(
                    (system.star_camera.range().unwrap() * AU_PER_PARSEC as f32 - 390.).abs()
                        < 0.001
                );
                assert!(view.star_tint.is_none());
            } else {
                assert!((view.sun.1 - 1. / 5.2).abs() < 0.001);
            }
        }
    }
}
