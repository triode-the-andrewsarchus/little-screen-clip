use super::{Projection, SUN, gpu, satellites};
use chrono::{DateTime, Utc};
use clip_geography::solar::{
    scene_day,
    small_bodies::{self, DIRECTORY, Population, SmallBody},
};
use egui::{self, Color32, Pos2, Rect, Stroke};
use little_clip_core::{
    BackgroundJobs,
    geography::trajectory::Trajectory,
    jobs::{Pool, task::Task},
};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

mod ephemeris;
mod markers;
use markers::{MarkerLayers, marker_color};
pub(in crate::file_manager::geography) mod shape;
mod spacecraft;

struct Bookmark {
    title: &'static str,
    designation: &'static str,
    date: &'static str,
    file: &'static str,
}

const BOOKMARKS: [Bookmark; 4] = [
    Bookmark {
        title: "Halley · 1986",
        designation: "1P",
        date: "1986-02-09T00:00:00Z",
        file: "halley-1986.json",
    },
    Bookmark {
        title: "Hale–Bopp · 1997",
        designation: "1995 O1",
        date: "1997-03-29T00:00:00Z",
        file: "hale-bopp-1997.json",
    },
    Bookmark {
        title: "NEOWISE · 2020",
        designation: "2020 F3",
        date: "2020-07-03T00:00:00Z",
        file: "neowise-2020.json",
    },
    Bookmark {
        title: "Rosetta at 67P · 2015",
        designation: "67P",
        date: "2015-08-13T00:00:00Z",
        file: "rosetta-67p.json",
    },
];

// A catalog read and an interactive orbit update can run concurrently, even
// while the separate planet preview lane is decoding large surface textures.
static ORBIT_JOBS: std::sync::LazyLock<BackgroundJobs> =
    std::sync::LazyLock::new(|| BackgroundJobs::shared(Pool::Compute, 2, 2));

#[derive(Default)]
pub(in crate::file_manager::geography) struct Catalog {
    // Keep this prefix shared and in the same order when adding the rest of
    // the catalog. Picks, Find results and positions all use these indices.
    belt: Arc<[SmallBody]>,
    additional: Vec<SmallBody>,
    modeled_start: usize,
    flybys: [Option<Trajectory>; 4],
    shapes: [Option<Arc<shape::Mesh>>; 4],
    rosetta: Option<spacecraft::PathSamples>,
    error: Option<String>,
}

impl Catalog {
    fn iter(&self) -> impl Iterator<Item = &SmallBody> {
        self.belt.iter().chain(&self.additional)
    }

    pub fn known(&self) -> impl Iterator<Item = &SmallBody> {
        self.iter().take(self.modeled_start)
    }

    fn body(&self, index: usize) -> &SmallBody {
        self.belt
            .get(index)
            .unwrap_or_else(|| &self.additional[index - self.belt.len()])
    }

    fn load_belt(root: &Path) -> Self {
        match small_bodies::load(root, "main-belt.csv") {
            Ok(belt) => Self {
                modeled_start: belt.len(),
                belt: belt.into(),
                ..Default::default()
            },
            Err(error) => Self {
                error: Some(format!("main-belt.csv: {error}")),
                ..Default::default()
            },
        }
    }

