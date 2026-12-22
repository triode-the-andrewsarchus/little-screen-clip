//! Shared bench workspace for diffraction and optical image processing.
mod analysis;
mod attachments;
pub(super) use attachments::{Attachments, Binding};
mod canvas;
mod coherent;
mod controls;
mod design;
mod display;
mod editor;
mod emitter;
mod ensemble;
mod job;
mod mask_file;
mod native;
mod plate;
mod precision;
mod process;
mod profile;
mod selection;
mod source;
mod studio;
mod train;
mod vector;
use super::{
    Bench, Project,
    capture::{ResultImage, solve::Map as LightMap},
    data::media::{Exchange, Media},
};
use crate::tools::{
    art::{ImageInput, ToolExport},
    layout,
};
use clip_optics::{
    C, archive,
    experiment::{Experiment, Kind as Demo},
    field::{Field, Grid, jones::Jones},
    mask::{Mask, Preset, paint::Stroke},
    relay::{Model, Region, Relay},
};
use egui::{TextureId, Ui};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub(super) enum Input {
    #[default]
    Chart,
    Point,
    Slide,
    Amplitude,
    Phase,
    Emitter,
    StokesEmitter,
    AnalyzerSlide,
    Formula,
    Complex,
}

impl Input {
    fn photo(self) -> bool {
        matches!(
            self,
            Self::Slide | Self::Amplitude | Self::Phase | Self::Emitter
        )
    }
    fn independent(self) -> bool {
        matches!(self, Self::Emitter | Self::StokesEmitter)
    }
    fn map(self) -> bool {
        matches!(self, Self::StokesEmitter | Self::AnalyzerSlide)
    }
    fn title(self) -> &'static str {
        match self {
            Self::Chart => "Resolution target",
            Self::Point => "Coherent point",
            Self::Slide => "Illuminated transparency",
            Self::Amplitude => "Amplitude image",
            Self::Phase => "Phase image",
            Self::Emitter => "Unpolarized RGB emitter",
            Self::StokesEmitter => "Stokes map · emitter",
            Self::AnalyzerSlide => "Stokes map · analyzer slide",
            Self::Formula => "Field formula",
            Self::Complex => "Complex field",
        }
    }
}

pub(super) use clip_optics::mask::plate::ImageMask;

#[derive(Clone, Copy, Default, PartialEq, Debug, Serialize, Deserialize)]
pub(super) enum Mode {
    #[default]
    Relay,
    Experiment,
    Train,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Settings {
    pub active: bool,
    pub mode: Mode,
    guide: Option<controls::Guide>,
    train: train::Setup,
    pub experiment: Experiment,
    pub object_beam: bool,
    pub p_component: bool,
    pub linked: bool,
    pub input: Input,
    precision: precision::Encoding,
    pub samples: usize,
    pub padding: usize,
    pub width_mm: f64,
    pub coherent: f64,
    pub probes: clip_optics::relay::polarized::ensemble::Sampling,
    pub illumination: clip_optics::illumination::Source,
    pub rgb: bool,
    pub wavelengths: [f64; 3],
    pub amplitude: String,
    pub phase: String,
    pub relay: Relay,
    pub mask: Mask,
    pub object_mask: Mask,
    // Undo and redo name a session image. Project JSON never contains
    // texture handles, file paths or implicit dependencies on earlier images.
    #[serde(skip)]
    image_revision: Option<TextureId>,
    pub image_mask: ImageMask,
    pub image_plate: Option<clip_optics::mask::plate::Plate>,
    pub image_delay_nm: f64,
    pub patch: Option<Region>,
    pub analyzer: f64,
    polarized: emitter::Setup,
    pub normalize: bool,
    pub exposure: f32,
    pub log_span: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            active: false,
            mode: Mode::default(),
            guide: None,
            train: Default::default(),
            experiment: Experiment::default(),
            object_beam: false,
            p_component: false,
            linked: false,
            input: Input::Chart,
            precision: Default::default(),
            samples: 256,
            padding: 2,
            width_mm: 2.64,
            coherent: 1.,
            probes: Default::default(),
            illumination: Default::default(),
            rgb: false,
            wavelengths: [650., 550., 450.],
            amplitude: "exp(-4 * r^2)".into(),
            phase: "2 * theta".into(),
            relay: Relay::default(),
            mask: Mask::default(),
            object_mask: Mask::default(),
            image_revision: None,
            image_mask: ImageMask::Off,
            image_plate: None,
            image_delay_nm: 550.,
            patch: None,
            analyzer: 0.,
            polarized: Default::default(),
            normalize: true,
            exposure: 0.,
            log_span: 7.,
        }
    }
}
impl Settings {
    fn reference_nm(&self, nm: f64) -> f64 {
        if self.rgb { self.wavelengths[1] } else { nm }
    }

