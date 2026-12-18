//! Passive complex masks. Geometry is stored in physical plane mm,
//! independent of array resolution. Optional strokes replace amplitude or
//! phase locally and can be erased back to the procedural base.
pub mod paint;
pub mod plate;
use crate::{
    C,
    field::{Field, Grid},
    formula::{Expr, parse_field},
};
use paint::Stroke;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Preset {
    #[default]
    Clear,
    LowPass,
    HighPass,
    BandPass,
    BandStop,
    Directional,
    Derivative,
    Laplacian,
    Notch,
    Sharpen,
    DarkField,
    PhaseContrast,
    Vortex,
    PhaseOnly,
    AmplitudeOnly,
    Matched,
    Knife,
    Isolate,
    Formula,
}

impl Preset {
    pub const ALL: [(Self, &'static str); 19] = [
        (Self::Clear, "Clear plane"),
        (Self::LowPass, "Low pass"),
        (Self::HighPass, "High pass"),
        (Self::BandPass, "Band pass"),
        (Self::BandStop, "Band stop"),
        (Self::Directional, "Directional edges"),
        (Self::Derivative, "First derivative"),
        (Self::Laplacian, "Laplacian"),
        (Self::Notch, "Moiré rejection"),
        (Self::Sharpen, "Optical sharpening"),
        (Self::DarkField, "Dark field"),
        (Self::PhaseContrast, "Zernike phase contrast"),
        (Self::Vortex, "Spiral phase"),
        (Self::PhaseOnly, "Phase-only reconstruction"),
        (Self::AmplitudeOnly, "Amplitude-only reconstruction"),
        (Self::Matched, "Matched correlation"),
        (Self::Knife, "Schlieren knife edge"),
        (Self::Isolate, "Isolate peaks"),
        (Self::Formula, "Formula"),
    ];

    pub fn name(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(p, _)| *p == self)
            .map_or("", |(_, label)| label)
    }

