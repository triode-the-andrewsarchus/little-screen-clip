//! Shared photographic samples for both geometric engines. Integrate
//! radiance and the optional brightness-weighted component before tracing.
//! A preview owns its cache. A changed source cannot reuse a previous field.
use super::super::{
    Kind, Part,
    capture::{
        Shot,
        solve::{Map, Pixel},
    },
};
use clip_optics::lightfield::{Frame, Stack};
use egui::ecolor::linear_f32_from_gamma_u8;
use image::{GrayImage, Rgb32FImage, RgbaImage};
use std::borrow::Cow;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};

type Rgb = [f32; 3];

pub(in super::super) fn linear([r, g, b, a]: [u8; 4]) -> Rgb {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    let lut = LUT.get_or_init(|| std::array::from_fn(|i| linear_f32_from_gamma_u8(i as u8)));
    [r, g, b].map(|v| lut[v as usize] * (a as f32 / 255.))
}

pub(in super::super) fn linear_source([r, g, b, a]: [u8; 4], negative: bool) -> Rgb {
    linear(if negative {
        [255 - r, 255 - g, 255 - b, a]
    } else {
        [r, g, b, a]
    })
}

/// An exposed photograph can also feed the wave editor. Keep the decoded
/// samples shared, including the transfer function chosen for integer data.
#[derive(Clone)]
pub(in super::super) struct Exposure {
    pub shot: Arc<Shot>,
    pub linear: bool,
}

