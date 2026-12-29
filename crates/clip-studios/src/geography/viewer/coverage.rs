//! Receive estimates are a viewer overlay. Inputs and the retained terrain
//! snapshot own each job, so panning never restarts a sweep.
use super::{AssetsDialogTab, Viewer};
use clip_geography::radio::{Coverage, Link, MAX_RADIUS_KM, Reception, Site};
use clip_ui::{
    buttons::ButtonRole::{Primary, Secondary},
    ui_ext::{legend_item, section_header},
};
use egui::{Color32, Pos2, Rect, Ui, pos2};
use little_clip_core::{
    BackgroundJobs,
    geography::basemap::{BasemapAssets, GlobeCamera},
    jobs::{Pool, task::Task},
    palette::AppPalette,
};
use std::{
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

static SWEEPS: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::shared(Pool::Compute, 1, 2));
// A receiver's response deadline includes queue time. A sweep can take minutes.
static LINK_CHECKS: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::shared(Pool::Compute, 1, 2));

const BANDS: [(Color32, &str); 4] = [
    (Color32::from_rgb(72, 106, 185), "Below budget"),
    (Color32::from_rgb(231, 137, 46), "0–10 dB"),
    (Color32::from_rgb(242, 211, 79), "10–20 dB"),
    (Color32::from_rgb(24, 183, 143), "20+ dB"),
];

#[derive(Default)]
pub(super) struct Planner {
    pub open: bool,
    positioned: bool,
    #[cfg(feature = "docs")]
    demo_pending: bool,
    site: Site,
    link: Link,
    place: bool,
    receiver: Option<Receiver>,
    job: Option<Sweep>,
    cached: Option<Arc<Coverage>>,
    layer: Option<Layer>,
    error: Option<String>,
}

struct Receiver {
    point: [f64; 2],
    job: Option<Task<Result<Reception, String>>>,
    path: Option<Result<Reception, String>>,
}

impl Receiver {
    fn new(point: [f64; 2]) -> Self {
        Self {
            point,
            job: None,
            path: None,
        }
    }

    fn update(&mut self, ui: &mut Ui, assets: Option<&Arc<BasemapAssets>>, site: Site) {
        if self.path.is_some() {
            return;
        }
        if let Some(job) = &self.job {
            if let Some(result) = job.poll() {
                self.path =
                    Some(result.unwrap_or_else(|e| Err(format!("Link calculation · {e:?}"))));
                self.job = None;
                return;
            }
        } else if let Some(assets) = assets
            && !ui.input(|i| i.pointer.primary_down())
        {
            let assets = assets.clone();
            let point = self.point;
            let limit = Duration::from_secs(30);
            self.job = Some(
                Task::start(&LINK_CHECKS, limit, move |cancel| {
                    site.reception(point, &assets, cancel)
                })
                .with_response_deadline(limit),
            );
        }
        if self.job.is_some() {
            ui.spinner();
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
    }

    fn ui(
        &mut self,
        ui: &mut Ui,
        palette: &AppPalette,
        site: Site,
        link: Link,
        assets: Option<&Arc<BasemapAssets>>,
    ) {
        let old = self.point;
        egui::Grid::new("radio-target")
            .num_columns(2)
            .show(ui, |ui| coordinates(ui, &mut self.point));
        if self.point != old {
            *self = Self::new(self.point);
        }
        self.update(ui, assets, site);
        match &self.path {
            Some(Ok(path)) => {
                let signal = link.received(path.bearing, path.loss);
                ui.strong(format!(
                    "{signal:.1} dBm · {:+.1} dB margin",
                    link.margin(signal)
                ));
                ui.small(format!(
                    "{:.3} km · {:.1}° · {:.1} dB loss",
                    path.distance / 1000.,
                    path.bearing,
                    path.loss
                ));
                let source = if !site.terrain {
                    "Smooth Earth"
                } else if path.local_30m {
                    "Local 1″ terrain"
                } else {
                    "Coarser terrain"
                };
                ui.small(format!("{source} · {} MHz", site.mhz));
                profile(ui, site, path);
            }
            Some(Err(error)) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
                if ui
                    .add(Secondary.button("Retry", palette).compact())
                    .clicked()
                {
                    self.path = None;
                }
            }
            None => {}
        }
    }
}

