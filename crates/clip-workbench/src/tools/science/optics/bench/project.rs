//! Layouts deliberately contain no external file references. Reuse the current
//! photograph when loading a layout, including for all emitters and slides.
use super::{Bench, Emission, Kind::*, Part};
use crate::{
    BackgroundJobs,
    tools::{art::ToolExport, file_input::choose_file},
};
use egui::Ui;
use little_clip_core::{file_source::read_file_snapshot, jobs::task::Task};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, time::Duration};

pub(super) const MAX_PARTS: usize = 96;
fn default_temp_c() -> f64 {
    20.0
}
fn default_pressure_kpa() -> f64 {
    101.325
}
fn is_default_temp(v: &f64) -> bool {
    (*v - 20.0).abs() < 1e-9
}
fn is_default_pressure(v: &f64) -> bool {
    (*v - 101.325).abs() < 1e-9
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Project {
    version: u32,
    #[serde(default)]
    pub imaging: super::imaging::Settings,
    #[serde(default)]
    pub wave: super::wave::Settings,
    #[serde(default)]
    pub source_design: super::source::Design,
    pub scene: Vec<Part>,
    pub rgb: bool,
    pub count: usize,
    pub nm: f64,
    #[serde(default = "default_temp_c", skip_serializing_if = "is_default_temp")]
    pub temp_c: f64,
    #[serde(
        default = "default_pressure_kpa",
        skip_serializing_if = "is_default_pressure"
    )]
    pub pressure_kpa: f64,
}
impl Default for Project {
    fn default() -> Self {
        let mut source = Part::new(Source, 20.);
        source.emission = Emission::Photo;
        let mut lens = Part::new(Thin, 160.);
        lens.focal = 70.;
        Self {
            version: 1,
            imaging: Default::default(),
            wave: Default::default(),
            source_design: Default::default(),
            scene: vec![source, lens, Part::new(Plate, 300.)],
            rgb: true,
            count: 3,
            nm: 550.,
            temp_c: default_temp_c(),
            pressure_kpa: default_pressure_kpa(),
        }
    }
}
impl Project {
    /// Returns a scene slice where each refractive element's index reflects
    /// the Edlén air temperature/pressure relative to standard 20 °C / 101.325 kPa.
    pub fn traced_scene(&self) -> std::borrow::Cow<'_, [Part]> {
        if is_default_temp(&self.temp_c) && is_default_pressure(&self.pressure_kpa) {
            return std::borrow::Cow::Borrowed(&self.scene);
        }
        let nm = if self.rgb { 546.1 } else { self.nm };
        let factor = super::catalog::air_relative_factor(nm, self.temp_c, self.pressure_kpa);
        let shifted = self
            .scene
            .iter()
            .map(|part| {
                if part.refractive() {
                    let mut p = part.clone();
                    p.air_shift = factor - 1.;
                    p
                } else {
                    part.clone()
                }
            })
            .collect();
        std::borrow::Cow::Owned(shifted)
    }
    pub fn move_component(&mut self, index: usize, target: super::V) {
        let group = self.scene[index].group;
        let mut delta = target - self.scene[index].pos;
        let linked = |i: usize, p: &Part| i == index || (group != 0 && p.group == group);
        for (_, p) in self.scene.iter().enumerate().filter(|(i, p)| linked(*i, p)) {
            for k in 0..2 {
                delta[k] = delta[k].clamp(-10000. - p.pos[k], 10000. - p.pos[k]);
            }
        }
        for (i, p) in self.scene.iter_mut().enumerate() {
            if linked(i, p) {
                p.pos += delta;
            }
        }
    }
    pub fn photo(&self) -> bool {
        self.scene
            .iter()
            .any(|p| p.kind == Slide || (p.kind == Source && p.emission == Emission::Photo))
    }
    pub fn decode(data: &[u8]) -> Result<Self, String> {
        let result: Self =
            serde_json::from_slice(data).map_err(|e| format!("Invalid optical layout · {e}"))?;
        let scene = &result.scene;
        if result.version != 1
            || !result.imaging.valid()
            || !result.wave.valid()
            || !result.source_design.valid()
            || scene.len() > MAX_PARTS
            || !(2..=20).contains(&result.count)
            || !(380.0..=780.).contains(&result.nm)
            || !(-60.0..=120.).contains(&result.temp_c)
            || !(10.0..=200.).contains(&result.pressure_kpa)
            || scene.iter().filter(|p| p.kind == Plate).count() > 1
            || scene
                .iter()
                .position(|p| p.kind == Source)
                .is_some_and(|i| i != 0)
        {
            return Err("Unsupported layout version, source order or component count".into());
        }
        for (i, p) in scene.iter().enumerate() {
            if !p.valid_dims() || !p.light.valid() || !p.valid_optics() {
                return Err(format!("Component {} has invalid optical settings", i + 1));
            }
        }
        Ok(result)
    }
}
impl Part {
    fn valid_optics(&self) -> bool {
        self.glass < super::catalog::len()
            && (self.index_offset == 0. || self.ior(780.) >= 1.)
            && self.index_offset.abs() <= 0.1
            && self.film.valid()
            && self.limits.valid()
            && self.finish.valid()
            && self.valid_profile()
    }

