use super::{Axis, Ink, Scale};
use clip_timeline::{Id, Session, mix::Spectrogram};
use egui::{Color32, ColorImage, Rect, TextureHandle, TextureOptions, Ui, pos2};
use little_clip_core::{
    BackgroundJobs,
    jobs::task::{AsyncSlot, Task},
};
use std::{sync::Arc, time::Duration};

#[derive(Clone, Copy, PartialEq)]
struct Key {
    revision: u64,
    request: Spectrogram,
    dark: bool,
    floor: i32,
}

#[derive(Default)]
pub(super) struct Cache {
    job: Option<AsyncSlot<Key, Result<ColorImage, String>>>,
    complete: Option<(Key, Result<TextureHandle, String>)>,
    wanted: Option<(Key, f64)>,
}

pub(super) struct Source {
    pub revision: u64,
    pub track: Id,
    pub session: Arc<Session>,
    pub floor: i32,
    pub moving: bool,
}

impl Cache {
    pub(super) fn draw(&mut self, ui: &Ui, axis: Axis, scale: Scale, source: Source, ink: Ink) {
        let request = Spectrogram {
            track: source.track,
            start: axis.left,
            end: axis.right(),
            scale,
            width: (axis.rect.width().ceil() as usize).clamp(2, 2048),
            height: (axis.rect.height().ceil() as usize).clamp(2, 768),
        };
        let key = Key {
            revision: source.revision,
            request,
            dark: ink.dark,
            floor: source.floor,
        };
        if let Some((done, result)) = AsyncSlot::take_ready(&mut self.job)
            && done == key
        {
            let result = result
                .map_err(|e| e.to_string())
                .and_then(|r| r)
                .map(|image| {
                    ui.ctx()
                        .load_texture("timeline spectral source", image, TextureOptions::LINEAR)
                });
            self.complete = Some((key, result));
        }
        ui.painter().rect_filled(axis.rect, 0, ink.canvas);
        if let Some((cached, texture)) = &self.complete
            && cached.request.track == request.track
            && cached.request.scale == scale
            && cached.dark == ink.dark
        {
            match texture {
                Ok(texture) => paint(ui, axis, cached.request, texture),
                Err(error) if *cached == key => super::center(ui, axis.rect, error, ink.red),
                _ => {}
            }
            if *cached == key {
                self.wanted = None;
                self.job = None;
                return;
            }
        }
        self.queue(ui, key, source);
    }

    fn queue(&mut self, ui: &Ui, key: Key, source: Source) {
        let now = ui.input(|i| i.time);
        if self.wanted.is_none_or(|(k, _)| k != key) {
            self.wanted = Some((key, now));
            self.job = None;
        }
        if self.job.is_none() && !source.moving && self.wanted.is_some_and(|(_, t)| now - t >= 0.06)
        {
            let task = Task::start(
                BackgroundJobs::global(),
                Duration::from_secs(90),
                move |cancel| {
                    let engine = Box::<super::super::bridge::audacity::Engine>::default();
                    let map = key.request.compute(&source.session, Some(engine), cancel)?;
                    let colors = palette(key.dark, key.floor);
                    let [w, h] = [key.request.width, key.request.height];
                    Ok(ColorImage::new(
                        [w, h],
                        map.into_iter().map(|v| colors[v as usize]).collect(),
                    ))
                },
            );
            self.job = Some(AsyncSlot::new(key, task));
        }
        ui.ctx().request_repaint_after(Duration::from_millis(28));
    }
    pub(super) fn busy(&self) -> bool {
        self.wanted.is_some()
    }
}

fn paint(ui: &Ui, axis: Axis, req: Spectrogram, texture: &TextureHandle) {
    let rect = axis.range(req.start, req.end);
    if rect.is_positive() {
        let x = |v: f32| ((axis.time(v) - req.start) / (req.end - req.start)) as f32;
        let uv = Rect::from_min_max(pos2(x(rect.left()), 0.), pos2(x(rect.right()), 1.));
        ui.painter().image(texture.id(), rect, uv, Color32::WHITE);
    }
}

pub(super) fn palette(dark: bool, floor: i32) -> [Color32; 256] {
    let stops = if dark {
        [
            [12, 15, 24],
            [40, 32, 80],
            [51, 77, 146],
            [25, 161, 177],
            [112, 220, 177],
            [245, 211, 100],
            [255, 248, 221],
        ]
    } else {
        [
            [245, 245, 252],
            [206, 220, 246],
            [128, 188, 218],
            [43, 147, 169],
            [68, 68, 153],
            [158, 44, 97],
            [87, 12, 40],
        ]
    }
    .map(|[r, g, b]| Color32::from_rgb(r, g, b));
    std::array::from_fn(|i| {
        let t = (1. - (255 - i) as f32 * (120. / 255.) / floor as f32).clamp(0., 1.) * 6.;
        let j = (t as usize).min(5);
        stops[j].lerp_to_gamma(stops[j + 1], t - j as f32)
    })
}