    fn sampling_valid(&self) -> bool {
        self.samples.is_power_of_two()
            && (64..=1024).contains(&self.samples)
            && matches!(self.padding, 1 | 2 | 4)
            && self.samples * self.padding <= 1024
            && (0.001..=1000.).contains(&self.width_mm)
            && self
                .wavelengths
                .into_iter()
                .all(|nm| (380.0..=780.).contains(&nm))
    }

    fn illumination_valid(&self) -> bool {
        (0.0..=1.).contains(&self.coherent)
            && self.illumination.valid()
            && self.probes.valid()
            && self.amplitude.len() <= 4096
            && self.phase.len() <= 4096
            && self.analyzer.abs() <= 180.
            && self.polarized.valid()
    }

    pub fn valid(&self) -> bool {
        self.sampling_valid()
            && self.illumination_valid()
            && self.exposure.abs() <= 32.
            && (1.0..=14.).contains(&self.log_span)
            && self.relay.lenses.iter().all(|l| l.valid())
            && self.mask.valid()
            && self.object_mask.valid()
            && !self.object_mask.preset.adaptive()
            && self.image_plate.is_none_or(|p| p.valid())
            && self.image_delay_nm.abs() <= 1e6
            && self.experiment.valid()
            && self.train.valid()
            && self.patch.is_none_or(|r| r.valid())
    }

    fn jones_relay(&self) -> bool {
        self.mode == Mode::Relay && !self.input.independent() && self.polarized.jones
    }

    fn coherence(&self) -> f64 {
        if self.input.independent() {
            0.
        } else {
            self.coherent
        }
    }

