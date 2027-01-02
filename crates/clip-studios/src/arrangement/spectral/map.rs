use super::{Axis, Ink, Scale};
use clip_timeline::{Id, Session, mix::Spectrogram};
use egui::{Color32, ColorImage, Rect, TextureHandle, TextureOptions, Ui, pos2};
use little_clip_core::{
    BackgroundJobs,
    jobs::task::{AsyncSlot, Task},
};
use std::{
    sync::{Arc, Weak},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq)]
struct Key {
    revision: u64,
    request: Spectrogram,
    dark: bool,
    floor: i32,
}

struct Raster<Image> {
    levels: Vec<u8>,
    image: Image,
}

#[derive(Default)]
pub(super) struct Cache {
    anchor: Weak<Session>,
    generation: u64,
    job: Option<AsyncSlot<Key, Result<Raster<ColorImage>, String>>>,
    complete: Option<(Key, Result<Raster<TextureHandle>, String>)>,
    wanted: Option<(Key, f64)>,
}

pub(super) struct Source {
    pub track: Id,
    pub session: Arc<Session>,
    pub floor: i32,
    pub moving: bool,
}

impl Cache {
    // Track insert, fader, spectral mask and label changes don't change
    // the displayed source. Compare immutable media identities as well as
    // edits so replacing a file under a reused source ID still invalidates.
    fn revision(&mut self, s: &Source) -> u64 {
        let current = Arc::downgrade(&s.session);
        if self.anchor.ptr_eq(&current) {
            return self.generation;
        }
        if self
            .anchor
            .upgrade()
            .is_none_or(|old| !same_source(&old, &s.session, s.track))
        {
            self.generation = self.generation.wrapping_add(1);
        }
        self.anchor = current;
        self.generation
    }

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
            revision: self.revision(&source),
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
                .map(|layer| Raster {
                    levels: layer.levels,
                    image: ui.ctx().load_texture(
                        "timeline spectral source",
                        layer.image,
                        TextureOptions::LINEAR,
                    ),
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
                Ok(texture) => paint(ui, axis, cached.request, &texture.image),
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
                    let image =
                        ColorImage::new([w, h], map.iter().map(|&v| colors[v as usize]).collect());
                    Ok(Raster { levels: map, image })
                },
            );
            self.job = Some(AsyncSlot::new(key, task));
        }
        ui.ctx().request_repaint_after(Duration::from_millis(28));
    }
    pub(super) fn peak(&self, time: f64, hz: f32, tolerance: f32) -> Option<f32> {
        let (key, Ok(image)) = self.complete.as_ref()? else {
            return None;
        };
        if self.busy() {
            return None;
        }
        peak(&key.request, &image.levels, time, hz, tolerance)
    }
    pub(super) fn busy(&self) -> bool {
        self.wanted.is_some()
    }
}

fn same_source(a: &Session, b: &Session, track: Id) -> bool {
    let (Some(before), Some(after)) = (a.project.track(track), b.project.track(track)) else {
        return false;
    };
    a.project.rate == b.project.rate
        && before.spectral.window == after.spectral.window
        && before.clips == after.clips
        && before.clips.iter().all(|c| {
            a.media
                .get(&c.source)
                .zip(b.media.get(&c.source))
                .is_some_and(|(x, y)| Arc::ptr_eq(x, y))
        })
}

/// Favor the strongest nearby ridge, but don't jump on silence or on
/// a slope that only leads to a distant peak outside the capture radius.
fn peak(req: &Spectrogram, levels: &[u8], time: f64, hz: f32, tolerance: f32) -> Option<f32> {
    let x = (((time - req.start) / (req.end - req.start)) * req.width as f64) as usize;
    let y = (1. - req.scale.fraction(hz)) * req.height as f32 - 0.5;
    let level = |i: usize| levels[i * req.width + x.min(req.width - 1)];
    let lo = ((y - tolerance).ceil() as usize).max(1);
    let hi = ((y + tolerance).floor() as usize).min(req.height - 2);
    let score = |i: usize| f32::from(level(i)) - (y - i as f32).abs() * 1.5;
    let row = (lo..=hi)
        .filter(|&i| level(i) > 70 && level(i) >= level(i - 1) && level(i) >= level(i + 1))
        .max_by(|&a, &b| score(a).total_cmp(&score(b)))?;
    Some(req.scale.hz(1. - (row as f32 + 0.5) / req.height as f32))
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_reuse_the_pre_fx_display_but_fft_and_source_changes_invalidate_it() {
        let mut s = Session::new("Trace", 48000);
        let track = s.project.add_track(clip_timeline::Kind::Audio, "Source");
        let mut next = s.clone();
        let edits = &mut next.project.tracks[0].spectral.edits;
        edits.push(super::super::Edit::rectangle(0., 0.5, 150., 400.));
        assert!(same_source(&s, &next, track));
        next.project.tracks[0].spectral.window *= 2;
        assert!(!same_source(&s, &next, track));
        next.project.tracks[0].spectral.window /= 2;
        next.project.rate = 44100;
        assert!(!same_source(&s, &next, track));
    }

    #[test]
    fn magnetic_brush_uses_local_peaks_in_the_requested_time_column() {
        let session = Session::new("Tone", 48000);
        let mut project = session.project;
        let track = project.add_track(clip_timeline::Kind::Audio, "Tone");
        let req = Spectrogram {
            track,
            start: 0.,
            end: 4.,
            width: 4,
            height: 100,
            scale: Scale {
                low: 0.,
                high: 10000.,
                log: false,
            },
        };
        let mut levels = vec![0; 400];
        levels[50 * 4 + 1] = 205;
        levels[20 * 4 + 1] = 226;
        assert_eq!(peak(&req, &levels, 0.5, 4900., 11.), None);
        assert_eq!(peak(&req, &levels, 1.5, 5200., 11.), Some(4950.));
        assert_eq!(peak(&req, &levels, 1.5, 7600., 11.), Some(7950.));
        assert_eq!(peak(&req, &levels, 1.5, 3000., 11.), None);
    }
}
