//! Detector and field diagnostics. Optical data remain linear and complex.
//! The images below are display products, independently tone mapped.
use super::{
    process::{Plane, ResultSet, cancelled},
    *,
};
use egui::{ColorImage, TextureHandle, TextureOptions, ecolor::gamma_u8_from_linear_f32};
use image::Rgba;
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum View {
    Input,
    InputPhase,
    Transparency,
    SheetPhase,
    Selected,
    Remainder,
    Interference,
    Recombined,
    Spectrum,
    Intensity,
    #[default]
    Log,
    Phase,
    Mask,
    PupilAxes,
    MaskPhase,
    Filtered,
    Output,
    OutputPhase,
    Difference,
    SamplingError,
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
    pub fn short(self) -> Option<&'static str> {
        Some(match self {
            Self::Selected => "Selected",
            Self::Remainder => "Rest",
            Self::Interference => "Interference",
            Self::Transparency => "Object |t|",
            Self::SheetPhase => "Object phase",
            Self::Spectrum => "Fourier |E|",
            Self::Intensity => "Fourier I",
            Self::Mask => "Mask |t|",
            Self::MaskPhase => "Mask phase",
            Self::Difference => "Difference",
            Self::SamplingError => "Sampling error",
            Self::Spatial => "Spectrum",
            Self::Polarization => "Orientation",
            Self::Circular => "V/I",
            Self::IntermediatePhase => "Phase",
            Self::SecondPhase => "Phase 2",
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Input => "Input",
            Self::Selected => "Selected alone",
            Self::Remainder => "Rest alone",
            Self::Interference => "Interference · signed",
            Self::Recombined => "Recombined",
            Self::InputPhase => "Input phase",
            Self::Transparency => "Object mask · amplitude",
            Self::SheetPhase => "Object mask · phase",
            Self::Spectrum => "Fourier amplitude",
            Self::Intensity => "Fourier intensity",
            Self::Log => "Fourier · log I",
            Self::Phase => "Fourier phase",
            Self::Mask => "Mask · amplitude",
            Self::PupilAxes => "Pupil axes",
            Self::MaskPhase => "Mask · phase",
            Self::Filtered => "Filtered · log I",
            Self::Output => "Output",
            Self::OutputPhase => "Output phase",
            Self::Difference => "Absolute difference",
            Self::SamplingError => "Sampling error · I",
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
            Self::Mask | Self::MaskPhase | Self::PupilAxes => Plane::Mask,
            Self::Transparency | Self::SheetPhase => Plane::Transparency,
            Self::Filtered => Plane::Filtered,
            Self::Output
            | Self::OutputPhase
            | Self::Difference
            | Self::SamplingError
            | Self::Selected
            | Self::Remainder
            | Self::Interference
            | Self::Recombined => Plane::Output,
            Self::Psf => Plane::Psf,
            Self::Mtf | Self::Ptf => Plane::Otf,
            Self::Intermediate | Self::IntermediatePhase => Plane::Intermediate,
            Self::Second | Self::SecondPhase => Plane::Second,
            Self::Polarization | Self::Circular | Self::DetectorLog => Plane::Output,
            Self::Spatial | Self::SpatialPhase => Plane::Spatial,
            _ => Plane::Spectrum,
        }
    }
    pub fn contribution(self) -> bool {
        matches!(
            self,
            Self::Selected | Self::Remainder | Self::Interference | Self::Recombined
        )
    }

    pub fn object(self) -> bool {
        matches!(self.plane(), Plane::Object | Plane::Transparency)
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
                | Self::SheetPhase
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

#[derive(Clone)]
pub(super) struct Tile {
    pub view: View,
    pub texture: TextureHandle,
    pub pixels: Arc<RgbaImage>,
    pub grid: Grid,
}

#[derive(Default)]
pub(super) struct ColorPlanes {
    input: Vec<[f32; 3]>,
    pub output: Vec<[f32; 3]>,
    pub reference: Vec<[f32; 3]>,
    pub difference: Vec<[f32; 3]>,
    pub stokes: emitter::Detector,
}

/// Resample independent intensity bands at the same physical detector
/// positions. In a chromatic relay different bands can have different pitch.
pub(super) fn resample(samples: &[f64], g: Grid, i: usize, ratio: f64) -> f64 {
    g.interpolate(i, ratio, |k| samples[k])
}

impl ColorPlanes {
    pub fn detector(&mut self, channel: Option<usize>, detected: &[f64], g: Grid, ratio: f64) {
        self.output.resize(g.size(), [0.; 3]);
        for (i, rgb) in self.output.iter_mut().enumerate() {
            let value = resample(detected, g, i, ratio) as f32;
            if let Some(c) = channel {
                rgb[c] = value;
            } else {
                *rgb = [value; 3];
            }
        }
    }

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
        self.detector(channel, detected, output.grid(), ratio);
        self.reference.resize(g.size(), [0.; 3]);
        let gain = 1. / magnification.powi(2);
        let step = output.grid().pitch_mm() * ratio / (g.pitch_mm() * magnification);
        for i in 0..g.size() {
            let point = g.xy(i);
            let at = point.map(|v| (v / g.pitch_mm() * step + n as f64 * 0.5).round() as isize);
            let reference = if (step + 1.).abs() < 1e-10 {
                input.samples()[g.opposite(i)].norm_sqr() * gain
            } else if at.into_iter().all(|v| (0..n as isize).contains(&v)) {
                input.samples()[at[1] as usize * n + at[0] as usize].norm_sqr() * gain
            } else {
                0.
            };
            let mut set = |j: usize| {
                self.input[i][j] = input.samples()[i].norm_sqr() as f32;
                self.reference[i][j] = reference as f32;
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

pub(super) use super::super::visual::phase_color;

pub(super) fn rgb(data: &[[f32; 3]], g: Grid, normalize: bool, exposure: f32) -> RgbaImage {
    expose(data, [g.side() as u32; 2], normalize, exposure)
}

pub(super) fn expose(
    data: &[[f32; 3]],
    [w, h]: [u32; 2],
    normalize: bool,
    exposure: f32,
) -> RgbaImage {
    let max = if normalize {
        data.iter().flatten().copied().fold(1e-12, f32::max)
    } else {
        1.
    };
    let gain = exposure.exp2() / max;
    RgbaImage::from_fn(w, h, |x, y| {
        let [r, g, b] =
            data[(x + y * w) as usize].map(|v| gamma_u8_from_linear_f32((v * gain).max(0.)));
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
            View::Mask | View::Transparency | View::Mtf => z.norm(),
            View::Spectrum => (z.norm_sqr() / max).sqrt(),
            View::Intensity => z.norm_sqr() / max,
            View::Psf => super::super::visual::log_intensity(z.re / max.sqrt(), log_scale),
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
    let views: &[View] = if result.vector {
        &[
            Input,
            Intermediate,
            Output,
            IntermediatePhase,
            Spatial,
            DetectorLog,
            InputPhase,
            Second,
            SecondPhase,
            SpatialPhase,
            OutputPhase,
            Polarization,
            Circular,
        ]
    } else {
        &[
            Input,
            Log,
            Output,
            Mask,
            PupilAxes,
            MaskPhase,
            Difference,
            SamplingError,
            Spectrum,
            Intensity,
            Phase,
            Filtered,
            InputPhase,
            OutputPhase,
            Psf,
            Mtf,
            Ptf,
            Transparency,
            SheetPhase,
            Polarization,
            Circular,
        ]
    };
    for &view in views {
        cancelled(cancel)?;
        if view.phase() && !result.has_phase(view) {
            continue;
        }
        let stokes = matches!(view, Polarization | Circular);
        if stokes && !result.vector && result.output_light.is_none() {
            continue;
        }
        let Some(data) = result.plane(view.plane()) else {
            continue;
        };
        let field = data.field();
        let g = field.grid();
        let pixels = match view {
            PupilAxes => {
                let Some(pupil) = result.patterned else {
                    continue;
                };
                let axis = pupil.axes(field);
                RgbaImage::from_fn(g.side() as u32, g.side() as u32, |x, y| {
                    vector::polarization(axis(y as usize * g.side() + x as usize), false, 1.)
                })
            }
            SamplingError => {
                let Some(error) = &result.uncertainty else {
                    continue;
                };
                error.image(g)
            }
            Output => rgb(&colors.output, g, s.normalize, s.exposure),
            _ if result.vector || stokes => vector::pixels(result, data, view, s),
            Input => rgb(&colors.input, g, false, 0.),
            Difference => rgb(&colors.difference, g, false, s.exposure),
            _ if matches!(data.as_ref(), process::Data::Jones(_)) => {
                vector::pixels(result, data, view, s)
            }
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
    pub compare_error: bool,
    pub sample: Option<(View, [f64; 2])>,
    pub profile: profile::Controls,
}

impl Display {
    /// Pin the probe to physical coordinates. A draft and a final render can
    /// have different pitches, different spans or both in a Fourier plane.
    pub fn probe(&self, view: View, grid: Grid) -> Option<usize> {
        let (anchor, at) = self.sample?;
        if anchor.plane() != view.plane()
            && !(anchor.fourier() && view.fourier())
            && !(anchor.object() && view.object())
        {
            return None;
        }
        if at.iter().any(|v| v.abs() > grid.span_mm() * 0.5) {
            return None;
        }
        Some(nearest(grid, at))
    }
}

pub(super) fn nearest(g: Grid, xy: [f64; 2]) -> usize {
    let n = g.side();
    let [x, y] = xy.map(|v| {
        (v / g.pitch_mm() + n as f64 * 0.5)
            .round()
            .clamp(0., n as f64 - 1.) as usize
    });
    x + n * y
}
