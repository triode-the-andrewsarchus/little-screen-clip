//! A bounded set of exact samples for interactive readout. Overview pixels
//! use nearest-center decimation, so averaging cannot create a false phase.
use super::Target;
use clip_optics::{
    C,
    archive::{self, Header, MaskFile, Media, Origin, Samples},
    field::{
        Field, Grid,
        jones::{Jones, stokes},
    },
    relay::polarized::Orientation,
};
use egui::{Color32, ColorImage, ecolor::Hsva};
use std::{
    io::{Read, Seek, SeekFrom},
    sync::atomic::{AtomicBool, Ordering},
};

const SIDE: usize = 768;

#[derive(Clone, Copy)]
pub(super) enum Pixel {
    Wave([C; 2]),
    Photo([[f32; 3]; 4]),
}

impl Pixel {
    fn read(h: &Header, raw: &[u8]) -> Result<Self, String> {
        if !h.samples.is_field() {
            Ok(Self::Photo(h.stokes_at(raw)?))
        } else {
            let e = h.field_at(raw)?;
            if !stokes(e).into_iter().all(f64::is_finite) {
                return Err("Optical irradiance exceeds the display range.".into());
            }
            Ok(Self::Wave(e))
        }
    }

    pub fn state(self, band: Option<usize>) -> [f64; 4] {
        match self {
            Self::Wave(e) => stokes(e),
            Self::Photo(rgb) => rgb.map(|p| {
                let [r, g, b] = p.map(f64::from);
                band.map_or(0.2126 * r + 0.7152 * g + 0.0722 * b, |c| f64::from(p[c]))
            }),
        }
    }

    fn rgb(self) -> [f64; 3] {
        match self {
            Self::Wave(e) => [stokes(e)[0]; 3],
            Self::Photo(values) => values[0].map(f64::from),
        }
    }