// Progress belongs to one task. A retired worker cannot advance its successor.
struct Sweep {
    task: Task<Result<Plot, String>>,
    completed: Arc<AtomicUsize>,
    cached: bool,
}

impl Sweep {
    fn progress(&self, rays: usize) -> (f32, String) {
        let done = self.completed.load(Ordering::Relaxed);
        // Reserve the final 5% for the texture. A budget-only change skips tracing.
        let trace = if self.cached { 0. } else { 0.95 };
        if done < rays {
            (
                trace * done as f32 / rays as f32,
                format!("Tracing {done} / {rays} bearings"),
            )
        } else {
            let colored = (done - rays) as f32 / rays as f32;
            (trace + (1. - trace) * colored, "Coloring map".into())
        }
    }
}

struct Plot {
    coverage: Arc<Coverage>,
    image: egui::ColorImage,
    fraction: f32,
}
struct Layer {
    texture: egui::TextureHandle,
    fraction: f32,
}

impl Plot {
    fn new(
        coverage: Arc<Coverage>,
        link: Link,
        max_side: usize,
        cancel: &AtomicBool,
        completed: &AtomicUsize,
    ) -> Result<Self, String> {
        // Keep the full-resolution statistics even if the display needs a smaller texture.
        let width = coverage.steps.min(max_side);
        let height = coverage.rays.min(max_side);
        let mut pixels = vec![Color32::TRANSPARENT; width * height];
        let mut known = 0u64;
        let mut served = 0u64;
        for (ray, row) in coverage.signals(link).enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            let start = (ray * height / coverage.rays) * width;
            for (i, signal) in row.enumerate() {
                let pixel = &mut pixels[start + i * width / coverage.steps];
                let Some(signal) = signal else {
                    *pixel = Color32::TRANSPARENT;
                    continue;
                };
                let margin = link.margin(signal);
                // A radial cell's area is proportional to the difference
                // of squared radii, not the number of samples on the ray.
                let area = 2 * i as u64 + 1;
                known += area;
                let band = [0., 10., 20.].partition_point(|&cut| margin >= cut);
                if band > 0 {
                    served += area
                }
                *pixel = BANDS[band].0;
            }
            completed.store(coverage.rays + ray + 1, Ordering::Relaxed);
        }
        Ok(Self {
            image: egui::ColorImage::new([width, height], pixels),
            coverage,
            fraction: served as f32 / known.max(1) as f32,
        })
    }
}

impl Planner {
    pub(super) fn invalidate(&mut self) {
        if let Some(rx) = &mut self.receiver {
            *rx = Receiver::new(rx.point);
        }
        self.job = None;
        self.cached = None;
        self.layer = None;
        self.error = None;
    }

    pub(super) fn suspend(&mut self) {
        if let Some(rx) = &mut self.receiver {
            rx.job = None;
        }
        self.job = None;
        self.place = false;
    }

    fn position(&mut self, point: [f64; 2]) {
        self.invalidate();
        self.positioned = true;
        self.site.center = point;
        self.place = false;
    }

    fn fit(&self, camera: &mut GlobeCamera) {
        [camera.center_lat, camera.center_lon] = self.site.center;
        camera.orbit = Default::default();
        // At unit zoom the globe radius occupies 43% of the shorter side.
        camera.zoom = 0.96 * 6371. / f64::from(self.site.radius_km);
    }

    fn start(&mut self, assets: Arc<BasemapAssets>, max_side: usize) {
        let site = self.site;
        let link = self.link;
        let cached = self.cached.clone().filter(|map| map.site == site);
        self.error = None;
        self.place = false;
        let reuse = cached.is_some();
        let completed = Arc::new(AtomicUsize::new(if reuse { site.rays() } else { 0 }));
        let progress = completed.clone();
        // The amount of work is bounded by the site limits. Large CPU sweeps
        // may take minutes. Task drop still cancels queued or active work.
        let task = Task::start_unbounded(&SWEEPS, move |cancel| {
            let coverage = match cached {
                Some(map) => map,
                None => Arc::new(site.simulate_with_progress(&assets, cancel, |n| {
                    progress.store(n, Ordering::Relaxed)
                })?),
            };
            Plot::new(coverage, link, max_side, cancel, &progress)
        });
        self.job = Some(Sweep {
            task,
            completed,
            cached: reuse,
        });
    }