    fn with_details(&self, root: &Path, cancel: &AtomicBool) -> Self {
        let mut catalog = Self {
            belt: self.belt.clone(),
            error: self.error.clone(),
            ..Default::default()
        };
        for file in ["comets.csv", "known-tnos.csv", "modeled-tnos.csv"] {
            if cancel.load(Ordering::Relaxed) {
                return catalog;
            }
            if file == "modeled-tnos.csv" {
                catalog.modeled_start = catalog.belt.len() + catalog.additional.len();
            }
            match small_bodies::load(root, file) {
                Ok(mut data) => {
                    if file == "known-tnos.csv" {
                        // The four candidates now have their own permanent markers.
                        // Preserve the older entries that support separate shape studies.
                        let candidates: Vec<_> = satellites(SUN)
                            .filter(|world| world.dwarf_candidate)
                            .filter_map(|world| world.minor_planet_number())
                            .map(|n| n.to_string())
                            .collect();
                        data.retain(|body| {
                            !candidates.iter().any(|n| n == body.designation.as_ref())
                        });
                    }
                    catalog.additional.extend(data);
                }
                Err(error) => {
                    catalog
                        .error
                        .get_or_insert_with(|| format!("{file}: {error}"));
                }
            }
        }
        let assets = root.join(DIRECTORY);
        catalog.flybys = BOOKMARKS.each_ref().map(|bookmark| {
            Trajectory::read_if_identified(&assets.join(bookmark.file), cancel)
                .ok()
                .flatten()
        });
        catalog.rosetta = spacecraft::PathSamples::load(&assets.join("rosetta-relative.csv")).ok();
        catalog.shapes = shape::KNOWN.each_ref().map(|known| {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            known.geometry(&assets).ok()
        });
        catalog
    }

    fn shape(&self, body: &SmallBody) -> Option<(&shape::Known, &std::sync::Arc<shape::Mesh>)> {
        shape::KNOWN
            .iter()
            .zip(&self.shapes)
            .find_map(|(known, mesh)| {
                (body.designation.as_ref() == known.designation).then_some((known, mesh.as_ref()?))
            })
    }

    fn rosetta_at(&self, body: &SmallBody, time: DateTime<Utc>) -> Option<[f64; 3]> {
        (body.designation.as_ref() == "67P").then_some(())?;
        self.rosetta.as_ref()?.at(time)
    }

    fn position(&self, index: usize, time: DateTime<Utc>) -> [f64; 3] {
        self.flyby(index)
            .and_then(|flyby| flyby.position_at(time))
            .unwrap_or_else(|| self.body(index).at(scene_day(time)))
    }

    fn flyby(&self, index: usize) -> Option<&Trajectory> {
        BOOKMARKS
            .iter()
            .position(|bookmark| *self.body(index).designation == *bookmark.designation)
            .and_then(|index| self.flybys[index].as_ref())
    }
}

#[derive(Default)]
pub(in crate::file_manager::geography) struct Library {
    pub catalog: Option<Arc<Catalog>>,
    job: Option<Task<Catalog>>,
    complete: bool,
    root: std::path::PathBuf,
}

#[derive(Default)]
pub(super) struct State {
    catalog: Option<Arc<Catalog>>,
    root: std::path::PathBuf,
    precise: ephemeris::Cache,
    pub layers: MarkerLayers,
    pub selected: Option<usize>,
    pub closeup: bool,
    pub close_radius: f64,
    click_candidates: Vec<(Pos2, usize)>,
    positions: Option<Positions>,
    pose_job: Option<Task<Positions>>,
}

struct Positions {
    day: f64,
    points: Vec<[f64; 3]>,
}