    pub fn adaptive(self) -> bool {
        matches!(self, Self::PhaseOnly | Self::AmplitudeOnly | Self::Matched)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mask {
    pub preset: Preset,
    pub center_mm: [f64; 2],
    /// Midpoint of a notch or pass pair. Oblique illumination displaces
    /// the zero order away from the optical axis.
    pub pair_origin_mm: [f64; 2],
    pub radius_mm: f64,
    pub width_mm: f64,
    pub feather_mm: f64,
    pub angle_deg: f64,
    pub phase_deg: f64,
    pub transmission: f64,
    pub charge: i32,
    pub amplitude_expr: String,
    pub phase_expr: String,
    pub strokes: Vec<Stroke>,
    /// A separate downstream plate multiplies the finished drawing. The
    /// original mode lets brush values override an imported base image.
    pub plate_after_paint: bool,
}

impl Default for Mask {
    fn default() -> Self {
        Self {
            preset: Preset::Clear,
            center_mm: [0.; 2],
            pair_origin_mm: [0.; 2],
            radius_mm: 0.32,
            width_mm: 0.14,
            feather_mm: 0.01,
            angle_deg: 0.,
            phase_deg: 90.,
            transmission: 1.,
            charge: 1,
            amplitude_expr: "clamp(1 - r / 0.5, 0, 1)".into(),
            phase_expr: "2 * theta".into(),
            strokes: vec![],
            plate_after_paint: false,
        }
    }
}

pub(crate) fn falloff(sd: f64, width: f64) -> f64 {
    let t = (0.5 - sd / width.max(1e-15)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

struct ExpressionMask(Expr, Expr);
impl ExpressionMask {
    fn sample(&self, x: f64, y: f64, nm: f64) -> Result<C, String> {
        let a = self.0.at(x, y, nm);
        let phase = self.1.at(x, y, nm);
        if !a.is_finite() || !phase.is_finite() {
            return Err(format!("Mask is undefined at ({x:.5}, {y:.5}) mm."));
        }
        Ok(C::from_polar(a.clamp(0., 1.), phase))
    }
}

impl Mask {
    /// True for an empty, fully transmitting base without any image layer.
    /// Unused radius and expression controls do not require a raster.
    pub fn is_clear(&self) -> bool {
        self.preset == Preset::Clear && self.transmission == 1. && self.strokes.is_empty()
    }

    pub fn valid(&self) -> bool {
        self.center_mm
            .iter()
            .chain(&self.pair_origin_mm)
            .all(|v| v.abs() <= 1e5)
            && (1e-7..=1e4).contains(&self.radius_mm)
            && (1e-7..=1e4).contains(&self.width_mm)
            && (0.0..=1e4).contains(&self.feather_mm)
            && self.angle_deg.abs() <= 360.
            && self.phase_deg.abs() <= 3600.
            && (0.0..=1.).contains(&self.transmission)
            && (-40..=40).contains(&self.charge)
            && self.amplitude_expr.len() <= 4096
            && self.phase_expr.len() <= 4096
            && self.strokes.len() <= 128
            && self.strokes.iter().all(Stroke::valid)
            && self.strokes.iter().map(|s| s.points.len()).sum::<usize>() <= 8192
    }

    /// Uses a conjugate spectral pair to remove or retain a real texture.
    pub fn select_peak(&mut self, xy: [f64; 2], radius_mm: f64, reject: bool) {
        self.preset = if reject {
            Preset::Notch
        } else {
            Preset::Isolate
        };
        self.center_mm = xy;
        self.pair_origin_mm = [0.; 2];
        self.radius_mm = radius_mm.clamp(1e-7, 1e4);
    }

    fn passive(&self, [x, y]: [f64; 2], pitch: f64) -> C {
        use Preset::*;
        let [cx, cy] = self.center_mm;
        let (x0, y0) = (x - cx, y - cy);
        let r = x0.hypot(y0);
        let width = self.feather_mm.max(pitch);
        let circle = |a: f64, b: f64, radius: f64| {
            if self.feather_mm == 0. {
                crate::pupil::disk(a, b, radius, pitch)
            } else {
                falloff(a.hypot(b) - radius, width)
            }
        };
        let disk = || circle(x0, y0, self.radius_mm);
        let stop = || {
            let half = 0.5 * self.width_mm;
            if self.feather_mm == 0. {
                circle(x0, y0, self.radius_mm + half) - circle(x0, y0, self.radius_mm - half)
            } else {
                falloff((r - self.radius_mm).abs() - half, width)
            }
        };
        let (sin, cos) = self.angle_deg.to_radians().sin_cos();
        let projection = x0 * cos + y0 * sin;

        match self.preset {
            LowPass => C::from(disk()),
            HighPass | DarkField => C::from(1. - disk()),
            BandPass => C::from(stop()),
            BandStop => C::from(1. - stop()),
            Directional => C::from(
                (1. - disk()) * falloff((y0 * cos - x0 * sin).abs() - 0.5 * self.width_mm, width),
            ),
            Derivative => C::i() * (projection / self.radius_mm).clamp(-1., 1.),
            Laplacian => C::from(-(r / self.radius_mm).powi(2).min(1.)),
            Notch | Isolate => {
                let [ox, oy] = self.pair_origin_mm;
                let other = circle(x + cx - 2. * ox, y + cy - 2. * oy, self.radius_mm);
                let pair = disk().max(other);
                C::from(if self.preset == Notch {
                    1. - pair
                } else {
                    pair
                })
            }
            Sharpen => C::from(1. - 0.72 * disk()),
            PhaseContrast => C::from_polar(1., self.phase_deg.to_radians() * disk()),
            Vortex if r <= 1e-14 && self.charge != 0 => C::default(),
            Vortex => C::from_polar(1., self.charge as f64 * y0.atan2(x0)),
            Knife => C::from(falloff(-projection, width)),
            _ => C::from(1.),
        }
    }

    /// Builds the field transmission. A reference spectrum is used for
    /// correlation. Image mask samples must already be on the physical grid.
    pub fn raster(
        &self,
        spectrum: &Field,
        reference: Option<&Field>,
        image: Option<&[C]>,
        cancel: &AtomicBool,
    ) -> Result<Field, String> {
        let mut mask = spectrum.clone();
        self.render(&mut mask, reference, image, false, cancel)?;
        Ok(mask)
    }

    /// Render an object-independent mask without allocating a dummy spectrum.
    pub fn fixed(
        &self,
        grid: Grid,
        image: Option<&[C]>,
        cancel: &AtomicBool,
    ) -> Result<Field, String> {
        if self.preset.adaptive() {
            return Err("This mask requires a coherent spectrum.".into());
        }
        let mut mask = Field {
            grid,
            data: vec![C::default(); grid.size()],
        };
        self.render(&mut mask, None, image, false, cancel)?;
        Ok(mask)
    }

    /// Propagate a coherent field through the mask in place. The adaptive
    /// presets read the original spectrum before writing each strip.
    pub fn modulate(
        &self,
        spectrum: &mut Field,
        reference: Option<&Field>,
        image: Option<&[C]>,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        self.render(spectrum, reference, image, true, cancel)
    }

    fn render(
        &self,
        field: &mut Field,
        reference: Option<&Field>,
        image: Option<&[C]>,
        multiply: bool,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        if !self.valid() {
            return Err("Invalid mask dimensions or drawing budget exceeded.".into());
        }
        let g = field.grid();
        if image.is_some_and(|v| v.len() != g.size()) || reference.is_some_and(|v| v.grid() != g) {
            return Err("Mask or correlation reference uses a different sampling grid.".into());
        }
        let formula = if self.preset == Preset::Formula {
            Some(ExpressionMask(
                parse_field(&self.amplitude_expr)?,
                parse_field(&self.phase_expr)?,
            ))
        } else {
            None
        };
        let template = reference
            .filter(|_| self.preset == Preset::Matched)
            .map(Field::samples);
        let peak = if self.preset.adaptive() {
            template
                .unwrap_or(field.samples())
                .iter()
                .map(|v| v.norm_sqr())
                .fold(0., f64::max)
                .sqrt()
        } else {
            1.
        };
        let shader = Shader {
            mask: self,
            grid: g,
            formula,
            peak,
            template,
            image: image.filter(|_| !self.plate_after_paint),
            plate: image.filter(|_| self.plate_after_paint),
        };
        let n = g.side();
        let (first, rest) = field.samples_mut().split_at_mut(n);
        let strips = rest
            .chunks_mut(n * 32)
            .enumerate()
            .map(|(i, d)| (i * 32 + 1, d));
        crate::try_tiles(std::iter::once((0, first)).chain(strips), |(row, data)| {
            shader.draw(row, data, multiply, cancel)
        })
    }

    fn adapt(&self, z: C, peak: f64) -> C {
        if peak == 0. || z.norm() < peak * 1e-12 {
            return C::default();
        }
        match self.preset {
            // A passive attenuator cannot amplify weak spectral components.
            // Level down to the threshold and retain the tail below it.
            Preset::PhaseOnly => C::from((peak * 1e-6 / z.norm()).min(1.)),
            Preset::AmplitudeOnly => C::from_polar(1., -z.arg()),
            Preset::Matched => z.conj() / peak,
            _ => C::from(1.),
        }
    }
}

struct Shader<'a> {
    mask: &'a Mask,
    grid: Grid,
    formula: Option<ExpressionMask>,
    peak: f64,
    template: Option<&'a [C]>,
    image: Option<&'a [C]>,
    plate: Option<&'a [C]>,
}

impl Shader<'_> {
    fn sample(&self, i: usize, z: C) -> Result<C, String> {
        let g = self.grid;
        let mask = self.mask;
        let [x, y] = g.xy(i);
        let h = if let Some(eq) = &self.formula {
            eq.sample(x - mask.center_mm[0], y - mask.center_mm[1], g.nm())?
        } else if mask.preset.adaptive() {
            mask.adapt(self.template.map_or(z, |v| v[i]), self.peak)
        } else {
            mask.passive([x, y], g.pitch_mm())
        };
        let result = h * self.image.map_or(C::from(1.), |v| v[i]) * mask.transmission;
        if !result.is_finite() {
            return Err("The mask contains a non-finite transmission.".into());
        }
        Ok(result)
    }

    fn draw(
        &self,
        row: usize,
        data: &mut [C],
        multiply: bool,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let g = self.grid;
        let mut scratch = Vec::new();
        let strip = if multiply && !self.mask.strokes.is_empty() {
            scratch.extend_from_slice(data);
            &mut scratch[..]
        } else {
            &mut data[..]
        };
        let direct = multiply && self.mask.strokes.is_empty();
        for (y, line) in strip.chunks_exact_mut(g.side()).enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".to_owned());
            }
            for (x, z) in line.iter_mut().enumerate() {
                let t = self.sample((row + y) * g.side() + x, *z)?;
                *z = if direct { *z * t } else { t };
            }
        }
        paint::paint(&self.mask.strokes, g, row, strip, cancel)?;
        if let Some(plate) = self.plate {
            for (z, &h) in strip.iter_mut().zip(&plate[row * g.side()..]) {
                *z *= h;
                if !z.is_finite() {
                    return Err("Non-finite transmission through the image plate.".into());
                }
            }
        }
        for (z, t) in data.iter_mut().zip(scratch) {
            *z *= t;
        }
        Ok(())
    }
}