    fn sweep_controls(
        &mut self,
        ui: &mut Ui,
        palette: &AppPalette,
        camera: &mut GlobeCamera,
        assets: Option<&Arc<BasemapAssets>>,
    ) {
        if let Some(job) = &self.job {
            let (fraction, text) = job.progress(self.site.rays());
            ui.small(format!("{}% · {text}", (100. * fraction) as u32));
            ui.add(
                egui::ProgressBar::new(fraction)
                    .desired_width(ui.available_width())
                    .desired_height(10.),
            );
            if ui
                .add(Secondary.button("Cancel sweep", palette).compact())
                .clicked()
            {
                self.job = None;
                ui.ctx().request_repaint();
            }
        } else if ui
            .add_enabled(
                assets.is_some(),
                Primary.button("Calculate coverage", palette),
            )
            .clicked()
            && let Some(assets) = assets
        {
            self.fit(camera);
            self.start(assets.clone(), ui.input(|i| i.max_texture_side));
            ui.ctx().request_repaint();
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else { return };
        let Some(result) = job.task.poll() else {
            ctx.request_repaint_after(Duration::from_millis(60));
            return;
        };
        self.job = None;
        match result {
            Ok(Ok(plot)) => {
                self.cached = Some(plot.coverage);
                self.layer = Some(Layer {
                    fraction: plot.fraction,
                    texture: ctx.load_texture(
                        "Radio link margin",
                        plot.image,
                        egui::TextureOptions::NEAREST,
                    ),
                });
            }
            Ok(Err(e)) => self.error = Some(e),
            Err(e) => self.error = Some(format!("Coverage job · {e:?}")),
        }
    }

    fn controls(&mut self, ui: &mut Ui, palette: &AppPalette, camera: &mut GlobeCamera) {
        section_header(ui, "Transmitter", palette);
        ui.horizontal_wrapped(|ui| {
            clip_ui::buttons::toggle(ui, &mut self.place, "Place on map");
            if ui
                .add(Secondary.button("Use center", palette).compact())
                .clicked()
            {
                self.position([camera.center_lat, camera.center_lon]);
            }
            if ui
                .add(Secondary.button("Fit site", palette).compact())
                .clicked()
            {
                self.fit(camera)
            }
        });
        if self.place {
            ui.small("Click the Earth to move the transmitter.");
        }
        let s = &mut self.site;
        egui::Grid::new("radio-site").num_columns(2).show(ui, |ui| {
            coordinates(ui, &mut s.center);
            value(ui, "Radius", &mut s.radius_km, 1.0..=MAX_RADIUS_KM, " km");
            value(ui, "Frequency", &mut s.mhz, 30.0..=6000., " MHz");
            value(ui, "TX height", &mut s.tx_height, 0.5..=1000., " m");
            value(ui, "RX height", &mut s.rx_height, 0.5..=1000., " m");
        });
        ui.horizontal_wrapped(|ui| {
            for f in [100., 146., 433., 868., 915., 2400., 5800.] {
                clip_ui::buttons::choice(ui, &mut s.mhz, f, format!("{f:.0}"));
            }
        });
        ui.small("Heights above ground. Presets change MHz only.");
        ui.checkbox(&mut s.terrain, "Use terrain")
            .on_hover_text("Off uses a smooth, curved Earth at sea level.");
        ui.checkbox(&mut s.fine, "Fine sampling").on_hover_text(
            "2,048 bearings, up to 30 m along each path. Off uses 512 bearings and up to 90 m.",
        );
        section_header(ui, "Link budget", palette);
        let l = &mut self.link;
        egui::Grid::new("radio-budget")
            .num_columns(2)
            .show(ui, |ui| {
                value(ui, "TX power", &mut l.power_dbm, -60.0..=90., " dBm");
                value(ui, "TX gain", &mut l.tx_dbi, -30.0..=60., " dBi");
                value(ui, "RX gain", &mut l.rx_dbi, -30.0..=60., " dBi");
                value(ui, "Path extras", &mut l.loss_db, 0.0..=120., " dB");
                value(
                    ui,
                    "Sensitivity",
                    &mut l.sensitivity_dbm,
                    -170.0..=0.,
                    " dBm",
                );
                value(ui, "Fade reserve", &mut l.reserve_db, 0.0..=80., " dB");
                value(ui, "Beamwidth", &mut l.beamwidth, 1.0..=360., "°");
                if l.beamwidth < 360. {
                    value(ui, "Azimuth", &mut l.azimuth, 0.0..=360., "°");
                }
            });
        ui.small("360° is omnidirectional. Enter combined cable and other losses in Path extras.");
    }

    fn result(&self, ui: &mut Ui, map: &Coverage, layer: &Layer) {
        ui.strong(format!(
            "{:.1}% of known area in budget",
            layer.fraction * 100.
        ));
        for pair in BANDS.as_chunks::<2>().0 {
            ui.horizontal_wrapped(|ui| {
                for &(color, label) in pair {
                    legend_item(ui, color, label);
                }
            });
        }
        let source = if !self.site.terrain {
            "Smooth Earth"
        } else if map.local_30m {
            "Local 1″ terrain"
        } else {
            "Coarser terrain in use"
        };
        ui.small(format!(
            "{source} · {:.0} m radial step · {} rays",
            map.step_m, map.rays
        ));
        if map.missing > 0 {
            ui.small("Unshaded paths lack elevation data.");
        }
        if let Some(reason) = map.backend.strip_prefix("CPU · ") {
            ui.small("CPU fallback").on_hover_text(reason);
        } else {
            ui.small(&map.backend);
        }
    }

    fn target_controls(
        &mut self,
        ui: &mut Ui,
        palette: &AppPalette,
        camera: &mut GlobeCamera,
        assets: Option<&Arc<BasemapAssets>>,
    ) {
        section_header(ui, "Point-to-point link", palette);
        let Some(point) = self.receiver.as_ref().map(|rx| rx.point) else {
            if ui
                .add(Secondary.button("Add receiver", palette).compact())
                .clicked()
            {
                self.place = false;
                self.receiver = Some(Receiver::new(
                    self.site
                        .destination(90., f64::from(self.site.radius_km) * 500.),
                ));
                ui.ctx().request_repaint();
            }
            ui.small("Or click the map to check a receiver.");
            return;
        };
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(Secondary.button("Fit link", palette).compact())
                .clicked()
            {
                let (angle, d) = self.site.polar(point);
                [camera.center_lat, camera.center_lon] =
                    self.site.destination(angle.into(), f64::from(d) * 0.5);
                camera.orbit = Default::default();
                camera.zoom = (11_000_000. / f64::from(d.max(1.)))
                    .clamp(1., little_clip_core::geography::basemap::MAX_MAP_ZOOM);
            }
            if ui
                .add(Secondary.button("Remove RX", palette).compact())
                .clicked()
            {
                self.receiver = None;
            }
        });
        if let Some(rx) = &mut self.receiver {
            rx.ui(ui, palette, self.site, self.link, assets);
        }
    }
}