    fn valid_profile(&self) -> bool {
        match (
            &self.light.stress,
            &self.crystal,
            &self.lens,
            &self.custom_glass,
        ) {
            (None, None, None, None) => true,
            (Some(plate), None, None, None) => self.kind == Retarder && plate.valid(),
            (None, Some(c), None, None) => self.kind == Slab && c.valid(),
            (None, None, Some(l), None) => self.kind == Thick && l.valid(),
            (None, None, None, Some(g)) => self.kind == GlassShape && g.valid(),
            _ => false,
        }
    }
    pub fn min_half(&self) -> f64 {
        match self.kind {
            Source | Thin | Plate | Stop | Blocker | SlitMask => 0.0005,
            _ => 1.,
        }
    }
    pub fn valid_dims(&self) -> bool {
        self.group <= 32
            && self.pos.abs().max() <= 10000.
            && self.angle.abs() <= 180.
            && (self.min_half()..=500.).contains(&self.half)
            && (5.0..=2000.).contains(&self.focal)
            && (5.0..=5000.).contains(&self.radius)
            && (1.0..=200.).contains(&self.thick)
            && (10.0..=100.).contains(&self.apex)
            && (1.0..=180.).contains(&self.half_angle)
            && (50.0..=2400.).contains(&self.grating_lines)
            && self.grating_orders <= 3
            && (1.0..=85.).contains(&self.diffuser_spread)
            && (3..=9).contains(&self.diffuser_rays)
            && (0.05..=1.).contains(&self.diffuser_transmission)
            && (-10.0..=10.).contains(&self.mirror_conic)
            && (0.0..=1.).contains(&self.filter_density_a)
            && (0.0..=1.).contains(&self.filter_density_b)
            && (1..=24).contains(&self.slit_count)
            && (0.05..=0.95).contains(&self.slit_duty)
            && (-0.5..=0.5).contains(&self.grin_delta)
            && (16..=512).contains(&self.grin_steps)
            && (self.kind != Grin || self.gradient(550.).is_ok())
            && (2..=32).contains(&self.fresnel_zones)
    }
}
impl super::light::Settings {
    fn valid(&self) -> bool {
        (0.0..=16.).contains(&self.power)
            && (0.0..=256.).contains(&self.cosine_power)
            && self.axis.abs() <= 180.
            && self.gradient.abs() <= 4000.
            && (0.0..=1.).contains(&self.degree)
            && self.ellipticity.abs() <= 45.
            && (0.0..=10000.).contains(&self.delay)
            && (0.0..=1.).contains(&self.split)
            && (1.0..=3.).contains(&self.nd)
            && (5.0..=150.).contains(&self.abbe)
            && self.curve.0.iter().all(|v| (0.0..=1.).contains(v))
            && self.spd.valid()
            && (0.0..=1.).contains(&self.leakage)
            && self.birefringence.abs() <= 1.
            && (0.0..=5000.).contains(&self.thickness_um)
    }
}

