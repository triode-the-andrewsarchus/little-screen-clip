//! Detector and field diagnostics. Optical data remain linear and complex.
//! The images below are display products, independently tone mapped.
use super::{
    process::{Plane, ResultSet, cancelled},
    *,
};
use egui::{
    Color32, ColorImage, TextureHandle, TextureOptions,
    ecolor::{Hsva, gamma_u8_from_linear_f32},
};
use image::Rgba;
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum View {
    Input,
    InputPhase,
    Spectrum,
    Intensity,
    #[default]
    Log,
    Phase,
    Mask,
    MaskPhase,
    Filtered,
    Output,
    OutputPhase,
    Difference,
    Psf,
    Mtf,
    Ptf,
    Intermediate,
    IntermediatePhase,
    Second,
    SecondPhase,
    DetectorLog,
    Polarization,
    Circular,
    Spatial,
    SpatialPhase,
}

impl View {
    pub fn name(self) -> &'static str {
        match self {
            Self::Input => "Input",
            Self::InputPhase => "Input phase",
            Self::Spectrum => "Fourier amplitude",
            Self::Intensity => "Fourier intensity",
            Self::Log => "Fourier · log I",
            Self::Phase => "Fourier phase",
            Self::Mask => "Mask · amplitude",
            Self::MaskPhase => "Mask · phase",
            Self::Filtered => "Filtered · log I",
            Self::Output => "Output",
            Self::OutputPhase => "Output phase",
            Self::Difference => "Absolute difference",
            Self::Psf => "PSF · log I",
            Self::Mtf => "MTF",
            Self::Ptf => "Transfer phase",
            Self::Intermediate => "Intermediate",
            Self::IntermediatePhase => "Intermediate phase",
            Self::Second => "Second field",
            Self::SecondPhase => "Second phase",
            Self::DetectorLog => "Detector · log I",
            Self::Polarization => "Linear orientation",
            Self::Circular => "Circular · V/I",
            Self::Spatial => "Spatial frequencies",
            Self::SpatialPhase => "Spectrum phase",
        }
    }
    pub fn plane(self) -> Plane {
        match self {
            Self::Input | Self::InputPhase => Plane::Object,
            Self::Mask | Self::MaskPhase => Plane::Mask,
            Self::Filtered => Plane::Filtered,
            Self::Output | Self::OutputPhase | Self::Difference => Plane::Output,
            Self::Psf => Plane::Psf,
            Self::Mtf | Self::Ptf => Plane::Otf,
            Self::Intermediate | Self::IntermediatePhase => Plane::Intermediate,
            Self::Second | Self::SecondPhase => Plane::Second,
            Self::Polarization | Self::Circular | Self::DetectorLog => Plane::Output,
            Self::Spatial | Self::SpatialPhase => Plane::Spatial,
            _ => Plane::Spectrum,
        }
    }
    pub fn fourier(self) -> bool {
        matches!(
            self.plane(),
            Plane::Mask | Plane::Spectrum | Plane::Filtered
        )
    }
    pub fn phase(self) -> bool {
        matches!(
            self,
            Self::InputPhase
                | Self::Phase
                | Self::MaskPhase
                | Self::OutputPhase
                | Self::Ptf
                | Self::SecondPhase
                | Self::IntermediatePhase
                | Self::SpatialPhase
        )
    }
}

pub(super) struct Tile {
    pub view: View,
    pub texture: TextureHandle,
    pub pixels: Arc<RgbaImage>,
    pub grid: Grid,
}

#[derive(Default)]
pub(super) struct ColorPlanes {
    input: Vec<[f32; 3]>,
    output: Vec<[f32; 3]>,
    difference: Vec<[f32; 3]>,
}

/// Resample independent intensity bands at the same physical detector
/// positions. In a chromatic relay different bands can have different pitch.
pub(super) fn resample(samples: &[f64], g: Grid, i: usize, ratio: f64) -> f64 {
    if (ratio - 1.).abs() < 1e-12 {
        return samples[i];
    }
    let n = g.side();
    let [x, y] = g.xy(i).map(|x| x * ratio / g.pitch_mm() + n as f64 * 0.5);
    if x < 0. || y < 0. || x > n as f64 - 1. || y > n as f64 - 1. {
        return 0.;
    }
    let (a, b) = (x as usize, y as usize);
    let row = |j: usize| {
        let left = samples[j * n + a];
        let right = samples[j * n + (a + 1).min(n - 1)];
        left + x.fract() * (right - left)
    };
    let low = row(b);
    low + y.fract() * (row((b + 1).min(n - 1)) - low)
}