    fn color(self, view: View, peak: f64) -> Color32 {
        let [i, q, u, v] = self.state(None);
        let level = (i / peak).clamp(0., 1.).sqrt();
        match view {
            View::Light => {
                let [r, g, b] = self
                    .rgb()
                    .map(|x| egui::ecolor::gamma_u8_from_linear_f32((x / peak) as f32));
                Color32::from_rgb(r, g, b)
            }
            View::Log => {
                Color32::from_gray(((1. + 1e6 * i / peak).ln() / 1_000_001_f64.ln() * 255.) as u8)
            }
            View::Phase(axis) => {
                let Self::Wave(field) = self else {
                    return Color32::BLACK;
                };
                let z = field[axis];
                let hue = (z.arg() / std::f64::consts::TAU).rem_euclid(1.);
                Hsva::new(hue as f32, 0.85, (z.norm() / peak.sqrt()).sqrt() as f32, 1.).into()
            }
            View::Linear => {
                let hue = (u.atan2(q) / std::f64::consts::TAU).rem_euclid(1.);
                Hsva::new(
                    hue as f32,
                    (q.hypot(u) / i.max(1e-30)).min(1.) as f32,
                    level as f32,
                    1.,
                )
                .into()
            }
            View::Circular => Hsva::new(
                if v < 0. { 0.58 } else { 0.04 },
                (v.abs() / i.max(1e-30)).min(1.) as f32,
                level as f32,
                1.,
            )
            .into(),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    Light,
    Log,
    Phase(usize),
    Linear,
    Circular,
}

impl View {
    fn visible(self, target: Target, samples: Samples) -> bool {
        match target {
            Target::Viewer => true,
            Target::Canvas(_) => self == Self::Light,
            Target::Strip => {
                matches!(self, Self::Light | Self::Phase(_))
                    || self == Self::Linear && samples == Samples::StokesRgb32
            }
        }
    }
}

pub(super) struct Page {
    pub name: &'static str,
    pub hint: &'static str,
    pub image: ColorImage,
}

pub(super) struct Raster {
    pub header: Header,
    pub size: [usize; 2],
    pub pages: Vec<Page>,
    pub samples: Vec<Pixel>,
}

fn dimensions(h: &Header, target: Target) -> [usize; 2] {
    let side = h.width.max(h.height) as usize;
    [h.width, h.height].map(|v| (v as usize * target.edge(SIDE).min(side)).div_ceil(side))
}

fn source(i: usize, shown: usize, original: u32) -> usize {
    (2 * i + 1) * original as usize / (2 * shown)
}

fn cancelled(token: &AtomicBool) -> Result<(), String> {
    if token.load(Ordering::Relaxed) {
        Err("Cancelled optical preview.".into())
    } else {
        Ok(())
    }
}

/// Center-sample a bounded display grid directly from the pinned input.
/// The archive readers have checked the row stride and byte extent.
pub(super) struct SampleGrid {
    pub original: [u32; 2],
    pub shown: [usize; 2],
    pub stride: usize,
    pub offset: u64,
}
impl SampleGrid {
    pub fn read<T>(
        &self,
        input: &mut (impl Read + Seek),
        cancel: &AtomicBool,
        decode: impl Fn(&[u8]) -> Result<T, String>,
    ) -> Result<Vec<T>, String> {
        let [w, h] = self.shown;
        let mut samples = Vec::with_capacity(w * h);
        let mut line = vec![0; self.original[0] as usize * self.stride];
        for y in 0..h {
            cancelled(cancel)?;
            let row = source(y, h, self.original[1]);
            input
                .seek(SeekFrom::Start(self.offset + (row * line.len()) as u64))
                .and_then(|_| input.read_exact(&mut line))
                .map_err(|e| e.to_string())?;
            for x in 0..w {
                let k = source(x, w, self.original[0]) * self.stride;
                samples.push(decode(&line[k..k + self.stride])?);
            }
        }
        Ok(samples)
    }
}

impl Raster {
    pub fn position(&self, i: usize) -> [usize; 2] {
        let [w, h] = self.size;
        [
            source(i % w, w, self.header.width),
            source(i / w, h, self.header.height),
        ]
    }

    pub fn validate_copy(bytes: &[u8], cancel: &AtomicBool) -> Result<(), String> {
        let (header, raw) = archive::unpack(bytes)?;
        let stride = header.samples.stride();
        for row in raw.chunks_exact(header.width as usize * stride) {
            cancelled(cancel)?;
            for pixel in row.chunks_exact(stride) {
                Pixel::read(&header, pixel)?;
            }
        }
        Ok(())
    }

    pub fn read(
        input: &mut (impl Read + Seek),
        length: u64,
        media: Media,
        target: Target,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let mut prefix = vec![0; length.min(archive::MAX_PREFIX as u64) as usize];
        input.read_exact(&mut prefix).map_err(|e| e.to_string())?;
        let (header, offset) = archive::prefix(&prefix, length)?;
        if media != header.media() {
            return Err("Optical file extension and pixel type disagree.".into());
        }
        let offset = if let Some(a) = header.array {
            let [cols, rows] = a.count;
            offset + header.frame_bytes()? * ((rows / 2) * cols + cols / 2)
        } else {
            offset
        };
        let grid = SampleGrid {
            original: [header.width, header.height],
            shown: dimensions(&header, target),
            stride: header.samples.stride(),
            offset: offset as u64,
        };
        let samples = grid.read(input, cancel, |bytes| Pixel::read(&header, bytes))?;
        Self::new(header, grid.shown, samples, target, cancel)
    }

    /// Aperture drawings have physical coordinates but no prescribed
    /// illumination or field of view. Use a labeled reference for fixed masks.
    fn reference_grid(file: &MaskFile) -> Result<Grid, String> {
        let doc = &file.drawing;
        let mask = &doc.mask;
        let extent = |[x, y]: [f64; 2]| x.abs().max(y.abs());
        let radius = mask.strokes.iter().fold(
            extent(mask.center_mm) + mask.radius_mm + mask.width_mm + mask.feather_mm,
            |a, stroke| {
                let bound = stroke.points.iter().copied().map(extent).fold(0., f64::max);
                a.max(bound * 2. + stroke.radius_mm + stroke.feather_mm)
            },
        );
        let axis_extent = doc.pupil.map_or(0., |p| {
            let t = p.pattern;
            match t.orientation {
                Orientation::Grating => extent(t.center_mm) + t.period_mm * 2.,
                Orientation::Azimuth => extent(t.center_mm) + mask.radius_mm,
                _ => 0.,
            }
        });
        let radius = if let Some(image) = file.image
            && let Some(plate) = image.plate
        {
            let outer = plate
                .corners(image.size)
                .into_iter()
                .map(extent)
                .fold(0., f64::max);
            if mask.is_clear() {
                outer
            } else {
                radius.max(outer)
            }
        } else {
            radius
        };
        let pitch = (2.25 * radius.max(axis_extent) / 256.).clamp(1e-9, 1e5);
        Grid::new(256, pitch, 550.)
    }

    pub fn mask(
        file: &MaskFile,
        rgba: &[u8],
        target: Target,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let grid = Self::reference_grid(file)?;
        let doc = &file.drawing;
        let plate = file
            .image
            .map(|p| p.sample(rgba, grid, cancel))
            .transpose()?;
        let field = doc.mask.fixed(grid, plate.as_deref(), cancel)?;
        let (kind, samples) = if let Some(pupil) = doc.pupil {
            let mut reference =
                Jones::polarized(Field::generate(grid, |_, _| C::from(1.)), 45., 0.);
            pupil.filter(&mut reference, &field, cancel)?;
            (
                Samples::Jones64,
                reference.samples().map(Pixel::Wave).collect(),
            )
        } else {
            (
                Samples::Scalar64,
                field
                    .samples()
                    .iter()
                    .map(|&z| Pixel::Wave([z, C::default()]))
                    .collect(),
            )
        };
        let header = Header {
            width: 256,
            height: 256,
            pitch_mm: Some(grid.pitch_mm()),
            wavelength_nm: Some(grid.nm()),
            array: None,
            samples: kind,
            origin: Origin::Generated,
            plane: "Reference mask".into(),
            convention: archive::CONVENTION.into(),
            simulation: None,
        };
        Self::new(header, [256; 2], samples, target, cancel)
    }

    fn new(
        header: Header,
        size: [usize; 2],
        samples: Vec<Pixel>,
        target: Target,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let peak = samples.iter().flat_map(|p| p.rgb()).fold(1e-30, f64::max);
        let mut pages = vec![];
        let mut push = |view: View, name, hint| -> Result<(), String> {
            if !view.visible(target, header.samples) {
                return Ok(());
            }
            cancelled(cancel)?;
            let pixels = samples.iter().map(|p| p.color(view, peak)).collect();
            pages.push(Page {
                name,
                hint,
                image: ColorImage::new(size, pixels),
            });
            Ok(())
        };
        push(
            View::Light,
            "Intensity",
            "Linear power shown with sRGB display transfer, scaled to the preview peak.",
        )?;
        push(View::Log, "Log intensity", "Six decades of relative power.")?;
        if header.samples.is_field() {
            let hint = "Phase hue runs from 0 to 2π. Zero amplitude is black.";
            push(
                View::Phase(0),
                if header.samples == Samples::Jones64 {
                    "S phase"
                } else {
                    "Phase"
                },
                hint,
            )?;
            if header.samples == Samples::Jones64 {
                push(View::Phase(1), "P phase", hint)?;
            }
        }
        if matches!(header.samples, Samples::StokesRgb32 | Samples::Jones64) {
            push(
                View::Linear,
                "Orientation",
                "Hue gives linear orientation. Saturation gives DoLP.",
            )?;
            push(
                View::Circular,
                "Circular",
                "Orange is positive V, blue negative. Saturation gives |V|/I.",
            )?;
        }
        Ok(Self {
            header,
            size,
            pages,
            samples,
        })
    }
}