impl Library {
    pub fn poll(&mut self, ctx: &egui::Context, root: &Path) {
        if self.root != root {
            *self = Self {
                root: root.to_owned(),
                ..Default::default()
            };
        }
        if let Some(result) = self.job.as_ref().and_then(Task::poll) {
            self.job = None;
            if let Ok(catalog) = result {
                self.complete = self.catalog.is_some();
                self.catalog = Some(Arc::new(catalog));
            }
        }
        if self.complete {
            return;
        }
        if self.job.is_none() {
            let root = root.to_owned();
            let belt = self.catalog.clone();
            self.job = Some(Task::start(
                &ORBIT_JOBS,
                Duration::from_secs(40),
                move |cancel| match belt {
                    None => Catalog::load_belt(&root),
                    Some(belt) => belt.with_details(&root, cancel),
                },
            ));
        }
        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

impl State {
    pub fn configure(&mut self, root: &Path, catalog: Option<&Arc<Catalog>>) {
        if self.root != root {
            *self = Self {
                root: root.to_owned(),
                layers: self.layers,
                ..Default::default()
            };
        }
        self.catalog = catalog.cloned();
    }

    pub fn select(&mut self, index: usize) -> bool {
        if !self
            .catalog
            .as_ref()
            .is_some_and(|catalog| index < catalog.modeled_start)
        {
            return false;
        }
        self.selected = Some(index);
        self.closeup = false;
        true
    }

    pub fn update_positions(&mut self, ctx: &egui::Context, time: DateTime<Utc>) {
        let Some(catalog) = &self.catalog else { return };
        if !self.layers.active() || self.closeup {
            self.pose_job = None;
            return;
        }
        if let Some(result) = self.pose_job.as_ref().and_then(Task::poll) {
            self.pose_job = None;
            if let Ok(snapshot) = result {
                self.positions = Some(snapshot);
            }
        }
        let count = self.layers.position_count(catalog);
        let day = (scene_day(time) * 240.0).round() / 240.0;
        if self.pose_job.is_none()
            && self
                .positions
                .as_ref()
                .is_none_or(|positions| positions.day != day || positions.points.len() < count)
        {
            let catalog = Arc::clone(catalog);
            self.pose_job = Some(Task::start(
                &ORBIT_JOBS,
                Duration::from_secs(4),
                move |cancel| {
                    let points = catalog
                        .iter()
                        .take(count)
                        .take_while(|_| !cancel.load(Ordering::Relaxed))
                        .map(|body| body.at(day))
                        .collect();
                    Positions { day, points }
                },
            ));
        }
        if self.pose_job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(24));
        }
    }

    pub fn flybys(&mut self, ui: &mut egui::Ui) -> Option<DateTime<Utc>> {
        if let Some(catalog) = &self.catalog {
            if let Some(error) = &catalog.error {
                ui.label(error);
            }
            for (index, bookmark) in BOOKMARKS.iter().enumerate() {
                let target = catalog
                    .known()
                    .position(|body| body.designation.as_ref() == bookmark.designation);
                let available = catalog.flybys[index].is_some() && target.is_some();
                if ui
                    .add_enabled(available, egui::Button::new(bookmark.title))
                    .clicked()
                {
                    self.selected = target;
                    self.closeup = false;
                    ui.close();
                    return bookmark.date.parse().ok();
                }
            }
        } else {
            ui.spinner();
        }
        None
    }

    pub fn download(&mut self, ui: &mut egui::Ui, time: DateTime<Utc>) {
        if let (Some(index), Some(catalog)) = (self.selected, &self.catalog) {
            let body = catalog.body(index);
            ui.strong(format!("{} · {}", body.name, time.date_naive()));
            self.precise.show(ui, &self.root, index, body, time);
            if self.precise.available(index, time).is_some() {
                ui.small("Horizons vectors installed");
            }
        }
    }

    pub fn inspector(&mut self, ui: &mut egui::Ui, time: DateTime<Utc>) {
        let (Some(index), Some(catalog)) = (self.selected, &self.catalog) else {
            return;
        };
        let body = catalog.body(index);
        ui.horizontal_wrapped(|ui| {
            ui.strong(body.name.as_ref());
            ui.label(body.population.label());
            ui.label(body.source.as_ref());
            let historical = catalog.flyby(index).is_some_and(|flyby| {
                let [first, last] = flyby.range();
                (first..=last).contains(&time)
            });
            if !historical {
                self.precise.show(ui, &self.root, index, body, time);
            }
            let precise = historical || self.precise.available(index, time).is_some();
            ui.label(if precise {
                "JPL Horizons vectors"
            } else {
                "Osculating elements"
            });
            if let Some(diameter) = body.diameter_km {
                ui.label(format!("Diameter {diameter:.2} km · catalog estimate"));
            } else if let Some(h) = body.absolute_magnitude {
                ui.label(format!("Diameter unknown · H {h:.1}"));
            } else {
                ui.label("Diameter unknown");
            }
            let measured = catalog.shape(body);
            if measured.is_some() || body.diameter_km.is_some() {
                let label = measured.map_or("Procedural shape", |(known, _)| known.credit);
                ui.label(label);
                if ui
                    .button(if self.closeup {
                        "Back to orbit"
                    } else {
                        "Approach"
                    })
                    .clicked()
                {
                    self.closeup = !self.closeup;
                    self.close_radius = measured.map_or_else(
                        || body.diameter_km.unwrap_or(1.0) * 2.5,
                        |(known, _)| known.framing_km,
                    );
                }
            }
            if let Some(position) = catalog.rosetta_at(body, time) {
                let distance = norm(position);
                ui.label(format!(
                    "Rosetta {:.0} km from 67P · JPL Horizons",
                    distance
                ));
                if ui.button("Frame Rosetta and 67P").clicked() {
                    self.closeup = true;
                    self.close_radius = 1.3 * distance.max(8.0);
                }
            }
            if ui.button("Clear").clicked() {
                self.selected = None;
                self.closeup = false;
            }
        });
    }