    fn grid(&self, nm: f64) -> Result<Grid, String> {
        Grid::new(
            self.samples * self.padding,
            self.width_mm / self.samples as f64,
            nm,
        )
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Pane {
    #[default]
    Mask,
    Light,
    Optics,
    Measure,
    Native,
    Object,
    Explore,
    Design,
}
#[derive(Default)]
pub(super) struct Lab {
    layout_example: Option<train::Example>,
    tuner: train::Tuner,
    transfer: bool,
    capture_requested: bool,
    panel: Pane,
    spatial: bool,
    peak: usize,
    all_bands: bool,
    mask_import: super::data::Import<mask_file::Filter>,
    editor: editor::Editor,
    object: controls::ObjectLayer,
    frequency: selection::Session,
    design: design::Session,
    plate_grab: Option<plate::Grab>,
    display: display::Display,
    job: job::Preview,
    native: native::Session,
    studio: studio::Session,
    mask_input: ImageInput,
    import: super::data::Import<(archive::Header, Jones)>,
    complex: Option<Arc<Jones>>,
    precision: precision::Source,
    camera_plate: Option<ResultImage>,
    bookmark: Option<mask_file::Filter>,
    plate_history: mask_file::History,
    link: Option<controls::Link>,
    link_error: Option<String>,
    animate: bool,
}

// A weak reference keeps the allocation identity unique while cached,
// without retaining the imported sample buffer.
#[derive(Clone)]
pub(super) struct FieldId(pub std::sync::Weak<Jones>);

impl PartialEq for FieldId {
    fn eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

#[derive(Clone, Default)]
struct Assets {
    map: Option<(TextureId, Arc<LightMap>)>,
    photo: Option<(TextureId, Arc<RgbaImage>)>,
    exposure: Option<Arc<super::capture::Shot>>,
    mask: Option<(TextureId, Arc<RgbaImage>)>,
    complex: Option<Arc<Jones>>,
    scene: Arc<[super::Part]>,
}

impl Assets {
    fn source_id(&self, s: &Settings) -> Option<TextureId> {
        if s.input.map() {
            self.map.as_ref().map(|v| v.0)
        } else if s.precision.active() && s.input.photo() {
            self.exposure
                .as_ref()
                .map(|shot| shot.preview[usize::from(s.precision.linear())].id())
        } else if s.input.photo() {
            self.photo.as_ref().map(|v| v.0)
        } else {
            None
        }
    }
}

fn decode(bytes: &[u8]) -> Result<(archive::Header, Jones), String> {
    archive::decode_field(bytes)
}

const FIELD_LIMIT: usize = 160 * 1024 * 1024;
impl Lab {
    fn independent_source(&mut self, s: &mut Settings, input: Input) {
        self.camera_plate = None;
        s.active = true;
        s.mode = Mode::Relay;
        s.input = input;
        s.relay.model = Model::Ideal;
        s.patch = None;
        s.guide = None;
        s.linked = false;
        self.link = None;
        self.link_error = None;
        self.display = Default::default();
        self.display.focus = display::View::Output;
        self.panel = Pane::Light;
        self.job.paused = false;
    }

    pub(super) fn receive_picture(
        &mut self,
        p: &mut Project,
        exposure: super::sampling::Exposure,
        span_mm: f64,
        lines: &[f64],
    ) {
        let s = &mut p.wave;
        self.independent_source(s, Input::Emitter);
        s.width_mm = span_mm;
        s.precision = if exposure.linear {
            precision::Encoding::Linear
        } else {
            precision::Encoding::Srgb
        };
        s.rgb = lines.len() == 3;
        if let [r, g, b] = *lines {
            s.wavelengths = [r, g, b];
        } else if let [nm] = *lines {
            p.nm = nm;
        }
        self.precision = Default::default();
        self.precision.shot = Some(exposure.shot);
    }

    pub(super) fn poll_studio(&mut self, ctx: &egui::Context) {
        self.studio.poll(ctx);
    }

    // Bind the scene and mask after the sidebar has processed edits so the
    // job and the visible pane use the same revision of the apparatus.
    fn render_view(
        &mut self,
        canvas: &mut Ui,
        height: f32,
        project: &mut Project,
        mut assets: Assets,
    ) {
        if project.wave.mode == Mode::Train {
            assets.scene = project.traced_scene().into_owned().into();
        }
        let bar_top = canvas.cursor().top();
        if self.panel == Pane::Design {
            self.design_bar(canvas, &mut project.wave);
        }
        assets.mask = self.plate_pixels(&project.wave);
        self.job.tick(canvas.ctx(), project, assets);
        if self.panel == Pane::Design {
            let remain = (height - (canvas.cursor().top() - bar_top)).max(120.);
            self.design.canvas(canvas, remain);
        } else if self.panel != Pane::Native || !self.native.view(canvas, height) {
            self.show_result(canvas, project, height);
        }
    }

    fn poll_imports(&mut self, ui: &Ui, project: &mut Project) {
        self.precision.poll(ui, &mut project.wave);
        self.sync_image_plate(ui, &mut project.wave);
        if let Some(mask) = self.mask_import.poll(ui.ctx()) {
            self.install_mask(&mut project.wave, mask);
        }
        if let Some((header, field)) = self.import.poll(ui.ctx()) {
            let g = field.grid();
            if (64..=1024).contains(&g.side())
                && (380.0..=780.).contains(&g.nm())
                && (0.001..=1000.).contains(&g.span_mm())
            {
                let s = &mut project.wave;
                s.samples = g.side();
                s.padding = 1;
                s.width_mm = g.span_mm();
                s.rgb = false;
                s.input = Input::Complex;
                s.polarized.jones = header.samples == archive::Samples::Jones64;
                s.analyzer = 0.;
                s.object_beam = true;
                s.coherent = 1.;
                s.illumination = Default::default();
                project.nm = g.nm();
                self.complex = Some(Arc::new(field));
                self.panel = Pane::Light;
            } else {
                self.import.error =
                    Some("Use a 64–1024 square visible-light field spanning 0.001–1000 mm.".into());
            }
        }
    }
    pub fn open_field(&mut self, path: std::path::PathBuf) {
        self.import.start(
            Some(path),
            "Open optical field…",
            FIELD_LIMIT,
            |_, bytes, _| decode(bytes),
        );
    }
}

impl Lab {
    fn relay_map(&mut self, p: &mut Project, map: &LightMap) {
        let s = &mut p.wave;
        self.independent_source(s, Input::StokesEmitter);
        s.rgb = true;
        if let Some(span) = map.span_mm() {
            s.width_mm = span;
        }
        if let Some(sim) = map.simulation
            && sim
                .wavelengths_nm
                .iter()
                .all(|v| (380.0..=780.).contains(v))
        {
            s.rgb = sim.rgb;
            if s.rgb {
                s.wavelengths = sim.wavelengths_nm;
            } else {
                p.nm = sim.wavelengths_nm[0];
            }
        }
    }

    /// Keep the detector independent of the photographed object. Returning
    /// to the camera must not feed the plate back into its own source.
    pub(super) fn receive_plate(&mut self, p: &mut Project, plate: ResultImage) {
        self.relay_map(p, &plate.map);
        self.camera_plate = Some(plate);
    }
}

impl Bench {
    /// A measured map carries no inter-pixel phase. Enter the ideal,
    /// shift-invariant intensity model explicitly for this handoff.
    pub(super) fn map_to_relay(&mut self, light: ResultImage) {
        self.wave.relay_map(&mut self.project, &light.map);
        self.adopt_source(light);
        self.capture.editing = false;
        self.detached = false;
        self.preview.clear();
    }

    pub(super) fn wave_lab(
        &mut self,
        ui: &mut Ui,
        height: f32,
        save: &mut ToolExport,
        photo: &mut super::super::photo::Photo,
        item: Option<&crate::ClipItem>,
    ) {
        photo.poll_input(ui);
        let lab = &mut self.wave;
        lab.poll_imports(ui, &mut self.project);
        if self.project.wave.mode == Mode::Relay {
            lab.sync_scene(&mut self.project);
        }
        let bench_map = self
            .capture
            .source()
            .and_then(|s| Some((s.original.id(), s.map?.clone())));
        let mut assets = Assets {
            map: lab
                .camera_plate
                .as_ref()
                .map(|p| (p.texture.id(), p.map.clone()))
                .or_else(|| bench_map.clone()),
            scene: Default::default(),
            photo: photo
                .input
                .art
                .as_ref()
                .map(|a| (a.original.id(), a.full.clone())),
            mask: lab.plate_pixels(&self.project.wave),
            complex: lab.complex.clone(),
            exposure: lab.precision.shot.clone(),
        };
        if let Some(msg) = &lab.mask_import.error {
            ui.colored_label(ui.visuals().warn_fg_color, msg);
        }
        if lab.panel != Pane::Light
            && let Some(msg) = &lab.import.error
        {
            ui.colored_label(ui.visuals().warn_fg_color, msg);
        }
        let side_w = (ui.available_width() * 0.26).clamp(302., 360.);
        layout::split(ui, height, side_w, |tools, canvas| {
            tools.spacing_mut().slider_width = (tools.available_width() - 181.).clamp(54., 150.);
            lab.native.poll(tools.ctx(), &self.project, &assets);
            lab.sidebar(
                tools,
                &mut self.project,
                &mut photo.input,
                item,
                save,
                &assets,
            );
            if lab.camera_plate.is_none() {
                assets.map = bench_map;
            }
            lab.render_view(canvas, height, &mut self.project, assets);
        });
        if let Some(example) = lab.layout_example.take() {
            let mut updated = self.project.clone();
            example.install(&mut updated);
            self.install(updated);
            self.selected = 2;
            self.presets.active_preset = None;
            self.files.loaded_name = None;
            self.wave.display.focus = display::View::Output;
            ui.ctx().request_repaint();
            return;
        }
        if self.project.wave.mode == Mode::Relay {
            lab.write_scene(&mut self.project);
        }
        if std::mem::take(&mut lab.capture_requested) {
            self.capture.editing = true;
        }
        if std::mem::take(&mut lab.transfer)
            && lab.job.exportable(&self.project.wave)
            && let Some(result) = lab.job.result.as_ref().and_then(|r| r.output_light.clone())
        {
            self.adopt_source(result);
            self.project.wave.active = false;
        }
    }
}
#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "optics-screenshots"))]
mod screenshots;

impl Lab {
    pub(super) fn observer_frame(&self) -> Option<Arc<RgbaImage>> {
        if self.job.busy || self.job.draft || self.job.error.is_some() {
            return None;
        }
        Some(
            self.job
                .result
                .as_ref()?
                .tile(display::View::Output)?
                .pixels
                .clone(),
        )
    }
}
