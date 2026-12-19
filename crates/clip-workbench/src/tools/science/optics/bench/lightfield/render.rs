//! Coalesce pointer motion while allowing a bounded preview to finish.
//! A pending original-size request is cancelled on a change of calibration
//! or focus. Analyzer changes use the same Stokes plane throughout.
use super::*;
use clip_optics::archive::Origin;
use egui::Context;
use little_clip_core::jobs::task::AsyncSlot;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq)]
struct Key {
    revision: u64,
    focus: Focus,
    native: bool,
}
pub(super) struct Product {
    key: Key,
    pub draft: Arc<Stack>,
    pub plane: ResultImage,
    pub analyzer: capture::AnalyzerPreview,
}
#[derive(Default)]
pub(super) struct Pipeline {
    pub shown: Option<Product>,
    pending: Option<AsyncSlot<Key, Result<Product, String>>>,
    completed: Option<Key>,
    pub error: Option<String>,
    pub native: bool,
}

fn preview_size(source: &Stack) -> [u32; 2] {
    let [w, h] = source.size();
    let rays = f64::from(w) * f64::from(h) * source.array().views() as f64;
    let factor = (3_000_000. / rays)
        .sqrt()
        .min(800. / f64::from(w.max(h)))
        .min(1.);
    [w, h].map(|v| (f64::from(v) * factor).round().max(2.) as u32)
}

pub(super) fn pixel([i, q, u, v]: lightfield::Radiance) -> Pixel {
    Pixel {
        i,
        q,
        u,
        v,
        confidence: 0.,
    }
}

fn compute(
    ctx: &Context,
    key: Key,
    native: Arc<Stack>,
    cached: Option<Arc<Stack>>,
    cancel: &AtomicBool,
) -> Result<Product, String> {
    let draft = match cached {
        Some(s) => s,
        None => Arc::new(native.resized(preview_size(&native), cancel)?),
    };
    let field = if key.native { &native } else { &draft };
    let values = field.refocus(key.focus, cancel)?;
    let origin = if matches!(key.focus.aperture, Aperture::View(_))
        && key.focus.z_mm == 0.
        && !key.focus.irradiance
        && field.size() == native.size()
    {
        field.frames()[0].origin()
    } else {
        Origin::Generated
    };
    let mut map = Map::new(
        field.size(),
        values.into_iter().map(pixel).collect(),
        origin,
    );
    map.pitch_mm = Some(field.pitch_mm());
    map.simulation = field.frames()[0].simulation();
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    Ok(Product {
        key,
        draft,
        plane: ResultImage::from_map(ctx, map, None),
        analyzer: Default::default(),
    })
}

impl Pipeline {
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub fn cancel(&mut self) {
        self.pending = None;
        self.native = false;
    }
    pub fn ready(&self, revision: u64, focus: Focus) -> bool {
        self.error.is_none()
            && self.pending.is_none()
            && self
                .shown
                .as_ref()
                .is_some_and(|p| p.key.revision == revision && p.key.focus == focus)
    }

    fn retire(&mut self, key: Key) {
        let Some((done, value)) = AsyncSlot::take_ready(&mut self.pending) else {
            return;
        };
        if done.revision != key.revision || done.native && done != key {
            return;
        }
        self.completed = Some(done);
        match value.map_err(|e| e.to_string()).and_then(|r| r) {
            Ok(product) => {
                self.shown = Some(product);
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    pub fn tick(&mut self, ctx: &Context, views: &Views, focus: Focus) {
        let Ok(source) = &views.complete else {
            *self = Self::default();
            return;
        };
        let revision = views.revision;
        let changed = |k: Key| k.revision != revision || k.focus != focus;
        if self
            .pending
            .as_ref()
            .map(|s| s.key)
            .or(self.completed)
            .is_some_and(changed)
        {
            self.native = false;
        }
        let key = Key {
            revision,
            focus,
            native: self.native,
        };
        self.retire(key);
        if self.completed == Some(key) {
            self.pending = None;
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(20));
        if self.pending.as_ref().is_some_and(|s| {
            s.key == key || s.key.revision == revision && !s.key.native && !key.native
        }) {
            return;
        }
        let cache = self
            .shown
            .as_ref()
            .filter(|p| p.key.revision == revision)
            .map(|p| p.draft.clone());
        self.error = None;
        let stack = source.clone();
        self.pending = Some(data::preview(ctx, key, move |ctx, key, cancel| {
            compute(ctx, key, stack, cache, cancel)
        }));
    }
}
