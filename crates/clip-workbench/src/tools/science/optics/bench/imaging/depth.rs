use crate::BackgroundJobs;
use clip_optics::depth::{Map, Units};
use clip_studios::onnx_runtime::{self, DEPTH_ANYTHING_V3_MODEL_NAME};
use egui::{Context, TextureId};
use image::RgbaImage;
use little_clip_core::jobs::task::Task;
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

pub(in super::super) fn infer(photo: &RgbaImage, cancel: &AtomicBool) -> Result<Map, String> {
    let path = onnx_runtime::ensure_model_cancellable(
        DEPTH_ANYTHING_V3_MODEL_NAME,
        None,
        cancel,
        |_, _| {},
    )?;
    let field = clip_studios::image_preview::run_native_depth_field(photo, &path)?;
    let size = [field.ncols() as u32, field.nrows() as u32];
    let low = field.iter().copied().fold(f32::INFINITY, f32::min);
    let shift = if low <= 0. { 1. - low } else { 0. };
    Map::new(
        size,
        Units::Relative,
        field.iter().map(|&z| [z + shift, 0.]).collect(),
    )
}

#[derive(Default)]
pub(in super::super) struct Depth {
    source: Option<TextureId>,
    job: Option<Task<Result<Map, String>>>,
    field: Option<Result<Arc<Map>, String>>,
}

impl Depth {
    pub fn get(
        &mut self,
        ctx: &Context,
        source: TextureId,
        photo: &Arc<RgbaImage>,
        captured: Option<&Arc<Map>>,
    ) -> Result<Option<Arc<Map>>, String> {
        if let Some(depth) = captured {
            if self.job.take().is_some() {
                self.source = None;
            }
            return Ok(Some(depth.clone()));
        }
        if self.source != Some(source) {
            let photo = photo.clone();
            self.field = None;
            self.source = Some(source);
            self.job = Some(Task::start_unbounded(
                BackgroundJobs::global(),
                move |cancel| infer(&photo, cancel),
            ));
        }
        if let Some(job) = &self.job {
            if let Some(done) = job.poll() {
                self.job = None;
                self.field = Some(
                    done.map_err(|e| e.to_string())
                        .and_then(|x| x)
                        .map(Arc::new),
                );
            } else {
                ctx.request_repaint_after(Duration::from_millis(25));
            }
        }
        self.field.clone().transpose()
    }
}
