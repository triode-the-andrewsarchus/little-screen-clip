//! Shared bench workspace for diffraction and optical image processing.
mod canvas;
mod controls;
mod display;
mod editor;
mod job;
mod mask_file;
mod process;
mod source;
mod train;
mod vector;
use super::{Bench, Project};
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
    Slide,
    Amplitude,
    Phase,
    Emitter,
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
    fn title(self) -> &'static str {
        match self {
            Self::Chart => "Resolution target",
            Self::Slide => "Illuminated transparency",
            Self::Amplitude => "Amplitude image",
            Self::Phase => "Phase image",
            Self::Emitter => "Incoherent emitter",
            Self::Formula => "Field formula",
            Self::Complex => "Complex field",
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize, Deserialize)]
pub(super) enum ImageMask {
    #[default]
    Off,
    Amplitude,
    Phase,
}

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
    train: train::Setup,
    pub experiment: Experiment,
    pub object_beam: bool,
    pub p_component: bool,
    pub linked: bool,
    pub input: Input,
    pub samples: usize,
    pub padding: usize,
    pub width_mm: f64,
    pub coherent: f64,
    pub rgb: bool,
    pub wavelengths: [f64; 3],
    pub amplitude: String,
    pub phase: String,
    pub relay: Relay,
    pub mask: Mask,
    pub image_mask: ImageMask,
    pub patch: Option<Region>,
    pub analyzer: f64,
    pub normalize: bool,
    pub exposure: f32,
    pub log_span: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            active: false,
            mode: Mode::default(),
            train: Default::default(),
            experiment: Experiment::default(),
            object_beam: false,
            p_component: false,
            linked: false,
            input: Input::Chart,
            samples: 256,
            padding: 2,
            width_mm: 2.64,
            coherent: 1.,
            rgb: false,
            wavelengths: [650., 550., 450.],
            amplitude: "exp(-4 * r^2)".into(),
            phase: "2 * theta".into(),
            relay: Relay::default(),
            mask: Mask::default(),
            image_mask: ImageMask::Off,
            patch: None,
            analyzer: 0.,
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

    pub fn valid(&self) -> bool {
        self.sampling_valid()
            && (0.0..=1.).contains(&self.coherent)
            && self.amplitude.len() <= 4096
            && self.phase.len() <= 4096
            && self.analyzer.abs() <= 180.
            && self.exposure.abs() <= 32.
            && (1.0..=14.).contains(&self.log_span)
            && self.relay.lenses.iter().all(|l| l.valid())
            && self.mask.valid()
            && self.experiment.valid()
            && self.train.valid()
            && self.patch.is_none_or(|r| {
                r.center_mm.into_iter().all(|v| v.abs() <= 1000.)
                    && r.size_mm.into_iter().all(|v| (1e-9..=2000.).contains(&v))
            })
    }

    fn coherence(&self) -> f64 {
        if self.input == Input::Emitter {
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
}
#[derive(Default)]
pub(super) struct Lab {
    panel: Pane,
    spatial: bool,
    mask_import: super::data::Import<Mask>,
    editor: editor::Editor,
    display: display::Display,
    job: job::Preview,
    mask_input: ImageInput,
    import: super::data::Import<Jones>,
    bookmark: Option<Mask>,
    link: Option<controls::Link>,
    link_error: Option<String>,
    animate: bool,
}

// A weak reference keeps the allocation identity unique while cached,
// without retaining the imported sample buffer.
#[derive(Clone)]
struct FieldId(std::sync::Weak<Jones>);

impl PartialEq for FieldId {
    fn eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

#[derive(Clone, Default)]
struct Assets {
    photo: Option<(TextureId, Arc<RgbaImage>)>,
    mask: Option<(TextureId, Arc<RgbaImage>)>,
    complex: Option<Arc<Jones>>,
    scene: Arc<[super::Part]>,
}

fn decode(bytes: &[u8]) -> Result<Jones, String> {
    archive::decode_field(bytes).map(|(_, field)| field)
}

const FIELD_LIMIT: usize = 160 * 1024 * 1024;
impl Lab {
    pub fn open_field(&mut self, path: std::path::PathBuf) {
        self.import
            .start(Some(path), "Open optical field…", FIELD_LIMIT, decode);
    }
}

impl Bench {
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
        lab.mask_input.poll_loaded(ui);
        if let Some(mask) = lab.mask_import.poll(ui.ctx()) {
            self.project.wave.mask = mask;
            self.project.wave.mode = Mode::Relay;
            lab.panel = Pane::Mask;
            lab.editor = Default::default();
        }
        if let Some(field) = lab.import.poll(ui.ctx()) {
            let g = field.grid();
            if (64..=1024).contains(&g.side())
                && (380.0..=780.).contains(&g.nm())
                && (0.001..=1000.).contains(&g.span_mm())
            {
                let s = &mut self.project.wave;
                s.samples = g.side();
                s.padding = 1;
                s.width_mm = g.span_mm();
                s.rgb = false;
                s.input = Input::Complex;
                s.object_beam = true;
                s.coherent = 1.;
                self.project.nm = g.nm();
                lab.import.loaded = Some(Arc::new(field));
                lab.panel = Pane::Light;
            } else {
                lab.import.error =
                    Some("Use a 64–1024 square visible-light field spanning 0.001–1000 mm.".into());
            }
        }
        if self.project.wave.mode == Mode::Relay {
            lab.sync_scene(&mut self.project);
        }
        let mut assets = Assets {
            scene: Default::default(),
            photo: photo
                .input
                .art
                .as_ref()
                .map(|a| (a.original.id(), a.full.clone())),
            mask: lab
                .mask_input
                .art
                .as_ref()
                .map(|a| (a.original.id(), a.full.clone())),
            complex: lab.import.loaded.clone(),
        };
        if let Some(msg) = &lab.mask_import.error {
            ui.colored_label(ui.visuals().warn_fg_color, msg);
        }
        if lab.panel != Pane::Light
            && let Some(msg) = &lab.import.error
        {
            ui.colored_label(ui.visuals().warn_fg_color, msg);
        }
        layout::split(ui, height, 302., |tools, canvas| {
            tools.spacing_mut().slider_width = (tools.available_width() - 181.).clamp(54., 150.);
            lab.sidebar(tools, &mut self.project, &mut photo.input, item, save);
            if self.project.wave.mode == Mode::Train {
                assets.scene = self.project.traced_scene().into_owned().into();
            }
            lab.job.tick(canvas.ctx(), &self.project, assets);
            lab.show_result(canvas, &mut self.project, height);
        });
        if self.project.wave.mode == Mode::Relay {
            lab.write_scene(&mut self.project);
        }
    }
}
#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "optics-screenshots"))]
mod screenshots;
