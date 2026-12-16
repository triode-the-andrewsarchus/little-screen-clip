use crate::BackgroundJobs;
use clip_studios::onnx_runtime::{self, DEPTH_ANYTHING_V3_MODEL_NAME};
use egui::{Context, TextureId};
use image::{GrayImage, RgbaImage};
use little_clip_core::jobs::task::Task;
use std::{sync::Arc, time::Duration};

#[derive(Default)]
pub(in super::super) struct Depth {
    source: Option<TextureId>,
    job: Option<Task<Result<GrayImage, String>>>,
    field: Option<Result<Arc<GrayImage>, String>>,
}
impl Depth {
    pub fn get(
        &mut self,
        ctx: &Context,
        source: TextureId,
        photo: &Arc<RgbaImage>,
    ) -> Result<Option<Arc<GrayImage>>, String> {
        if self.source != Some(source) {
            let photo = photo.clone();
            self.field = None;
            self.source = Some(source);
            self.job = Some(Task::start_unbounded(
                BackgroundJobs::global(),
                move |cancel| {
                    let path = onnx_runtime::ensure_model_cancellable(
                        DEPTH_ANYTHING_V3_MODEL_NAME,
                        None,
                        cancel,
                        |_, _| {},
                    )?;
                    let scaled = if photo.width().max(photo.height()) > 1024 {
                        let scale = 1024. / photo.width().max(photo.height()) as f64;
                        image::imageops::thumbnail(
                            photo.as_ref(),
                            (photo.width() as f64 * scale).round().max(1.) as u32,
                            (photo.height() as f64 * scale).round().max(1.) as u32,
                        )
                    } else {
                        photo.as_ref().clone()
                    };
                    let map = clip_studios::image_preview::run_native_depth_map(&scaled, &path)?;
                    Ok(GrayImage::from_fn(map.width(), map.height(), |x, y| {
                        image::Luma([map[(x, y)][0]])
                    }))
                },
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
