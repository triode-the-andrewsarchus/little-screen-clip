//! Passive, bounded optical sampling shared by thumbnail renderers and Files.
use super::{Header, MaskFile, Media, Origin, Samples};
use crate::{
    C,
    field::{
        Field, Grid,
        jones::{Jones, stokes},
    },
    polarimetry::capture::Encoding,
    relay::polarized::Orientation,
};
use ecolor::{Color32, Hsva};
use std::{
    io::{Read, Seek, SeekFrom},
    sync::atomic::{AtomicBool, Ordering},
};

/// One exact complex-field or calibrated light sample.
#[derive(Clone, Copy)]
pub enum Pixel {
    Wave([C; 2]),
    Photo([[f32; 3]; 4]),
}

impl Pixel {
    /// Validates and reads a stored sample using its optical archive header.
    ///
    /// # Errors
    /// Rejects invalid samples and unrepresentable field intensities.
    pub fn read(h: &Header, raw: &[u8]) -> Result<Self, String> {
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

    /// Returns I, Q, U and V for one RGB channel or the luminance mix.
    pub fn state(self, band: Option<usize>) -> [f64; 4] {
        match self {
            Self::Wave(e) => stokes(e),
            Self::Photo(rgb) => rgb.map(|p| {
                let [r, g, b] = p.map(f64::from);
                band.and_then(|c| p.get(c))
                    .map_or(0.2126 * r + 0.7152 * g + 0.0722 * b, |c| f64::from(*c))
            }),
        }
    }

    /// Returns linear RGB power, using equal channels for a complex field.
    pub fn rgb(self) -> [f64; 3] {
        match self {
            Self::Wave(e) => [stokes(e)[0]; 3],
            Self::Photo(values) => values[0].map(f64::from),
        }
    }
}

/// Maps a display coordinate to its nearest source sample at pixel center.
pub fn source(i: usize, shown: usize, original: u32) -> usize {
    if !(1..=768).contains(&shown) || !(1..=65_536).contains(&original) {
        return 0;
    }
    let i = i.min(shown - 1) as u64;
    (((2 * i + 1) * u64::from(original)) / (2 * shown as u64)) as usize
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
pub struct SampleGrid {
    pub original: [u32; 2],
    pub shown: [usize; 2],
    pub stride: usize,
    pub offset: u64,
}
impl SampleGrid {
    /// Reads the required rows from the retained optical input.
    ///
    /// # Errors
    /// Rejects invalid grids, offsets, truncated or cancelled inputs or failed sample decoding.
    pub fn read<T>(
        &self,
        input: &mut (impl Read + Seek),
        cancel: &AtomicBool,
        decode: impl Fn(&[u8]) -> Result<T, String>,
    ) -> Result<Vec<T>, String> {
        let [w, h] = self.shown;
        if !(1..=768).contains(&w)
            || !(1..=768).contains(&h)
            || self.original.iter().any(|&n| !(1..=65_536).contains(&n))
            || !(1..=48).contains(&self.stride)
        {
            return Err("Invalid optical preview sampling grid.".into());
        }
        let mut samples = Vec::with_capacity(w * h);
        let mut line = vec![0; self.original[0] as usize * self.stride];
        for y in 0..h {
            cancelled(cancel)?;
            let row = source(y, h, self.original[1]);
            let position = self
                .offset
                .checked_add(row as u64 * line.len() as u64)
                .ok_or("Invalid optical sample offset.")?;
            input
                .seek(SeekFrom::Start(position))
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

/// Converts one analyzer sample to display sRGB using its stored transfer curve.
///
/// # Errors
/// Rejects incorrect sample lengths and nonfinite float channels.
pub fn exposure_rgb(encoding: Encoding, linear: bool, raw: &[u8]) -> Result<[u8; 3], String> {
    if raw.len() != encoding.stride() {
        return Err("Invalid analyzer sample stride.".into());
    }
    let rgb = std::array::from_fn(|i| match encoding {
        Encoding::Rgb8 => f32::from(raw[i]) / 255.,
        Encoding::Rgb16 => f32::from(u16::from_le_bytes([raw[i * 2], raw[i * 2 + 1]])) / 65535.,
        Encoding::Rgb32F => f32::from_le_bytes(raw.as_chunks::<4>().0[i]),
    });
    if !rgb.iter().all(|v| v.is_finite()) {
        return Err("Non-finite analyzer sample.".into());
    }
    Ok(if linear || encoding == Encoding::Rgb32F {
        rgb.map(ecolor::gamma_u8_from_linear_f32)
    } else {
        rgb.map(|v| (v * 255.).round() as u8)
    })
}

/// Decodes one bounded frame, using the center view of a light field.
///
/// # Errors
/// Rejects invalid headers, a mismatched file type or unreadable samples.
pub fn field(
    input: &mut (impl Read + Seek),
    length: u64,
    media: Media,
    edge: usize,
    cancel: &AtomicBool,
) -> Result<(Header, [usize; 2], Vec<Pixel>), String> {
    let mut prefix = vec![0; length.min(super::MAX_PREFIX as u64) as usize];
    input.read_exact(&mut prefix).map_err(|e| e.to_string())?;
    let (header, offset) = super::prefix(&prefix, length)?;
    if media != header.media() {
        return Err("Optical file extension and pixel type disagree.".into());
    }
    let offset = if let Some(a) = header.array {
        let [cols, rows] = a.count;
        offset + header.frame_bytes()? * ((rows / 2) * cols + cols / 2)
    } else {
        offset
    };
    let side = header.width.max(header.height) as usize;
    let grid = SampleGrid {
        original: [header.width, header.height],
        shown: [header.width, header.height]
            .map(|v| (v as usize * edge.clamp(1, 768).min(side)).div_ceil(side)),
        stride: header.samples.stride(),
        offset: offset as u64,
    };
    let samples = grid.read(input, cancel, |bytes| Pixel::read(&header, bytes))?;
    Ok((header, grid.shown, samples))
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

/// Renders a fixed mask at 550 nm under reference illumination.
///
/// # Errors
/// Rejects invalid masks and masks requiring a measured input spectrum.
pub fn reference_mask(
    file: &MaskFile,
    rgba: &[u8],
    cancel: &AtomicBool,
) -> Result<(Header, Vec<Pixel>), String> {
    let grid = reference_grid(file)?;
    let doc = &file.drawing;
    let plate = file
        .image
        .map(|p| p.sample(rgba, grid, cancel))
        .transpose()?;
    let field = doc.mask.fixed(grid, plate.as_deref(), cancel)?;
    let (kind, samples) = if let Some(pupil) = doc.pupil {
        let mut reference = Jones::polarized(Field::generate(grid, |_, _| C::from(1.)), 45., 0.);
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
        convention: super::CONVENTION.into(),
        simulation: None,
    };
    Ok((header, samples))
}

/// Maps one exact sample to its display color relative to the raster's peak power.
pub fn color(pixel: Pixel, view: Plane, peak: f64) -> [u8; 3] {
    let peak = peak.max(1e-30);
    let [i, q, u, v] = pixel.state(None);
    let level = (i / peak).clamp(0., 1.).sqrt();
    let color: Color32 = match view {
        Plane::Light => {
            let [r, g, b] = pixel
                .rgb()
                .map(|x| ecolor::gamma_u8_from_linear_f32((x / peak) as f32));
            Color32::from_rgb(r, g, b)
        }
        Plane::Log => {
            Color32::from_gray(((1. + 1e6 * i / peak).ln() / 1_000_001_f64.ln() * 255.) as u8)
        }
        Plane::Phase(axis) => {
            let Pixel::Wave(field) = pixel else {
                return [0; 3];
            };
            let Some(z) = field.get(axis) else {
                return [0; 3];
            };
            let hue = (z.arg() / std::f64::consts::TAU).rem_euclid(1.);
            Hsva::new(hue as f32, 0.85, (z.norm() / peak.sqrt()).sqrt() as f32, 1.).into()
        }
        Plane::Linear => {
            let hue = (u.atan2(q) / std::f64::consts::TAU).rem_euclid(1.);
            Hsva::new(
                hue as f32,
                (q.hypot(u) / i.max(1e-30)).min(1.) as f32,
                level as f32,
                1.,
            )
            .into()
        }
        Plane::Circular => Hsva::new(
            if v < 0. { 0.58 } else { 0.04 },
            (v.abs() / i.max(1e-30)).min(1.) as f32,
            level as f32,
            1.,
        )
        .into(),
    };
    [color.r(), color.g(), color.b()]
}

/// Available optical display planes.
#[derive(Clone, Copy, PartialEq)]
pub enum Plane {
    Light,
    Log,
    Phase(usize),
    Linear,
    Circular,
}