impl ColorPlanes {
    pub fn add(
        &mut self,
        channel: Option<usize>,
        input: &Field,
        output: &Field,
        detected: &[f64],
        magnification: f64,
        ratio: f64,
    ) {
        let g = input.grid();
        let n = g.side();
        self.input.resize(g.size(), [0.; 3]);
        self.output.resize(g.size(), [0.; 3]);
        self.difference.resize(g.size(), [0.; 3]);
        let gain = 1. / magnification.powi(2);
        let step = output.grid().pitch_mm() * ratio / (g.pitch_mm() * magnification);
        for i in 0..g.size() {
            let sample = resample(detected, output.grid(), i, ratio);
            let point = g.xy(i);
            let at = point.map(|v| (v / g.pitch_mm() * step + n as f64 * 0.5).round() as isize);
            let reference = if (step + 1.).abs() < 1e-10 {
                input.samples()[g.opposite(i)].norm_sqr() * gain
            } else if at.into_iter().all(|v| (0..n as isize).contains(&v)) {
                input.samples()[at[1] as usize * n + at[0] as usize].norm_sqr() * gain
            } else {
                0.
            };
            let mut set = |j| {
                self.input[i][j] = input.samples()[i].norm_sqr() as f32;
                self.output[i][j] = sample as f32;
                self.difference[i][j] = (sample - reference).abs() as f32;
            };
            if let Some(j) = channel {
                set(j);
            } else {
                for j in 0..3 {
                    set(j);
                }
            }
        }
    }
}

pub(super) fn phase_color(z: C, limit: f64) -> [u8; 4] {
    if z.norm_sqr() <= limit {
        return [13, 15, 21, 255];
    }
    let hue = (z.arg() / std::f64::consts::TAU).rem_euclid(1.);
    Color32::from(Hsva::new(hue as f32, 0.82, 1., 1.)).to_array()
}

pub(super) fn rgb(data: &[[f32; 3]], g: Grid, normalize: bool, exposure: f32) -> RgbaImage {
    let max = if normalize {
        data.iter().flatten().copied().fold(1e-12, f32::max)
    } else {
        1.
    };
    let gain = exposure.exp2() / max;
    let n = g.side() as u32;
    RgbaImage::from_fn(n, n, |x, y| {
        let [r, g, b] =
            data[(x + y * n) as usize].map(|v| gamma_u8_from_linear_f32((v * gain).max(0.)));
        Rgba([r, g, b, 255])
    })
}

pub(super) fn mono(field: &Field, view: View, log_span: f64) -> RgbaImage {
    let n = field.grid().side() as u32;
    let max = field
        .samples()
        .iter()
        .map(|v| v.norm_sqr())
        .fold(1e-40, f64::max);
    let log_scale = 10f64.powf(log_span);
    RgbaImage::from_fn(n, n, |x, y| {
        let z = field.samples()[(y * n + x) as usize];
        if view.phase() {
            return Rgba(phase_color(z, max * 1e-16));
        }
        let v = match view {
            View::Mask | View::Mtf => z.norm(),
            View::Spectrum => (z.norm_sqr() / max).sqrt(),
            View::Intensity => z.norm_sqr() / max,
            View::Psf => (z.re.max(0.) / max.sqrt() * log_scale).ln_1p() / log_scale.ln_1p(),
            _ => (z.norm_sqr() / max * log_scale).ln_1p() / log_scale.ln_1p(),
        };
        let v = (255. * v.clamp(0., 1.)).round() as u8;
        Rgba([v, v, v, 255])
    })
}

impl Tile {
    pub fn new(ctx: &egui::Context, view: View, grid: Grid, pixels: RgbaImage) -> Self {
        let size = [pixels.width() as usize, pixels.height() as usize];
        let texture = ctx.load_texture(
            view.name(),
            ColorImage::from_rgba_unmultiplied(size, &pixels),
            TextureOptions::LINEAR,
        );
        Self {
            view,
            texture,
            grid,
            pixels: Arc::new(pixels),
        }
    }
}

pub(super) fn textures(
    ctx: &egui::Context,
    result: &ResultSet,
    colors: &ColorPlanes,
    s: &Settings,
    cancel: &AtomicBool,
) -> Result<Vec<Tile>, String> {
    use View::*;
    let mut tiles = vec![];
    for view in [
        Input,
        Log,
        Output,
        Mask,
        MaskPhase,
        Difference,
        Spectrum,
        Intensity,
        Phase,
        Filtered,
        InputPhase,
        OutputPhase,
        Psf,
        Mtf,
        Ptf,
    ] {
        cancelled(cancel)?;
        if view == OutputPhase && s.coherence() < 1. {
            continue;
        }
        let Some(data) = result.plane(view.plane()) else {
            continue;
        };
        let field = data.field();
        let g = field.grid();
        let pixels = match view {
            Input => rgb(&colors.input, g, false, 0.),
            Output => rgb(&colors.output, g, s.normalize, s.exposure),
            Difference => rgb(&colors.difference, g, false, s.exposure),
            _ => mono(field, view, s.log_span),
        };
        tiles.push(Tile::new(ctx, view, g, pixels));
    }
    Ok(tiles)
}

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) enum Layout {
    #[default]
    Compare,
    All,
    Detail,
}

#[derive(Default)]
pub(super) struct Display {
    pub layout: Layout,
    pub focus: View,
    pub spectrum: View,
    pub frequency: crate::tools::image_view::Viewport,
    pub object: crate::tools::image_view::Viewport,
    pub other: crate::tools::image_view::Viewport,
    pub show_padding: bool,
    pub sample: Option<(View, usize)>,
    pub unwrap: bool,
}
