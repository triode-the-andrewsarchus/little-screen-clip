//! Capture only the selected bindings. Saving a resolution target must not
//! include an unrelated photograph left in another part of the workbench.
//! Jobs hold the original buffers by Arc. No filename enters the archive.
mod read;
mod write;
use super::super::{
    super::photo::Photo,
    capture::{
        ResultImage, Shot,
        original::{Active, Original},
        solve::Map,
    },
    depth_capture::Attachment,
    sampling::Exposure,
    wave::{Attachments, Binding},
};
use super::{Bench, Project};
use crate::tools::art::{ImageArtwork, ImageInput};
use clip_optics::archive::{
    self,
    bundle::{self, Asset, Role},
};
use egui::{Context, TextureId};
use image::RgbaImage;
use std::sync::{Arc, atomic::AtomicBool};

#[derive(Default, Clone)]
pub(super) struct Inputs {
    photo: Option<ImageArtwork>,
    camera: Option<Active>,
    depth: Option<Attachment>,
    wave: Attachments,
    relief: Option<ImageArtwork>,
    materials: Option<ImageArtwork>,
}

#[derive(Default, Clone, Copy)]
pub(super) struct Scope {
    pub both: bool,
    pub author: bool,
}

pub(super) struct Snapshot {
    pub project: Project,
    pub inputs: Inputs,
}

/// A texture revision changes when a new frame is prepared. Switching an
/// original's transfer curve matters even when its two previews coincide.
#[derive(PartialEq)]
pub(super) struct Revision {
    images: [Option<TextureId>; 7],
    field: Option<super::super::wave::FieldId>,
    depth_revision: u64,
}

impl Inputs {
    fn current(b: &Bench, photo: &Photo) -> Self {
        Self {
            photo: photo.input.art.clone(),
            camera: b.capture.active.clone(),
            depth: b
                .capture
                .photo(photo)
                .and_then(|source| b.depth_capture.attachment(source.depth_id()).cloned()),
            wave: b.wave.attachments(&b.project.wave),
            relief: b.author.relief.art.clone(),
            materials: b.author.groups.art.clone(),
        }
    }

    pub fn revision(b: &Bench, photo: &Photo) -> Revision {
        let inputs = Self::current(b, photo);
        let art = |v: &Option<ImageArtwork>| v.as_ref().map(|v| v.original.id());
        let images = [
            art(&inputs.photo),
            b.capture.source().map(|v| v.original.id()),
            inputs
                .wave
                .original
                .as_ref()
                .map(|v| v.shot.preview[usize::from(v.linear)].id()),
            inputs.wave.detector.as_ref().map(|v| v.texture.id()),
            art(&inputs.wave.mask),
            art(&inputs.relief),
            art(&inputs.materials),
        ];
        Revision {
            images,
            depth_revision: b.depth_capture.revision,
            field: inputs
                .wave
                .field
                .as_ref()
                .map(|v| super::super::wave::FieldId(Arc::downgrade(v))),
        }
    }

    fn check(&self, p: &Project, both: bool) -> Result<(), String> {
        let s = &p.wave;
        let wave = s.active || both;
        let camera = (!s.active || both) && p.photo();
        let shared = camera && self.camera.is_none() || wave && s.binding() == Binding::SharedPhoto;
        if shared && self.photo.is_none() {
            return Err("Load the photograph used by this layout.".into());
        }
        if wave {
            self.wave
                .check(s, p.nm, matches!(self.camera, Some(Active::Map(_))))?;
        }
        if let Some(depth) = &self.depth {
            let size = match &self.camera {
                Some(Active::Original(photo)) => Some(photo.exposure.shot.size),
                Some(Active::Map(plane)) if plane.angular.is_none() => Some(plane.map.size),
                Some(Active::Map(_)) => None,
                None => self.photo.as_ref().map(|v| v.full.dimensions().into()),
            };
            if size != Some(depth.reference_size) {
                return Err("Photo depth does not match the embedded reference photograph.".into());
            }
        }
        Ok(())
    }

    fn select(&mut self, p: &Project, scope: Scope) -> Result<(), String> {
        self.check(p, scope.both)?;
        let wave = p.wave.active || scope.both;
        let camera = (!p.wave.active || scope.both) && p.photo();
        let binding = if wave {
            p.wave.binding()
        } else {
            Binding::Internal
        };
        if wave {
            self.wave.retain_active(&p.wave);
        } else {
            self.wave = Attachments::default();
        }
        if !scope.author {
            self.relief = None;
            self.materials = None;
            if binding != Binding::SharedPhoto && !(camera && self.camera.is_none()) {
                self.photo = None;
            }
        }
        if !camera {
            self.depth = None;
            if binding == Binding::Stokes && self.wave.detector.is_none() {
                if let Some(Active::Map(plane)) = &mut self.camera {
                    plane.angular = None;
                }
            } else {
                self.camera = None;
            }
        }
        Ok(())
    }

    fn install(self, b: &mut Bench, photo: &mut Photo) {
        fn replace(input: &mut ImageInput, art: Option<ImageArtwork>) {
            *input = ImageInput::default();
            if let Some(art) = art {
                input.install(art);
            }
        }
        replace(&mut photo.input, self.photo);
        b.capture.single();
        b.capture.active = self.camera;
        b.capture.editing = false;
        b.capture.bracket.leave();
        b.depth_capture = Default::default();
        if let Some(depth) = self.depth
            && let Some(source) = b.capture.photo(photo)
        {
            b.depth_capture.bind(source.depth_id(), depth);
        }
        b.light_field.close();
        b.author = Default::default();
        replace(&mut b.author.relief, self.relief);
        replace(&mut b.author.groups, self.materials);
        b.wave.restore_attachments(&mut b.project.wave, self.wave);
        b.detached = false;
    }
}

impl Snapshot {
    pub fn selected(bench: &Bench, photo: &Photo, scope: Scope) -> Result<Self, String> {
        let mut inputs = Inputs::current(bench, photo);
        inputs.select(&bench.project, scope)?;
        Ok(Self {
            project: bench.project.clone(),
            inputs,
        })
    }
}

/// Layout history is meaningful only with the corresponding photo and
/// complex source. Keep one reversible swap instead of mixing histories.
pub(super) struct Workspace {
    pub snapshot: Snapshot,
    pub name: Option<String>,
    pub undo: egui::util::undoer::Undoer<Project>,
}

impl Workspace {
    pub fn swap(self, b: &mut Bench, photo: &mut Photo) {
        let previous = Workspace {
            snapshot: Snapshot {
                project: b.project.clone(),
                inputs: Inputs::current(b, photo),
            },
            name: b.files.loaded_name.take(),
            undo: std::mem::take(&mut b.undo),
        };
        b.install(self.snapshot.project);
        self.snapshot.inputs.install(b, photo);
        b.undo = self.undo;
        b.files.loaded_name = self.name;
        b.files.previous = Some(Box::new(previous));
        b.presets.active_preset = None;
    }
}

#[cfg(test)]
mod tests;