fn coordinates(ui: &mut Ui, point: &mut [f64; 2]) {
    for (i, label) in ["Latitude", "Longitude"].into_iter().enumerate() {
        let max = if i == 0 { 90. } else { 180. };
        ui.label(label);
        ui.add(
            egui::DragValue::new(&mut point[i])
                .speed(0.0001)
                .range(-max..=max)
                .fixed_decimals(5)
                .suffix("°"),
        );
        ui.end_row();
    }
}

fn value(ui: &mut Ui, label: &str, x: &mut f32, range: std::ops::RangeInclusive<f32>, unit: &str) {
    ui.label(label);
    ui.add(egui::DragValue::new(x).range(range).speed(0.1).suffix(unit));
    ui.end_row();
}

impl Viewer {
    /// Open the isolated guide's synthetic ridge without touching desktop assets.
    #[cfg(feature = "docs")]
    pub fn radio_example(config: little_clip_core::config::AppConfig) -> Self {
        let mut viewer = Self::explorer(config);
        viewer.coverage.position([20.5, 0.5]);
        viewer.coverage.site.fine = false;
        viewer.coverage.receiver = Some(Receiver::new([20.5, 0.585]));
        viewer.coverage.fit(&mut viewer.camera);
        viewer.coverage.demo_pending = true;
        viewer
    }
    fn prepare_planner(&mut self, ctx: &egui::Context) {
        let planner = &mut self.coverage;
        if !planner.positioned {
            planner.position([self.camera.center_lat, self.camera.center_lon]);
        }
        #[cfg(feature = "docs")]
        if planner.demo_pending
            && let Some(assets) = &self.assets
        {
            planner.demo_pending = false;
            planner.start(assets.clone(), ctx.input(|i| i.max_texture_side));
        }
        planner.poll(ctx);
    }

