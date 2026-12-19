//! External inputs of the configured wave calculation. An inactive tab,
//! a previous picture and a remembered filter may all have live textures.
//! Only bindings selected by this apparatus belong in a portable file.
use super::super::sampling::Exposure;
use super::*;
use crate::tools::art::ImageArtwork;

#[derive(Clone, Copy, PartialEq)]
pub(in super::super) enum Binding {
    Internal,
    SharedPhoto,
    Original(bool),
    Stokes,
    Field,
}

impl Settings {
    pub(in super::super) fn binding(&self) -> Binding {
        if self.mode != Mode::Relay && !self.object_beam {
            return Binding::Internal;
        }
        match self.input {
            Input::Complex => Binding::Field,
            kind if kind.map() => Binding::Stokes,
            kind if kind.photo() && self.precision.active() => {
                Binding::Original(self.precision.linear())
            }
            kind if kind.photo() => Binding::SharedPhoto,
            _ => Binding::Internal,
        }
    }

    pub(in super::super) fn needs_plate(&self) -> bool {
        self.mode == Mode::Relay && self.image_mask != ImageMask::Off
    }
}

#[derive(Default, Clone)]
pub(in super::super) struct Attachments {
    pub original: Option<Exposure>,
    pub field: Option<Arc<Jones>>,
    pub detector: Option<ResultImage>,
    pub mask: Option<ImageArtwork>,
}

impl Attachments {
    pub(in super::super) fn check(
        &self,
        s: &Settings,
        nm: f64,
        source_map: bool,
    ) -> Result<(), String> {
        if s.needs_plate() && self.mask.is_none() {
            return Err("Load the active mask image before sharing the project.".into());
        }
        match s.binding() {
            Binding::Stokes if self.detector.is_none() && !source_map => {
                Err("Supply the active Stokes source.".into())
            }
            Binding::Original(linear)
                if self.original.as_ref().is_none_or(|v| v.linear != linear) =>
            {
                Err("Load the original wave photo with the selected RGB transfer.".into())
            }
            Binding::Field => {
                let grid = s.grid(nm)?;
                if self.field.as_ref().is_some_and(|f| f.grid() == grid) {
                    Ok(())
                } else {
                    Err("Restore the complex field and its grid before sharing.".into())
                }
            }
            _ => Ok(()),
        }
    }

    pub(in super::super) fn retain_active(&mut self, s: &Settings) {
        let binding = s.binding();
        if !matches!(binding, Binding::Original(_)) {
            self.original = None;
        }
        if binding != Binding::Field {
            self.field = None;
        }
        if binding != Binding::Stokes {
            self.detector = None;
        }
        if !s.needs_plate() {
            self.mask = None;
        }
    }
}

impl Lab {
    pub(in super::super) fn attachments(&self, s: &Settings) -> Attachments {
        Attachments {
            original: self.precision.shot.clone().map(|shot| Exposure {
                shot,
                linear: s.precision.linear(),
            }),
            field: self.complex.clone(),
            detector: self.camera_plate.clone(),
            mask: self
                .mask_input
                .art
                .as_ref()
                .filter(|img| Some(img.original.id()) == s.image_revision)
                .cloned(),
        }
    }

    pub(in super::super) fn restore_attachments(&mut self, s: &mut Settings, inputs: Attachments) {
        self.precision = Default::default();
        self.precision.shot = inputs.original.map(|exposure| exposure.shot);
        self.import = Default::default();
        self.complex = inputs.field;
        self.camera_plate = inputs.detector;
        if let Some(mask) = inputs.mask {
            self.plate_history.install(s, &mut self.mask_input, mask);
        }
        self.panel = Pane::Mask;
        self.animate = false;
        self.job.paused = false;
    }
}