type LoadedProject = (Project, Option<String>);

#[derive(Default)]
pub(super) struct Files {
    path: String,
    pub loaded_name: Option<String>,
    pending: Option<Load>,
    pending_replace: Option<LoadedProject>,
    error: Option<String>,
}
struct Load {
    original: Project,
    job: Task<Result<Option<LoadedProject>, String>>,
}
impl Files {
    pub fn export_filename(&self) -> String {
        let Some(name) = self.loaded_name.as_deref() else {
            return "optics.json".to_owned();
        };
        let clean: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let trimmed = clean.trim_matches('_');
        if trimmed.is_empty() {
            "optics.json".to_owned()
        } else if trimmed.ends_with(".json") {
            trimmed.to_owned()
        } else {
            format!("{trimmed}.json")
        }
    }
}
impl Bench {
    pub(super) fn install(&mut self, project: Project) {
        self.undo.add_undo(&self.project);
        self.project = project;
        self.ray_inspector = Default::default();
        self.wave.reset_view();
        self.picker.placement = None;
        self.selected = if self.project.scene.len() > 1 { 1 } else { 0 };
        self.camera = Default::default();
        self.preview.clear();
        self.grab = None;
        self.snap_hud = None;
    }
    pub fn open(&mut self, path: Option<PathBuf>) {
        self.files.error = None;
        self.files.pending_replace = None;
        let job = Task::start_unbounded(BackgroundJobs::global(), move |cancel| {
            let path = match path {
                Some(p) => Some(p),
                None => choose_file(
                    &[
                        "--title=Open optical layout",
                        "--file-filter=Optical layout | *.json",
                    ],
                    cancel,
                )?,
            };
            let Some(path) = path else { return Ok(None) };
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(ToOwned::to_owned);
            let bytes = read_file_snapshot(&path, 4 * 1024 * 1024).map_err(|e| e.to_string())?;
            Project::decode(&bytes).map(|p| Some((p, name)))
        });
        self.files.pending = Some(Load {
            original: self.project.clone(),
            job,
        });
    }
    pub fn project_controls(&mut self, ui: &mut Ui, save: &mut ToolExport) {
        let chooser = clip_studios::ui_ext::is_zenity_available();
        if !chooser {
            ui.add(
                egui::TextEdit::singleline(&mut self.files.path)
                    .desired_width(165.)
                    .hint_text("Layout path"),
            );
        }
        if ui
            .add_enabled(
                self.files.pending.is_none() && (chooser || !self.files.path.is_empty()),
                egui::Button::new("Open…"),
            )
            .on_hover_text("Open layout with the current photo")
            .clicked()
        {
            self.open((!chooser).then(|| PathBuf::from(self.files.path.trim())));
        }
        if self.files.pending.is_some() {
            ui.spinner();
            ui.weak("Opening…");
        }
        let project = self.project.clone();
        let filename = self.files.export_filename();
        save.bytes_export_named(ui, "optics.json", &filename, move |_| {
            serde_json::to_vec_pretty(&project).map_err(|e| e.to_string())
        });

        if let Some((candidate, name)) = self.files.pending_replace.take() {
            let mut decision = None;
            ui.horizontal(|ui| {
                ui.colored_label(ui.visuals().warn_fg_color, "Layout changed while opening:");
                if ui.button("Replace anyway").clicked() {
                    decision = Some(true);
                }
                if ui.button("Dismiss").clicked() {
                    decision = Some(false);
                }
            });
            match decision {
                Some(true) => {
                    self.install(candidate);
                    self.files.loaded_name = name;
                    self.presets.active_preset = None;
                }
                Some(false) => {}
                None => self.files.pending_replace = Some((candidate, name)),
            }
        }
        if let Some(e) = self.files.error.take() {
            let mut dismiss = false;
            ui.horizontal(|ui| {
                ui.colored_label(ui.visuals().warn_fg_color, &e);
                if ui.button("×").on_hover_text("Dismiss error").clicked() {
                    dismiss = true;
                }
            });
            if !dismiss {
                self.files.error = Some(e);
            }
        }
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        self.wave.poll_studio(ctx);
        let Some(load) = &self.files.pending else {
            return;
        };
        let Some(result) = load.job.poll() else {
            ctx.request_repaint_after(Duration::from_millis(35));
            return;
        };
        match result.map_err(|e| e.to_string()).and_then(|r| r) {
            Ok(Some((p, name))) if self.project == load.original => {
                self.install(p);
                self.files.loaded_name = name;
                self.presets.active_preset = None;
            }
            Ok(Some((p, name))) => {
                self.files.pending_replace = Some((p, name));
            }
            Ok(None) => {}
            Err(e) => self.files.error = Some(e),
        }
        self.files.pending = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maximum_layout_fits_and_invalid_projects_are_rejected() {
        let mut p = Project::default();
        p.scene.resize(MAX_PARTS, Part::new(Polarizer, 1.));
        let bytes = serde_json::to_vec_pretty(&p).unwrap();
        assert!(bytes.len() < 1024 * 1024);
        assert_eq!(Project::decode(&bytes).unwrap().scene.len(), MAX_PARTS);
        let rejected = |p: &Project| Project::decode(&serde_json::to_vec(p).unwrap()).is_err();
        p.scene.push(Part::new(Flat, 2.));
        assert!(rejected(&p));
        p.scene.pop();
        p.scene[1].light.abbe = 0.;
        assert!(rejected(&p));
        p.scene[1] = Part::new(Plate, 300.);
        assert!(rejected(&p));
    }

    #[test]
    fn moving_an_assembly_preserves_spacing_and_other_parts() {
        let mut p = super::super::presets::make(5, 4);
        let original = p.clone();
        let delta = super::super::V::new(5., -1.);
        p.move_component(3, p.scene[3].pos + delta);
        for (a, b) in original.scene.iter().zip(&p.scene) {
            assert_eq!(b.pos - a.pos, delta * if a.group > 0 { 1. } else { 0. });
        }
        let mut legacy = serde_json::to_value(&p).unwrap();
        legacy.as_object_mut().unwrap().remove("imaging");
        for item in legacy["scene"].as_array_mut().unwrap() {
            for key in ["group", "film", "index_offset"] {
                item.as_object_mut().unwrap().remove(key);
            }
            for key in ["curve", "leakage", "birefringence", "thickness_um"] {
                item["light"].as_object_mut().unwrap().remove(key);
            }
            item.as_object_mut().unwrap().remove("lens");
        }
        assert!(Project::decode(&serde_json::to_vec(&legacy).unwrap()).is_ok());
    }
    #[test]
    fn layout_replacement_and_deletion_preserve_history() {
        let mut bench = Bench::default();
        let original = bench.project.clone();
        bench.picker.placement = Some((Source, Some(Emission::Point)));
        bench.install(super::super::presets::make(4, 10));
        assert!(bench.picker.placement.is_none());
        assert!(bench.undo.undo(&bench.project) == Some(&original));
        bench.project = original;
        bench.selected = 0;
        bench.remove();
        bench.set_source(Emission::Collimated);
        assert_eq!(bench.project.scene[0].kind, Source);
        assert!(!bench.project.photo());
    }

    #[test]
    fn pending_replace_and_export_filename_preserve_opened_layout() {
        let mut bench = Bench::default();
        let mut candidate = Project::default();
        candidate.scene[0].half = 42.;
        bench.files.pending_replace = Some((candidate.clone(), Some("cooke triplet".into())));
        bench.files.loaded_name = Some("cooke triplet".into());
        assert_eq!(bench.files.export_filename(), "cooke_triplet.json");

        let (stored, name) = bench.files.pending_replace.take().unwrap();
        assert_eq!(stored.scene[0].half, 42.);
        assert_eq!(name.as_deref(), Some("cooke triplet"));
        bench.install(stored);
        assert_eq!(bench.project.scene[0].half, 42.);
    }
}