    pub(super) fn coverage_panel(&mut self, ui: &mut Ui, palette: &AppPalette) {
        self.prepare_planner(ui.ctx());
        let planner = &mut self.coverage;
        if self.camera.orbit.active() {
            ui.small("Choose Fit site to show coverage from above.");
        }
        let ready = self
            .assets
            .as_ref()
            .filter(|a| !planner.site.terrain || a.has_elevation());
        // Keep the job controls reachable even when scrolled down to the budget.
        planner.sweep_controls(ui, palette, &mut self.camera, ready);
        egui::ScrollArea::vertical()
            .id_salt("radio-coverage")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if ready.is_none() && self.assets_job.is_none() {
                    ui.small(
                        "Install elevation data or turn off terrain for a smooth Earth estimate.",
                    );
                    if ui
                        .add(Secondary.button("Terrain assets…", palette))
                        .clicked()
                    {
                        self.show_assets_panel = true;
                        self.assets_tab = AssetsDialogTab::Terrain;
                    }
                }
                if let Some(err) = &planner.error {
                    ui.colored_label(ui.visuals().error_fg_color, err);
                }
                if let (Some(map), Some(layer)) = (&planner.cached, &planner.layer) {
                    planner.result(ui, map, layer);
                }
                planner.target_controls(ui, palette, &mut self.camera, self.assets.as_ref());
                let old = (planner.site, planner.link);
                planner.controls(ui, palette, &mut self.camera);
                if old.0 != planner.site {
                    planner.invalidate();
                } else if old.1 != planner.link {
                    planner.job = None;
                    planner.layer = None;
                }
                ui.small(concat!(
                    "Estimate only · Free space + Bullington diffraction, 4/3 Earth. ",
                    "No buildings, foliage, weather or interference."
                ));
            });
    }
}

fn profile(ui: &mut Ui, site: Site, p: &Reception) {
    let start = p.ground + site.tx_height;
    let end = p.profile.last().unwrap() + site.rx_height;
    let (min, max) = p
        .curved_profile()
        .fold((p.ground.min(end), start.max(end)), |(lo, hi), h| {
            (lo.min(h), hi.max(h))
        });
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 70.), egui::Sense::hover());
    let axis =
        clip_ui::ui_ext::PlotAxis::new([min.into(), max.into()], [rect.bottom(), rect.top()]);
    let point = |x: f32, h: f32| pos2(rect.left() + rect.width() * x, axis.screen_at(h.into()));
    let mut terrain = vec![point(0., p.ground)];
    terrain.extend(
        p.curved_profile()
            .enumerate()
            .map(|(i, h)| point((i + 1) as f32 / p.profile.len() as f32, h)),
    );
    ui.painter()
        .add(egui::Shape::line(terrain, (1.5, ui.visuals().text_color())));
    ui.painter().line_segment(
        [point(0., start), point(1., end)],
        (1.5, ui.visuals().selection.bg_fill),
    );
    ui.small("Terrain with curvature and direct path");
}