    pub fn center_on_selected(&self, time: DateTime<Utc>) -> Option<[f64; 3]> {
        let index = self.selected?;
        let catalog = self.catalog.as_ref()?;
        Some(
            self.precise
                .available(index, time)
                .and_then(|path| path.position_at(time))
                .unwrap_or_else(|| catalog.position(index, time)),
        )
    }

    pub fn pick(&mut self, response: &egui::Response) -> bool {
        let Some(pointer) = response.hover_pos() else {
            return false;
        };
        let hit = self
            .click_candidates
            .iter()
            .map(|&(point, index)| (pointer.distance_sq(point), index))
            .filter(|&(distance, _)| distance <= 25.0)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, index)) = hit {
            if response.clicked() {
                self.selected = Some(index);
                self.closeup = false;
            }
            if let Some(catalog) = &self.catalog {
                egui::Tooltip::for_widget(response).at_pointer().show(|ui| {
                    ui.label(catalog.body(index).name.as_ref());
                });
            }
        }
        hit.is_some()
    }

    pub fn paint(&mut self, painter: &egui::Painter, projection: Projection, time: DateTime<Utc>) {
        self.click_candidates.clear();
        let Some(catalog) = &self.catalog else { return };
        if self.layers.active()
            && let Some(snapshot) = &self.positions
        {
            let (mesh, hits) = self.layers.project(
                catalog,
                snapshot,
                self.selected,
                projection,
                painter.clip_rect(),
            );
            self.click_candidates = hits;
            painter.add(egui::Shape::mesh(mesh));
        }
        if let Some(index) = self.selected {
            paint_selected(
                painter,
                projection,
                catalog,
                self.precise.available(index, time),
                index,
                time,
            );
        }
    }

    pub fn paint_closeup(
        &self,
        ui: &egui::Ui,
        rect: Rect,
        projection: Projection,
        time: DateTime<Utc>,
    ) {
        let (Some(catalog), Some(index)) = (&self.catalog, self.selected) else {
            return;
        };
        let body = catalog.body(index);
        let position = self
            .center_on_selected(time)
            .unwrap_or_else(|| catalog.position(index, time));
        let distance = norm(position);
        let painter = ui.painter_at(rect);
        let px_per_km = f64::from(rect.size().min_elem()) * 0.5 / self.close_radius;
        if body.population == Population::Comet {
            paint_activity(
                &painter,
                rect.center(),
                projection,
                position,
                dust_direction(body, time, position, projection),
                body.modeled_activity(distance),
                14.0,
                rect.size().min_elem() * 0.7,
            );
        }
        let known = catalog.shape(body);
        let _ = gpu::paint_nucleus(
            ui,
            rect,
            shape::View {
                mesh: known.map(|(_, mesh)| std::sync::Arc::clone(mesh)),
                procedural_diameter: body.diameter_km,
                seed: shape::seed(&body.designation),
                axes: projection.axes(),
                sun: position.map(|v| (-v / distance.max(1e-9)) as f32),
                radius_scale: (2.0 * px_per_km) as f32 / rect.size().min_elem(),
                spin: known.map_or(0.0, |(known, _)| {
                    (scene_day(time) * 24.0 / known.period_hours).rem_euclid(1.0) as f32
                        * std::f32::consts::TAU
                }),
                body_basis: known.map_or(
                    [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                    |(known, _)| known.basis(),
                ),
            },
        );
        if let Some(position) = catalog.rosetta_at(body, time) {
            let local = Projection {
                center: [f64::from(rect.center().x), f64::from(rect.center().y)],
                scale: px_per_km,
                ..projection
            };
            let craft = local.project(position).0;
            if rect.contains(craft) {
                painter.line_segment([rect.center(), craft], Stroke::new(0.8, Color32::GRAY));
                painter.circle_filled(craft, 3.0, Color32::from_rgb(179, 223, 255));
                painter.text(
                    craft + egui::vec2(6.0, -4.0),
                    egui::Align2::LEFT_BOTTOM,
                    "Rosetta",
                    egui::FontId::proportional(11.0),
                    Color32::from_rgb(179, 223, 255),
                );
            }
        }
        painter.text(
            rect.left_bottom() + egui::vec2(12.0, -12.0),
            egui::Align2::LEFT_BOTTOM,
            if body.population == Population::Comet {
                "Modeled coma, tails and orientation"
            } else {
                "Estimated orientation"
            },
            egui::FontId::proportional(12.0),
            Color32::LIGHT_GRAY,
        );
    }
}