#[derive(Clone, Copy)]
pub(in super::super) enum Radiance<'a> {
    Encoded(&'a RgbaImage),
    Measured(&'a Map),
    Original(&'a Exposure),
    Preview(&'a Rgb32FImage),
}

impl<'a> Radiance<'a> {
    pub fn new(
        display: &'a RgbaImage,
        map: Option<&'a Map>,
        exposure: Option<&'a Exposure>,
    ) -> Self {
        match (map, exposure) {
            (Some(m), _) => Self::Measured(m),
            (_, Some(e)) => Self::Original(e),
            _ => Self::Encoded(display),
        }
    }
    pub fn size(self) -> [u32; 2] {
        match self {
            Self::Encoded(img) => img.dimensions().into(),
            Self::Measured(map) => map.size,
            Self::Original(e) => e.shot.size,
            Self::Preview(img) => img.dimensions().into(),
        }
    }
    pub fn rgb(self, x: u32, y: u32, negative: bool) -> Rgb {
        let i = match self {
            Self::Encoded(img) => return linear_source(img[(x, y)].0, negative),
            Self::Measured(map) => map.pixels[(y * map.size[0] + x) as usize].i,
            Self::Original(e) => e.shot.native.pixel(x, y, e.linear),
            Self::Preview(img) => img[(x, y)].0,
        };
        if negative {
            Pixel {
                i,
                ..Pixel::default()
            }
            .negative()
            .i
        } else {
            i
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Request {
    size: [u32; 2],
    negative: bool,
    highlights: bool,
}

pub(in super::super) struct Light {
    pub rgb: Vec<Rgb>,
    highlights: Vec<Rgb>,
}

impl Light {
    pub fn polarized(&self, i: usize) -> Rgb {
        self.highlights
            .get(i)
            .copied()
            .unwrap_or_else(|| highlight(self.rgb[i]))
    }
}

fn highlight([r, g, b]: Rgb) -> Rgb {
    let weight = (0.2126 * r + 0.7152 * g + 0.0722 * b).sqrt().min(1.);
    [r, g, b].map(|v| v * weight)
}

impl Request {
    fn reduce(self, photo: Radiance<'_>, cancel: &AtomicBool) -> Option<Light> {
        let source = photo.size();
        let [w, h] = self.size.map(|v| v as usize);
        let mut rgb = vec![[0.; 3]; w * h];
        let mut highlights = if self.highlights {
            vec![[0.; 3]; w * h]
        } else {
            Vec::new()
        };
        let mut chunks = highlights.chunks_mut(8 * w);
        let strips = rgb
            .chunks_mut(8 * w)
            .enumerate()
            .map(|(k, row)| (k, row, chunks.next()));
        clip_optics::try_tiles(strips, |(k, strip, mut bright)| {
            if cancel.load(Ordering::Relaxed) {
                return Err(());
            }
            for (j, p) in strip.iter_mut().enumerate() {
                let x = (j % w) as u32;
                let y = (8 * k + j / w) as u32;
                if source == self.size {
                    *p = photo.rgb(x, y, self.negative);
                    continue;
                }
                let mut power = [0.; 3];
                let mut pol = [0.; 3];
                super::footprint([x, y], source, self.size, |u, v, weight| {
                    let color = photo.rgb(u, v, self.negative);
                    add(&mut power, color, weight);
                    if self.highlights {
                        add(&mut pol, highlight(color), weight);
                    }
                });
                *p = power.map(|v| v as f32);
                if let Some(row) = &mut bright {
                    row[j] = pol.map(|v| v as f32);
                }
            }
            Ok(())
        })
        .ok()?;
        Some(Light { rgb, highlights })
    }
}

fn add(sum: &mut [f64; 3], color: Rgb, weight: f64) {
    for (v, r) in sum.iter_mut().zip(color) {
        *v += weight * f64::from(r);
    }
}

/// Retain at most four reduced images for the current source. Full-size
/// photographic renders and large grids never enter this preview cache.
pub(in super::super) struct Cache {
    pub photo: Arc<RgbaImage>,
    pub angular: Option<Arc<Stack>>,
    pub exposure: Option<Exposure>,
    pub fast: bool,
    entries: Mutex<Vec<(Request, Arc<Light>)>>,
}

impl Cache {
    pub fn new(photo: Arc<RgbaImage>) -> Self {
        Self {
            photo,
            entries: Mutex::default(),
            angular: None,
            exposure: None,
            fast: false,
        }
    }
    pub fn matches(&self, photo: &Arc<RgbaImage>, field: Option<&Arc<Stack>>, fast: bool) -> bool {
        self.fast == fast
            && Arc::ptr_eq(&self.photo, photo)
            && match (&self.angular, field) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }

    pub fn input<'a>(&'a self, map: Option<&'a Map>, depth: Option<&'a GrayImage>) -> Input<'a> {
        Input {
            photo: &self.photo,
            map,
            depth,
            cache: Some(self),
        }
    }
}

#[derive(Clone, Copy)]
pub(in super::super) struct Input<'a> {
    pub photo: &'a RgbaImage,
    pub map: Option<&'a Map>,
    pub depth: Option<&'a GrayImage>,
    pub cache: Option<&'a Cache>,
}

#[cfg(test)]
impl<'a> From<&'a RgbaImage> for Input<'a> {
    fn from(photo: &'a RgbaImage) -> Self {
        Self {
            photo,
            cache: None,
            map: None,
            depth: None,
        }
    }
}

impl<'a> Input<'a> {
    pub fn radiance(self) -> Radiance<'a> {
        Radiance::new(
            self.photo,
            self.map,
            self.cache.and_then(|c| c.exposure.as_ref()),
        )
    }

    fn reduction_source(self, negative: bool, highlights: bool) -> Radiance<'a> {
        // Negative and brightness-weighted sources must apply nonlinear
        // operations to each original sample before area averaging.
        match self.radiance() {
            Radiance::Original(e)
                if !negative && !highlights && self.cache.is_some_and(|c| c.fast) =>
            {
                Radiance::Preview(e.shot.light(e.linear))
            }
            source => source,
        }
    }

    pub fn light(
        self,
        size: [u32; 2],
        negative: bool,
        highlights: bool,
        cancel: &AtomicBool,
    ) -> Option<Arc<Light>> {
        if cancel.load(Ordering::Relaxed) || size.contains(&0) {
            return None;
        }
        let photo = self.reduction_source(negative, highlights);
        let reduced = size != photo.size();
        let key = Request {
            size,
            negative,
            highlights: reduced && highlights,
        };
        let cache = self.cache.filter(|c| {
            reduced
                && u64::from(size[0]) * u64::from(size[1]) <= 1_048_576
                && std::ptr::eq(c.photo.as_ref(), self.photo)
        });
        if let Some(cache) = cache
            && let Some((_, hit)) = cache.entries.lock().ok()?.iter().find(|(r, _)| *r == key)
        {
            return Some(hit.clone());
        }
        let result = Arc::new(key.reduce(photo, cancel)?);
        if let Some(cache) = cache {
            let mut entries = cache.entries.lock().ok()?;
            if entries.len() >= 4 {
                entries.remove(0);
            }
            entries.push((key, result.clone()));
        }
        Some(result)
    }
}

