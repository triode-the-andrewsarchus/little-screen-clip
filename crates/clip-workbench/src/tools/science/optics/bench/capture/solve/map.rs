use super::{Color, Quality, Registration, luma};
use clip_optics::archive::{self, CONVENTION, Header, Origin, Samples};
use egui::ecolor::{gamma_from_linear, gamma_u8_from_linear_f32, linear_from_gamma};
use image::RgbaImage;
use std::{
    borrow::Cow,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Pixel {
    pub i: Color,
    pub q: Color,
    pub u: Color,
    pub v: Color,
    pub confidence: f32,
}
impl Pixel {
    pub fn analyze(&self, angle: f32) -> Color {
        let (s, c) = (2. * angle).to_radians().sin_cos();
        std::array::from_fn(|k| 0.5 * (self.i[k] + self.q[k] * c + self.u[k] * s))
    }
    pub fn strength_angle(&self) -> (f32, f32) {
        let (q, u) = (luma(self.q), luma(self.u));
        (
            (q.hypot(u) / luma(self.i).max(1e-8)).min(1.),
            (0.5 * u.atan2(q).to_degrees()).rem_euclid(180.),
        )
    }
    pub fn state(&self, channel: Option<usize>) -> [f64; 4] {
        [self.i, self.q, self.u, self.v]
            .map(|v| f64::from(channel.map_or_else(|| luma(v), |c| v[c])))
    }
    pub fn degree(&self) -> f32 {
        let [i, q, u, v] = self.state(None);
        (q.hypot(u).hypot(v) / i.max(1e-10)).min(1.) as f32
    }
    fn error(&self, reference: Pixel) -> Color {
        std::array::from_fn(|c| {
            let a = self.state(Some(c));
            let b = reference.state(Some(c));
            a.iter()
                .zip(b)
                .map(|(x, y)| (x - y).powi(2))
                .sum::<f64>()
                .sqrt() as f32
        })
    }
    fn display(
        &self,
        view: View,
        angle: f32,
        quality: Option<&Quality>,
        reference: Option<Pixel>,
    ) -> [u8; 3] {
        use View::*;
        let rgb = match view {
            Total | Motion => self.i,
            Analyzer => self.analyze(angle),
            Incident => reference.map_or([0.; 3], |p| p.analyze(angle)),
            StateError => reference.map_or([0.; 3], |p| self.error(p).map(|d| (10. * d).min(1.))),
            Strength => [self.strength_angle().0; 3],
            Degree => [self.degree(); 3],
            Circular => {
                let v = (luma(self.v) / luma(self.i).max(1e-9)).clamp(-1., 1.);
                [v.max(0.), 0.08 * v.abs(), (-v).max(0.)]
            }
            Angle => {
                let (s, a) = self.strength_angle();
                let [r, g, b, _] =
                    egui::Color32::from(egui::ecolor::Hsva::new(a / 180., 1., s, 1.)).to_array();
                return [r, g, b];
            }
            Minimum | Maximum => {
                let a = self.strength_angle().1 + if view == Minimum { 90. } else { 0. };
                self.analyze(a)
            }
            Confidence => [1. - self.confidence, self.confidence * 0.8, 0.08],
            ChannelConfidence => return quality.map_or([0; 3], |q| q.confidence),
            Consistency => {
                return quality.map_or([0; 3], |q| {
                    std::array::from_fn(|i| {
                        if q.exact & (1 << i) == 0 {
                            q.consistency[i]
                        } else {
                            128
                        }
                    })
                });
            }
            Recovery => {
                return quality.map_or([0; 3], |q| {
                    std::array::from_fn(|i| if q.recovered & (1 << i) != 0 { 255 } else { 0 })
                });
            }
            Residual => quality.map_or([0.; 3], |q| q.residual.map(|e| (e * 12.).min(1.))),
            Problems => {
                return quality.map_or([0; 3], |q| {
                    let flag = |v: bool| if v { 255 } else { 0 };
                    [
                        flag(q.clipped != 0),
                        flag(q.nonphysical != 0 || q.consistency.iter().any(|v| *v < 155)),
                        flag(q.dark != 0),
                    ]
                });
            }
        };
        rgb.map(gamma_u8_from_linear_f32)
    }

    /// A photographic negative inverts the displayed sRGB value while
    /// preserving normalized Stokes components wherever the input has light.
    pub(in super::super::super) fn negative(mut self) -> Self {
        for c in 0..3 {
            let old = self.i[c];
            let new = if old >= 1. {
                0.
            } else {
                linear_from_gamma(1. - gamma_from_linear(old.max(0.)))
            };
            let scale = if old > 1e-8 { new / old } else { 0. };
            self.i[c] = new;
            self.q[c] *= scale;
            self.u[c] *= scale;
            self.v[c] *= scale;
        }
        self
    }

    fn add(&mut self, v: &Self, weight: f32) {
        for (a, b) in [&mut self.i, &mut self.q, &mut self.u, &mut self.v]
            .into_iter()
            .zip([v.i, v.q, v.u, v.v])
        {
            for k in 0..3 {
                a[k] += b[k] * weight;
            }
        }
        self.confidence += v.confidence * weight;
    }
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum View {
    Total,
    #[default]
    Analyzer,
    Strength,
    Angle,
    Degree,
    Circular,
    Minimum,
    Maximum,
    Confidence,
    ChannelConfidence,
    Incident,
    StateError,
    Consistency,
    Recovery,
    Residual,
    Problems,
    Motion,
}

impl View {
    pub fn uses_angle(self) -> bool {
        matches!(self, Self::Analyzer | Self::Incident)
    }
    pub fn diagnostic(self) -> bool {
        matches!(
            self,
            Self::Confidence
                | Self::ChannelConfidence
                | Self::Incident
                | Self::StateError
                | Self::Consistency
                | Self::Recovery
                | Self::Residual
                | Self::Problems
                | Self::Motion
        )
    }

    pub fn available(self, map: Option<&Map>) -> bool {
        if !self.diagnostic() {
            return true;
        }
        let Some(m) = map.filter(|m| !m.quality.is_empty()) else {
            return false;
        };
        match self {
            Self::Incident | Self::StateError => m.reference.is_some(),
            Self::Recovery => m
                .registration
                .as_ref()
                .is_some_and(|r| r.calibration.recovery_enabled()),
            Self::Motion => m
                .registration
                .as_ref()
                .is_some_and(|r| r.comparison.is_some()),
            Self::Consistency | Self::Residual => m.redundancy > 0,
            _ => true,
        }
    }
}

const LINEAR: &str = "Virtual capture · I, Q, U · V assumed zero";
const FULL: &str = "Virtual capture · I, Q, U, V";

pub struct Map {
    pub pixels: Vec<Pixel>,
    pub size: [u32; 2],
    pub quality: Vec<Quality>,
    pub registration: Option<Registration>,
    pub condition: f64,
    pub redundancy: usize,
    pub origin: Origin,
    pub pitch_mm: Option<f64>,
    pub simulation: Option<archive::Simulation>,
    pub(super) virtual_plane: Option<&'static str>,
    pub(super) reference: Option<std::sync::Arc<[Pixel]>>,
}
impl Map {
    pub fn new(size: [u32; 2], pixels: Vec<Pixel>, origin: Origin) -> Self {
        Self {
            pixels,
            size,
            origin,
            quality: vec![],
            registration: None,
            condition: 0.,
            redundancy: 0,
            pitch_mm: None,
            simulation: None,
            virtual_plane: None,
            reference: None,
        }
    }
    pub(in super::super) fn mark_virtual(
        &mut self,
        full: bool,
        reference: Option<std::sync::Arc<[Pixel]>>,
    ) {
        self.origin = Origin::Generated;
        self.virtual_plane = Some(if full { FULL } else { LINEAR });
        self.reference = reference;
    }

    pub(in super::super) fn incident(&self, index: usize) -> Option<Pixel> {
        let reference = self.reference.as_deref()?;
        let reg = self.registration.as_ref()?;
        let w = self.size[0] as usize;
        let x = index % w + reg.start[0] as usize;
        let y = index / w + reg.start[1] as usize;
        reference.get(x + y * reg.working[0] as usize).copied()
    }

    pub fn span_mm(&self) -> Option<f64> {
        let span = self.pitch_mm? * f64::from(self.size[0].max(self.size[1]));
        (0.001..=1000.).contains(&span).then_some(span)
    }

    pub fn source_name(&self) -> &'static str {
        match self.origin {
            Origin::MeasuredFull => "Measured I, Q, U, V",
            Origin::MeasuredLinear => "Measured I, Q, U · V assumed zero",
            Origin::Painted => "Painted polarization",
            Origin::Estimated => "Estimated polarization",
            Origin::Generated if self.simulation.is_some() => "Simulated detector I, Q, U, V",
            Origin::Generated => self.virtual_plane.unwrap_or("Synthetic light"),
        }
    }
    pub fn image(&self, view: View, angle: f32) -> RgbaImage {
        self.tile(view, angle, [0, 0], self.size)
    }

    pub fn tile(&self, view: View, angle: f32, [x0, y0]: [u32; 2], [w, h]: [u32; 2]) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| {
            let k = (x + x0 + (y + y0) * self.size[0]) as usize;
            let [r, g, b] = if view == View::Motion
                && let Some(reg) = &self.registration
            {
                let level = gamma_u8_from_linear_f32(luma(self.pixels[k].i));
                reg.motion_color([x + x0, y + y0], level)
            } else {
                self.pixels[k].display(view, angle, self.quality.get(k), self.incident(k))
            };
            image::Rgba([r, g, b, 255])
        })
    }

    /// Area average the signed components. Apply nonlinear transformations
    /// to individual samples, never to a pixel's spatial average.
    fn sample(&self, [w, h]: [u32; 2], k: usize, negative: bool) -> Pixel {
        let at = |i: usize| {
            let pixel = self.pixels[i];
            if negative { pixel.negative() } else { pixel }
        };
        if [w, h] == self.size {
            return at(k);
        }
        let mut p = Pixel::default();
        super::super::super::sampling::footprint(
            [k as u32 % w, k as u32 / w],
            self.size,
            [w, h],
            |u, v, weight| p.add(&at((v * self.size[0] + u) as usize), weight as f32),
        );
        p
    }

    pub fn reduced(&self, w: u32, h: u32) -> Vec<Pixel> {
        (0..(w * h) as usize)
            .map(|k| self.sample([w, h], k, false))
            .collect()
    }

    /// Borrow calibrated native planes directly for large photo renders.
    pub fn camera_samples(
        &self,
        size: [u32; 2],
        negative: bool,
        cancel: &AtomicBool,
    ) -> Option<Cow<'_, [Pixel]>> {
        if size == self.size && !negative {
            return Some(Cow::Borrowed(&self.pixels));
        }
        let [w, h] = size;
        let mut result = vec![Pixel::default(); (w * h) as usize];
        let stride = w as usize * 8;
        clip_optics::try_tiles(result.chunks_mut(stride).enumerate(), |(j, strip)| {
            if cancel.load(Ordering::Relaxed) {
                return Err(());
            }
            for (k, pixel) in strip.iter_mut().enumerate() {
                *pixel = self.sample(size, j * stride + k, negative);
            }
            Ok(())
        })
        .ok()?;
        Some(Cow::Owned(result))
    }

    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let [width, height] = self.size;
        let header = Header {
            width,
            height,
            pitch_mm: self.pitch_mm,
            wavelength_nm: self
                .simulation
                .filter(|s| !s.rgb)
                .map(|s| s.wavelengths_nm[0]),
            simulation: self.simulation,
            array: None,
            samples: Samples::StokesRgb32,
            origin: self.origin,
            plane: if let Some(label) = self.virtual_plane {
                label
            } else if self.simulation.is_some() {
                "simulated detector"
            } else {
                "photographic source"
            }
            .into(),
            convention: CONVENTION.into(),
        };
        let mut bytes = header.begin()?;
        if self.pixels.len() != width as usize * height as usize {
            return Err("Missing pixels in Stokes map.".into());
        }
        for p in &self.pixels {
            for component in [p.i, p.q, p.u, p.v].into_iter().flatten() {
                if !component.is_finite() {
                    return Err("Cannot export non-finite Stokes samples.".into());
                }
                bytes.extend_from_slice(&component.to_le_bytes());
            }
        }
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let (header, payload) = archive::unpack(bytes)?;
        if header.media() != archive::Media::Stokes {
            return Err("Select a floating-point RGB Stokes map.".into());
        }
        super::super::raster::check_dimensions((header.width, header.height))?;
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact(header.width as usize * header.height as usize)
            .map_err(|e| e.to_string())?;
        for raw in payload.as_chunks::<48>().0 {
            let [i, q, u, v] = header.stokes_at(raw)?;
            pixels.push(Pixel {
                i,
                q,
                u,
                v,
                confidence: 0.,
            });
        }
        let mut map = Self::new([header.width, header.height], pixels, header.origin);
        map.pitch_mm = header.pitch_mm;
        map.simulation = header.simulation;
        if header.origin == Origin::Generated
            && header.simulation.is_none()
            && matches!(header.plane.as_str(), LINEAR | FULL)
        {
            if header.plane == LINEAR && map.pixels.iter().any(|p| p.v != [0.; 3]) {
                return Err("A virtual linear fit must have V set to zero.".into());
            }
            map.mark_virtual(header.plane == FULL, None);
        }
        Ok(map)
    }
}