fn paint_selected(
    painter: &egui::Painter,
    projection: Projection,
    catalog: &Catalog,
    precise: Option<&Trajectory>,
    index: usize,
    time: DateTime<Utc>,
) {
    let body = catalog.body(index);
    let position = precise
        .and_then(|path| path.position_at(time))
        .unwrap_or_else(|| catalog.position(index, time));
    let day = scene_day(time);
    let mut samples = Vec::new();
    if let Some(flyby) = precise.or_else(|| {
        catalog.flyby(index).filter(|flyby| {
            let [start, stop] = flyby.range();
            (start..=stop).contains(&time)
        })
    }) {
        samples.extend(flyby.positions());
    } else {
        let e = body.elements.e;
        let a = body.elements.q / (1.0 - e);
        let span = if e < 0.98 {
            (365.256 * a.powf(1.5)).min(100_000.0)
        } else {
            1500.0
        };
        samples.extend((0..=180).map(|i| body.at(day + (f64::from(i) / 180.0 - 0.5) * span)));
    }
    let points = samples
        .into_iter()
        .map(|sample| projection.project(sample).0)
        .collect();
    let color = marker_color(body.population);
    painter.add(egui::Shape::line(
        points,
        Stroke::new(1.0, color.gamma_multiply(0.65)),
    ));
    let point = projection.project(position).0;
    if painter.clip_rect().contains(point) {
        if body.population == Population::Comet {
            paint_activity(
                painter,
                point,
                projection,
                position,
                dust_direction(body, time, position, projection),
                body.modeled_activity(norm(position)),
                4.0,
                45.0,
            );
        }
        painter.circle_stroke(point, 6.0, Stroke::new(1.2, color));
        painter.text(
            point + egui::vec2(9.0, 0.0),
            egui::Align2::LEFT_CENTER,
            body.name.as_ref(),
            egui::FontId::proportional(11.0),
            color,
        );
    }
}

fn norm(v: [f64; 3]) -> f64 {
    v.into_iter().map(|v| v * v).sum::<f64>().sqrt()
}

fn dust_direction(
    body: &SmallBody,
    time: DateTime<Utc>,
    position: [f64; 3],
    projection: Projection,
) -> f32 {
    let forward = body.at(scene_day(time) + 0.1);
    let current = body.at(scene_day(time));
    let motion = std::array::from_fn(|i| forward[i] - current[i]);
    let [x, y, _] = projection.relative(motion);
    let [sx, sy, _] = projection.relative(position);
    let away = egui::vec2(sx as f32, sy as f32).normalized();
    let tangent = egui::vec2(x as f32, y as f32).normalized();
    -away.rot90().dot(tangent)
}

