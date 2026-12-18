//! Coalesce preview requests, always keeping the last complete drawing
//! visible. Only a matching result may be applied, exported or sampled.
use super::{
    super::{
        capture::{AnalyzerPreview, ResultImage, texture},
        plate::Progress,
    },
    geometry::Inputs,
    model::{Design, Mode},
    render::{self, Guide},
};
use egui::{Context, TextureHandle, TextureId};
use image::{Rgb32FImage, RgbaImage};
use little_clip_core::jobs::task::{AsyncSlot, Task};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Clone, PartialEq)]
pub(super) struct Key {
    pub design: Design,
    pub textures: [Option<TextureId>; 3],
    pub neural: bool,
}

pub(super) struct Product {
    pub result: ResultImage,
    pub guides: Vec<(Guide, TextureHandle, Arc<RgbaImage>)>,
    pub size: [u32; 2],
    cached: Option<Arc<Rgb32FImage>>,
}

impl Product {
    pub fn native(&self) -> bool {
        self.result.map.size == self.size
    }
}

#[derive(Default)]
pub(super) struct Pipeline {
    pub analyzer: AnalyzerPreview,
    pub shown: Option<Product>,
    pub error: Option<String>,
    completed: Option<Key>,
    pending: Option<AsyncSlot<(Key, bool), Result<Product, String>>>,
    pub progress: Arc<Progress>,
}

fn reduced(
    image: &RgbaImage,
    [w, h]: [u32; 2],
    cancel: &AtomicBool,
) -> Result<Rgb32FImage, String> {
    let lut: [f32; 256] = std::array::from_fn(|v| egui::ecolor::linear_f32_from_gamma_u8(v as u8));
    super::super::sampling::average([image.width(), image.height()], [w, h], cancel, |u, v| {
        let [r, g, b, a] = image[(u, v)].0;
        [r, g, b].map(|v| lut[v as usize] * f32::from(a) / 255.)
    })
}

pub(super) fn compute(
    ctx: &Context,
    d: &Design,
    mut inputs: Inputs,
    native: bool,
    progress: &Progress,
    cancel: &AtomicBool,
) -> Result<Product, String> {
    let size = render::dimensions(d, &inputs)?;
    let draft = render::draft_size(size);
    if native {
        inputs.preview = None;
    } else if size != draft
        && d.mode != Mode::Rendered
        && inputs.preview.is_none()
        && let Some(photo) = &inputs.photo
    {
        progress.begin("Linearizing photo", 0);
        inputs.preview = Some(Arc::new(reduced(photo, draft, cancel)?));
    }
    let output = render::render(d, &inputs, !native, progress, cancel)?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    progress.begin("Preparing preview", 0);
    let guides = output
        .guides
        .into_iter()
        .map(|(v, image)| (v, texture(ctx, &image), Arc::new(image)))
        .collect();
    Ok(Product {
        result: ResultImage::from_map(ctx, output.map, None),
        guides,
        size,
        cached: inputs.preview,
    })
}

impl Pipeline {
    pub fn ready(&self, key: &Key) -> bool {
        self.completed.as_ref() == Some(key)
            && self.error.is_none()
            && self.pending.is_none()
            && self.shown.is_some()
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub fn cancel(&mut self) {
        self.pending = None;
    }

    fn retire(&mut self, key: &Key) {
        if let Some(((done, full), value)) = AsyncSlot::take_ready(&mut self.pending) {
            let outcome = value.map_err(|e| e.to_string()).and_then(|v| v);
            if &done == key || !full && done.textures == key.textures {
                self.completed = Some(done);
                match outcome {
                    Ok(mut new) => {
                        if full && let Some(before) = &mut self.shown {
                            new.guides = std::mem::take(&mut before.guides);
                            new.cached = before.cached.take();
                        }
                        self.shown = Some(new);
                        self.analyzer = Default::default();
                        self.error = None;
                    }
                    Err(e) => {
                        self.error = Some(e);
                        if let Some(p) = &mut self.shown {
                            p.cached = None;
                        }
                    }
                }
            }
        }
    }

    pub fn tick(&mut self, ctx: &Context, key: Key, mut inputs: Inputs, native: bool) {
        self.retire(&key);
        if !native && self.completed.as_ref() == Some(&key) {
            if self.pending.as_ref().is_some_and(|s| s.key.0 != key) {
                self.pending = None;
            }
            if self.pending.is_some() {
                ctx.request_repaint_after(Duration::from_millis(25));
            }
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(20));
        if let Some(slot) = &self.pending {
            if slot.key.0 == key || !slot.key.1 && slot.key.0.textures == key.textures {
                return;
            }
            self.pending = None;
        }
        if self
            .completed
            .as_ref()
            .is_some_and(|k| k.textures[0] == key.textures[0])
        {
            inputs.preview = self.shown.as_ref().and_then(|s| s.cached.clone());
        }
        self.progress = Arc::default();
        let progress = self.progress.clone();
        let ctx = ctx.clone();
        let design = key.design.clone();
        self.error = None;
        self.pending = Some(AsyncSlot::new(
            (key, native),
            Task::start_unbounded(crate::BackgroundJobs::global(), move |cancel| {
                let result = compute(&ctx, &design, inputs, native, &progress, cancel);
                ctx.request_repaint();
                result
            }),
        ));
    }
}