/// Negate each native view before spatial or directional interpolation,
/// preserving the normalized polarization where light was recorded.
fn invert(field: &Stack, cancel: &AtomicBool) -> Option<Stack> {
    use clip_optics::archive::{Origin, Samples as Format};
    let mut views = Vec::with_capacity(field.frames().len());
    let size = field.size();
    for view in field.frames() {
        let sample = |k| {
            let [i, q, u, v] = view.at(k);
            Pixel {
                i,
                q,
                u,
                v,
                confidence: 0.,
            }
            .negative()
        };
        let frame = if view.samples() == Format::RadianceRgb32 {
            Frame::rgb(size, cancel, |k| sample(k).i)
        } else {
            Frame::stokes(size, Origin::Generated, None, cancel, |k| {
                let p = sample(k);
                [p.i, p.q, p.u, p.v]
            })
        }
        .ok()?;
        views.push(Arc::new(frame));
    }
    Stack::new(field.array(), field.pitch_mm(), views).ok()
}

/// A source and a slide are independent users of the same photograph.
/// Either may be negative. Slides modulate intensity and never inherit
/// the polarization of an emitting source or its brightness weighting.
#[derive(Default)]
pub(in super::super) struct Samples<'a> {
    images: [Option<Arc<Light>>; 2],
    emission: [Option<Measurement<'a>>; 2],
}

enum Measurement<'a> {
    Plane(Cow<'a, [Pixel]>),
    Angular(Stack),
}

#[derive(Clone, Copy, Default)]
struct Usage {
    emitter: bool,
    slide: bool,
    highlights: bool,
}

impl Usage {
    fn in_scene(scene: &[Part]) -> [Self; 2] {
        let mut uses = [Self::default(); 2];
        for p in scene.iter().filter(|p| !p.muted) {
            let request = &mut uses[usize::from(p.negative)];
            if p.is_photo_source() {
                request.emitter = true;
                request.highlights |= p.light.highlights && p.light.degree != 0.;
            }
            request.slide |= p.kind == Kind::Slide;
        }
        uses
    }
}