fn paint_activity(
    painter: &egui::Painter,
    point: Pos2,
    projection: Projection,
    position: [f64; 3],
    dust_side: f32,
    activity: f32,
    coma: f32,
    tail: f32,
) {
    if activity < 0.05 {
        return;
    }
    let [x, y, _] = projection.relative(position);
    let away = egui::vec2(x as f32, y as f32).normalized();
    let cross = away.rot90();
    let length = tail * activity.sqrt();
    let mut mesh = egui::Mesh::default();
    for (curvature, width, color) in [
        (0.0, 0.045, Color32::from_rgb(122, 184, 255)),
        (0.45 * dust_side, 0.19, Color32::from_rgb(226, 196, 156)),
    ] {
        let base = mesh.vertices.len() as u32;
        for step in 0..=20 {
            let t = step as f32 / 20.0;
            let center = point + (away * t + cross * (curvature * t * t)) * length;
            let edge = cross * (t * width * length + coma * 0.18);
            mesh.colored_vertex(center - edge, Color32::TRANSPARENT);
            mesh.colored_vertex(
                center,
                color.gamma_multiply(activity * 0.6 * (1.0 - t).powi(2)),
            );
            mesh.colored_vertex(center + edge, Color32::TRANSPARENT);
        }
        for step in 0..20 {
            let a = base + step * 3;
            for k in [a, a + 1] {
                mesh.add_triangle(k, k + 1, k + 3);
                mesh.add_triangle(k + 1, k + 4, k + 3);
            }
        }
    }
    let base = mesh.vertices.len() as u32;
    let coma_color = Color32::from_rgb(113, 222, 194);
    for ring in 0..=4 {
        let t = ring as f32 / 4.0;
        let color = coma_color.gamma_multiply(0.32 * activity * (1.0 - t).powi(2));
        for angle in 0..24 {
            let theta = angle as f32 / 24.0 * std::f32::consts::TAU;
            mesh.colored_vertex(point + egui::Vec2::angled(theta) * (coma * 1.8 * t), color);
        }
    }
    for ring in 0..4 {
        for angle in 0..24 {
            let start = base + ring * 24;
            let a = start + angle;
            let b = start + (angle + 1) % 24;
            mesh.add_triangle(a, b, a + 24);
            mesh.add_triangle(b, b + 24, a + 24);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires prepared Solar System catalogs in LITTLE_CLIP_STAR_FIXTURE"]
    fn installed_asteroid_belt_startup() {
        let root = std::path::PathBuf::from(std::env::var_os("LITTLE_CLIP_STAR_FIXTURE").unwrap());
        let maps = Arc::new(super::super::assets::MapCache::new(root.clone()));
        let mut library = Library::default();
        let mut system = super::super::System::new(super::super::SUN);
        let ctx = egui::Context::default();
        let time = Utc::now();
        let start = std::time::Instant::now();
        while system.small.positions.is_none() {
            library.poll(&ctx, &root);
            system.small.configure(&root, library.catalog.as_ref());
            system.poll_maps(&ctx, &root, 0, None, &maps);
            system.small.update_positions(&ctx, time);
            assert!(start.elapsed() < Duration::from_secs(45));
            std::thread::sleep(Duration::from_millis(5));
        }
        let belt = library.catalog.as_ref().unwrap().belt.clone();
        let snapshot = system.small.positions.as_ref().unwrap();
        eprintln!(
            "First {} positions in {:?}",
            snapshot.points.len(),
            start.elapsed()
        );
        assert!(belt.len() > 30_000);
        assert_eq!(snapshot.points.len(), belt.len());
        let ceres = belt
            .iter()
            .position(|body| body.designation.as_ref() == "1")
            .unwrap();
        let position = snapshot.points[ceres];
        assert!(system.small.select(ceres));
        system.small.layers.other = true;
        while !library.complete
            || system.small.positions.as_ref().unwrap().points.len() == belt.len()
        {
            library.poll(&ctx, &root);
            system.small.configure(&root, library.catalog.as_ref());
            system.small.update_positions(&ctx, time);
            assert_eq!(
                system.small.positions.as_ref().unwrap().points[ceres],
                position
            );
            assert!(start.elapsed() < Duration::from_secs(45));
            std::thread::sleep(Duration::from_millis(5));
        }
        let full = library.catalog.unwrap();
        assert!(Arc::ptr_eq(&belt, &full.belt));
        assert_eq!(
            full.body(system.small.selected.unwrap()).name.as_ref(),
            "Ceres"
        );
        assert_eq!(
            system.small.positions.unwrap().points.len(),
            full.modeled_start
        );
    }

    #[test]
    fn scrubbing_keeps_the_last_complete_markers_visible_and_pickable() {
        egui::__run_test_ui(|ui| {
            let catalog = Catalog {
                additional: vec![SmallBody {
                    designation: "1P".into(),
                    name: "Halley".into(),
                    population: Population::Comet,
                    source: "fixture".into(),
                    diameter_km: None,
                    absolute_magnitude: None,
                    elements: small_bodies::Elements {
                        q: 0.6,
                        e: 0.96,
                        inclination: 0.0,
                        node: 0.0,
                        apsis: 0.0,
                        perihelion_jd: 2_451_545.0,
                    },
                    resonance: None,
                    comet_photometry: [None; 2],
                }],
                modeled_start: 1,
                ..Default::default()
            };
            let painter = ui.painter_at(Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 300.0)));
            let mut state = State {
                catalog: Some(Arc::new(catalog)),
                positions: Some(Positions {
                    day: 0.0,
                    points: vec![[0.6, 0.0, 0.0]],
                }),
                ..Default::default()
            };
            let catalog = state.catalog.as_ref().unwrap();
            assert_eq!(state.layers.position_count(catalog), 0);
            state.layers.other = true;
            assert_eq!(state.layers.position_count(catalog), 1);
            let projection = Projection {
                center: [200.0, 150.0],
                scale: 100.0,
                yaw: [0.0, 1.0],
                elevation: [0.0, 1.0],
            };
            state.paint(&painter, projection, BOOKMARKS[0].date.parse().unwrap());
            assert_eq!(state.click_candidates, [(egui::pos2(260.0, 150.0), 0)]);
        });
    }

    #[test]
    #[ignore = "requires prepared Solar System catalogs in LITTLE_CLIP_STAR_FIXTURE"]
    fn installed_assets_supply_all_four_flybys_and_measured_shapes() {
        let root = std::env::var_os("LITTLE_CLIP_STAR_FIXTURE").expect("Set the fixture root");
        let catalog = Catalog::load_belt(Path::new(&root))
            .with_details(Path::new(&root), &AtomicBool::new(false));
        assert!(catalog.error.is_none(), "{:?}", catalog.error);
        assert!(catalog.modeled_start >= 45_000);
        for number in ["50000", "90377", "90482", "225088"] {
            assert!(!catalog.known().any(|b| b.designation.as_ref() == number));
        }
        assert!(catalog.known().any(|b| b.designation.as_ref() == "136108"));
        for (index, bookmark) in BOOKMARKS.iter().enumerate() {
            let time: DateTime<Utc> = bookmark.date.parse().unwrap();
            let vectors = catalog.flybys[index].as_ref().expect(bookmark.file);
            assert!(vectors.position_at(time).is_some(), "{}", bookmark.title);
            let body = catalog
                .known()
                .find(|body| body.designation.as_ref() == bookmark.designation)
                .expect(bookmark.designation);
            assert_eq!(body.population, Population::Comet);
        }
        assert!(catalog.shapes.iter().all(Option::is_some));
        let time = BOOKMARKS[3].date.parse().unwrap();
        let position = catalog.rosetta.as_ref().unwrap().at(time).unwrap();
        assert!((100.0..1000.0).contains(&norm(position)));
    }
}
