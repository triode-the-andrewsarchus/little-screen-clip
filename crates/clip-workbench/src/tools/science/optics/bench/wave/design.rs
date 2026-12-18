//! Work backwards from a detector intensity to an editable phase plate.
//! A trial is separate from the live apparatus until the user applies it.
mod canvas;
mod controls;
mod render;
#[cfg(test)]
mod tests;

use super::super::{data::Import, plate::Progress};
use super::{
    process::{Data, Plane, ResultSet},
    *,
};
use crate::tools::art::ImageArtwork;
use clip_optics::{
    mask::paint::Ink,
    relay::design::{Options, Score},
};
use egui::{Context, TextureHandle};
use std::sync::{Weak, atomic::AtomicBool};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Pattern {
    #[default]
    Ring,
    Array,
    Photo,
    Paint,
}

#[derive(Clone, Copy, PartialEq)]
struct Goal {
    pattern: Pattern,
    center: [f64; 2],
    radius: f64,
    width: f64,
    inset: f64,
    loose: bool,
    options: Options,
}

impl Default for Goal {
    fn default() -> Self {
        Self {
            pattern: Pattern::Ring,
            center: [0.; 2],
            radius: 0.165,
            width: 0.018,
            inset: 0.135,
            loose: true,
            options: Options::default(),
        }
    }
}

struct Painting {
    canvas: Mask,
    editor: editor::Editor,
    redo: Vec<Stroke>,
}

impl Default for Painting {
    fn default() -> Self {
        let mut editor = editor::Editor::default();
        editor.pen = Stroke {
            radius_mm: 0.016,
            amplitude: 1.,
            conjugate: false,
            ..Default::default()
        };
        Self {
            canvas: Mask {
                transmission: 0.,
                ..Default::default()
            },
            editor,
            redo: vec![],
        }
    }
}

struct Request {
    settings: Settings,
    spectrum: Arc<Data>,
    object: Arc<Data>,
    output: Grid,
    goal: Goal,
    photo: Option<Arc<RgbaImage>>,
    drawing: Mask,
}

struct Outcome {
    plate: clip_optics::mask::plate::Plate,
    codes: ImageArtwork,
    images: [TextureHandle; 4],
    history: Vec<Score>,
    best: usize,
    output: Grid,
    target: Vec<Option<f64>>,
    power: Vec<f64>,
    peak_fraction: f64,
}

#[derive(Default)]
pub(super) struct Session {
    goal: Goal,
    paint: Painting,
    target: ImageInput,
    frame: Weak<ResultSet>,
    result: Option<Outcome>,
    job: Import<Outcome>,
    progress: Arc<Progress>,
    live: bool,
    dirty: bool,
    focus: Option<usize>,
}

impl Session {
    pub(super) fn open_photo(&mut self, ctx: &Context, path: &std::path::Path) {
        // A dropped file may switch the target from a drawing to Photo.
        // Do not start a live calculation with an earlier photo during decode.
        self.target.art = None;
        self.target.open(ctx, path.to_owned());
        self.goal.pattern = Pattern::Photo;
        self.changed();
    }

    pub fn cancel(&mut self) {
        if self.job.busy() {
            self.job = Default::default();
        }
        self.dirty = false;
    }
    fn changed(&mut self) {
        self.job = Default::default();
        self.result = None;
        self.dirty = true;
    }
    fn observe(&mut self, result: Option<&Arc<ResultSet>>) {
        let frame = result.map_or_else(Weak::new, Arc::downgrade);
        if !frame.ptr_eq(&self.frame) {
            self.frame = frame;
            self.changed();
        }
    }

    fn compute(&mut self, ctx: &Context, s: &Settings, frame: &ResultSet) {
        let get = |id| frame.plane(id).cloned();
        let (Some(spectrum), Some(object), Some(out)) =
            (get(Plane::Spectrum), get(Plane::Object), get(Plane::Output))
        else {
            self.job.error =
                Some("The relay needs a settled scalar wave at all three planes.".into());
            return;
        };
        let request = Request {
            settings: s.clone(),
            spectrum,
            object,
            output: out.field().grid(),
            goal: self.goal,
            photo: self.target.art.as_ref().map(|a| a.full.clone()),
            drawing: self.paint.canvas.clone(),
        };
        self.dirty = false;
        self.progress = Default::default();
        self.progress
            .begin("Finding phase", self.goal.options.iterations + 1);
        let progress = self.progress.clone();
        let ctx = ctx.clone();
        self.job
            .generate(move |cancel| request.render(&ctx, &progress, cancel));
    }
}