impl Planner {
    pub(super) fn paint(&mut self, ui: &Ui, response: &egui::Response, camera: &GlobeCamera) {
        if camera.orbit.active() {
            return;
        }
        let rect = response.rect;
        if response.clicked()
            && let Some(cursor) = response.interact_pointer_pos()
        {
            let local = cursor - rect.min;
            if let Some((lat, lon)) =
                camera.unproject(local.x, local.y, rect.width(), rect.height())
            {
                if self.place {
                    self.position([lat, lon]);
                } else {
                    self.receiver = Some(Receiver::new([lat, lon]));
                }
                ui.ctx().request_repaint();
            }
        }
        let painter = ui.painter_at(rect);
        let project = |[lat, lon]: [f64; 2]| {
            camera
                .project(lat, lon, rect.width(), rect.height())
                .map(|[x, y]| rect.min + egui::vec2(x, y))
        };
        if let Some(layer) = &self.layer {
            painter.add(egui::Shape::mesh(coverage_mesh(
                self.site,
                layer.texture.id(),
                camera.world_width_px(rect.width(), rect.height()),
                project,
            )));
        }
        let tx = project(self.site.center);
        if let Some(rx) = self.receiver.as_ref().and_then(|r| project(r.point)) {
            if let Some(tx) = tx
                && (tx.x - rx.x).abs()
                    < camera.world_width_px(rect.width(), rect.height()) as f32 * 0.5
            {
                painter.line_segment([tx, rx], (3., Color32::BLACK));
                painter.line_segment([tx, rx], (1., Color32::WHITE));
            }
            marker(&painter, rx, "RX");
        }
        if let Some(tx) = tx {
            marker(&painter, tx, "TX");
        }
    }
}

fn marker(painter: &egui::Painter, at: Pos2, name: &str) {
    painter.circle(at, 5., Color32::WHITE, (2., Color32::BLACK));
    let label =
        painter.layout_no_wrap(name.into(), egui::FontId::proportional(12.), Color32::WHITE);
    let rect = Rect::from_min_size(at + egui::vec2(9., -8.), label.size());
    painter.rect_filled(rect.expand(2.), 3., Color32::BLACK);
    painter.galley(rect.min, label, Color32::WHITE);
}