impl<'a> Input<'a> {
    fn calibrated(
        self,
        map: &'a Map,
        size: [u32; 2],
        negative: bool,
        cancel: &AtomicBool,
    ) -> Option<Measurement<'a>> {
        let Some(field) = self.cache.and_then(|cache| cache.angular.as_deref()) else {
            return map
                .camera_samples(size, negative, cancel)
                .map(Measurement::Plane);
        };
        let field = if negative {
            invert(field, cancel)?
        } else {
            field.clone()
        };
        field.resized(size, cancel).ok().map(Measurement::Angular)
    }

    pub fn prepare(
        self,
        scene: &[Part],
        size: [u32; 2],
        cancel: &AtomicBool,
    ) -> Option<Samples<'a>> {
        let mut result = Samples::default();
        for (k, usage) in Usage::in_scene(scene).into_iter().enumerate() {
            let negative = k == 1;
            let measured = self.map.filter(|_| usage.emitter);
            if let Some(map) = measured {
                result.emission[k] = Some(self.calibrated(map, size, negative, cancel)?);
            }
            if usage.slide || (usage.emitter && measured.is_none()) {
                result.images[k] = Some(self.light(
                    size,
                    negative,
                    usage.highlights && measured.is_none(),
                    cancel,
                )?);
            }
        }
        Some(result)
    }
}
impl Samples<'_> {
    pub fn image(&self, negative: bool) -> Option<&Light> {
        self.images[usize::from(negative)].as_deref()
    }

    pub fn map(&self, negative: bool) -> Option<&[Pixel]> {
        match self.emission[usize::from(negative)].as_ref()? {
            Measurement::Plane(samples) => Some(samples),
            Measurement::Angular(_) => None,
        }
    }

    pub fn angular(&self, negative: bool) -> Option<&Stack> {
        match self.emission[usize::from(negative)].as_ref()? {
            Measurement::Angular(field) => Some(field),
            Measurement::Plane(_) => None,
        }
    }

    pub fn channel(&self, source: &Part, i: usize, c: usize) -> [f32; 4] {
        if !source.is_photo_source() {
            return [1., 0., 0., 0.];
        }
        if let Some(map) = self.map(source.negative) {
            let p = map[i];
            return [p.i[c], p.q[c], p.u[c], p.v[c]];
        }
        let Some(light) = self.image(source.negative) else {
            return [0.; 4];
        };
        let q = if source.light.highlights {
            light.polarized(i)[c]
        } else {
            0.
        };
        [light.rgb[i][c], q, 0., 0.]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn bright_opaque_and_hidden_colors_contribute_in_linear_light() {
        let image = RgbaImage::from_fn(4, 2, |x, _| {
            Rgba(match x {
                0 => [255; 4],
                1 => [0, 0, 0, 255],
                2 => [255, 0, 0, 0],
                _ => [0, 255, 0, 128],
            })
        });
        let input = Input::from(&image);
        let pos = input.light([2, 1], false, true, &false.into()).unwrap();
        let neg = input.light([2, 1], true, true, &false.into()).unwrap();
        assert_eq!(pos.rgb[0], [0.5; 3]);
        assert_eq!(neg.rgb[0], [0.5; 3]);
        assert_eq!(pos.polarized(0), [0.5; 3]);
        assert_eq!(neg.polarized(0), [0.5; 3]);
        assert_eq!(pos.rgb[1], [0., 64. / 255., 0.]);
        assert_eq!(neg.rgb[1], [64. / 255., 0., 64. / 255.]);
    }

    #[test]
    fn linear_hdr_and_artist_weight_survive_box_integration_without_unphysical_stokes() {
        let values = Arc::new(Rgb32FImage::from_fn(4, 2, |x, _| {
            image::Rgb([[0., 0.25, 1.25, 8.][x as usize]; 3])
        }));
        let shot = Shot::from_detector(
            &egui::Context::default(),
            "HDR".into(),
            values,
            &false.into(),
        )
        .unwrap();
        let mut cache = Cache::new(Arc::new(RgbaImage::new(1, 1)));
        cache.exposure = Some(Exposure { shot, linear: true });
        let input = cache.input(None, None);
        assert_eq!(input.radiance().size(), [4, 2]);
        for fast in [false, true] {
            cache.fast = fast;
            let input = cache.input(None, None);
            let integrated = input.light([2, 1], false, true, &false.into()).unwrap();
            assert_eq!(integrated.rgb, [[0.125; 3], [4.625; 3]]);
            assert_eq!(integrated.polarized(0), [0.0625; 3]);
            assert_eq!(integrated.polarized(1), [4.625; 3]);
            let full = input.light([4, 2], false, false, &false.into()).unwrap();
            assert_eq!(full.rgb[3], [8.; 3]);
            assert_eq!(full.polarized(3), [8.; 3]);
            let inverse = input.light([2, 1], true, false, &false.into()).unwrap();
            assert_eq!(inverse.rgb[1], [0.; 3]);
        }
    }

    #[test]
    fn reduced_cache_tracks_source_polarity_and_weighting_and_obeys_cancellation() {
        let cache = Cache::new(Arc::new(RgbaImage::from_pixel(50, 6, Rgba([255; 4]))));
        let input = cache.input(None, None);
        let read = |size, negative, highlights| {
            input
                .light(size, negative, highlights, &false.into())
                .unwrap()
        };
        let one = read([4, 1], false, true);
        assert!(Arc::ptr_eq(&one, &read([4, 1], false, true)));
        assert!(!Arc::ptr_eq(&one, &read([4, 1], false, false)));
        assert_eq!(read([4, 1], true, true).rgb[0], [0.; 3]);
        assert!(input.light([4, 1], false, true, &true.into()).is_none());
        let native = read([50, 6], false, false);
        assert!(!Arc::ptr_eq(&native, &read([50, 6], false, false)));
        let other = RgbaImage::new(50, 6);
        let different = Input {
            photo: &other,
            ..input
        }
        .light([4, 1], false, true, &false.into())
        .unwrap();
        assert_eq!(different.rgb[0], [0.; 3]);
        for i in 1..12 {
            read([i, 1], false, false);
        }
        assert_eq!(cache.entries.lock().unwrap().len(), 4);
    }

    #[test]
    fn negative_stokes_images_preserve_polarization_before_reduction() {
        let a = Pixel {
            i: [1.; 3],
            v: [-1.; 3],
            ..Default::default()
        };
        let b = Pixel {
            i: [0.25; 3],
            u: [0.125; 3],
            ..Default::default()
        };
        let m = Map::new(
            [3, 1],
            vec![a, b, Pixel::default()],
            clip_optics::archive::Origin::MeasuredFull,
        );
        assert!(matches!(
            m.camera_samples([3, 1], false, &false.into()),
            Some(Cow::Borrowed(_))
        ));
        let neg = m.camera_samples([3, 1], true, &false.into()).unwrap();
        assert!(neg[0].v[1].abs() < 1e-7);
        assert!((neg[1].u[2] / neg[1].i[2] - 0.5).abs() < 1e-7);
        assert_eq!(neg[2].i, [1.; 3]);
        assert_eq!(neg[2].degree(), 0.);
        let reduced = m.camera_samples([1, 1], true, &false.into()).unwrap();
        assert!((reduced[0].i[0] - (1. + neg[1].i[0]) / 3.).abs() < 1e-7);
        assert!((reduced[0].u[0] - neg[1].u[0] / 3.).abs() < 1e-7);
        assert!(m.camera_samples([1, 1], true, &true.into()).is_none());
    }
}