// Tessellate the geodesic disk in map space. Never bridge a hidden hemisphere
// or connect the left and right edges of a flat map through the viewport.
fn coverage_mesh(
    site: Site,
    texture: egui::TextureId,
    world_width: f64,
    project: impl Fn([f64; 2]) -> Option<Pos2>,
) -> egui::Mesh {
    const RINGS: usize = 12;
    const SECTORS: usize = 128;
    let mut mesh = egui::Mesh::with_texture(texture);
    let mut previous = [None; RINGS + 1];
    for i in 0..=SECTORS {
        let angle = i as f64 / SECTORS as f64;
        let mut row = [None; RINGS + 1];
        for (j, slot) in row.iter_mut().enumerate() {
            let r = j as f64 / RINGS as f64;
            // Each texture row is centered on its sampled bearing.
            let bearing = angle * 360. - 180. / site.rays() as f64;
            let point = site.destination(bearing, r * f64::from(site.radius_km) * 1000.);
            if let Some(pos) = project(point) {
                *slot = Some(mesh.vertices.len() as u32);
                mesh.vertices.push(egui::epaint::Vertex {
                    pos,
                    uv: pos2(r as f32, angle as f32),
                    color: Color32::from_white_alpha(155),
                });
            }
        }
        for j in 1..=RINGS {
            if let [Some(a), Some(b), Some(c), Some(d)] =
                [previous[j - 1], previous[j], row[j], row[j - 1]]
            {
                let x = |index: u32| mesh.vertices[index as usize].pos.x;
                if [b, c, d]
                    .iter()
                    .all(|&k| (x(k) - x(a)).abs() < world_width as f32 * 0.5)
                {
                    mesh.add_triangle(a, b, c);
                    mesh.add_triangle(c, d, a);
                }
            }
        }
        previous = row;
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_hides_back_side_and_never_bridges_a_map_seam() {
        let site = Site {
            center: [0., 179.99],
            ..Site::default()
        };
        let mesh = coverage_mesh(site, egui::TextureId::default(), 360., |[lat, lon]| {
            Some(pos2(lon as f32, lat as f32))
        });
        assert!(!mesh.indices.is_empty());
        for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
            let [x, y, z] = [a, b, c].map(|i| mesh.vertices[i as usize].pos.x);
            assert!((x - y).abs() < 1. && (y - z).abs() < 1.);
        }
        let hidden = coverage_mesh(site, egui::TextureId::default(), 360., |_| None);
        assert!(hidden.indices.is_empty());
    }

    #[test]
    fn receiver_finishes_while_a_sweep_is_running() {
        use std::{sync::mpsc, time::Instant};

        let (started, ready) = mpsc::channel();
        let (release, hold) = mpsc::channel();
        let _sweep = Task::start_unbounded(&SWEEPS, move |_| {
            started.send(()).unwrap();
            let _ = hold.recv();
        });
        ready.recv_timeout(Duration::from_secs(3)).unwrap();

        let assets = Arc::new(BasemapAssets::default());
        let site = Site {
            terrain: false,
            ..Site::default()
        };
        let mut harness = egui_kittest::Harness::new_ui_state(
            |ui, rx| rx.update(ui, Some(&assets), site),
            Receiver::new(site.destination(0., 1000.)),
        );
        let deadline = Instant::now() + Duration::from_secs(3);
        while harness.state().path.is_none() {
            assert!(Instant::now() < deadline, "receiver blocked behind sweep");
            harness.step();
        }
        assert!(matches!(harness.state().path, Some(Ok(_))));
        release.send(()).unwrap();
    }

    #[test]
    fn cancel_button_retires_only_the_current_sweep() {
        use egui_kittest::{Harness, kittest::Queryable};
        let (release, worker) = std::sync::mpsc::channel();
        let task = Task::start_unbounded(&SWEEPS, move |_| {
            let _ = worker.recv_timeout(Duration::from_secs(5));
            Err("late completion".to_owned())
        });
        let token = task.token.clone();
        let completed = Arc::new(AtomicUsize::new(512));
        let planner = Planner {
            job: Some(Sweep {
                task,
                completed: completed.clone(),
                cached: false,
            }),
            ..Planner::default()
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(245., 110.))
            .build_ui_state(
                |ui, planner| {
                    planner.poll(ui.ctx());
                    planner.sweep_controls(
                        ui,
                        &AppPalette::default(),
                        &mut GlobeCamera::default(),
                        None,
                    );
                },
                planner,
            );
        let job = harness.state().job.as_ref().unwrap();
        let tracing = job.progress(2048).0;
        assert!(tracing > 0. && tracing < 0.5);
        completed.store(3072, Ordering::Relaxed);
        assert!(job.progress(2048).0 > tracing);
        harness.step();
        harness.get_by_label_contains("Coloring map");
        harness.get_by_label("Cancel sweep").click();
        harness.run_steps(3);
        assert!(token.load(Ordering::Relaxed));
        let _ = release.send(());
        harness.run_steps(2);
        harness.get_by_label("Calculate coverage");
        assert!(harness.state().job.is_none() && harness.state().error.is_none());
    }

    #[test]
    fn small_texture_limits_keep_full_area_statistics() {
        let site = Site {
            terrain: false,
            fine: false,
            radius_km: 5.,
            ..Site::default()
        };
        let cancel = AtomicBool::new(false);
        let progress = AtomicUsize::new(0);
        let map = Arc::new(site.simulate(&BasemapAssets::default(), &cancel).unwrap());
        let small = Plot::new(map.clone(), Link::default(), 32, &cancel, &progress).unwrap();
        assert_eq!(small.image.resolution(), [32, 32]);
        assert_eq!(progress.load(Ordering::Relaxed), site.rays() * 2);
        let full = Plot::new(map, Link::default(), 2048, &cancel, &progress).unwrap();
        assert_eq!(full.fraction, small.fraction);
    }

    #[test]
    fn changing_site_retires_in_flight_coverage() {
        let mut planner = Planner::default();
        planner.position([1., 2.]);
        let mut rx = Receiver::new([1., 2.01]);
        rx.path = Some(Err("previous site".into()));
        planner.receiver = Some(rx);
        planner.start(Arc::new(BasemapAssets::default()), 2048);
        let token = planner.job.as_ref().unwrap().task.token.clone();
        planner.position([2., 3.]);
        assert!(planner.job.is_none() && planner.cached.is_none() && planner.layer.is_none());
        assert!(token.load(Ordering::Relaxed));
        assert_eq!(planner.site.center, [2., 3.]);
        let rx = planner.receiver.unwrap();
        assert_eq!(rx.point, [1., 2.01]);
        assert!(rx.job.is_none() && rx.path.is_none());
    }
}
