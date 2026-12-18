use super::{Color, Quality, Registration, luma};
use clip_optics::archive::{self, CONVENTION, Header, Origin, Samples};
use egui::ecolor::gamma_u8_from_linear_f32;
use image::RgbaImage;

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
    fn display(&self, view: View, angle: f32, quality: Option<&Quality>) -> [u8; 3] {
        use View::*;
        let rgb = match view {
            Total => self.i,
            Analyzer => self.analyze(angle),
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
            Consistency => return quality.map_or([0; 3], |q| q.consistency),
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
    Consistency,
    Residual,
    Problems,
}

impl View {
    pub fn diagnostic(self) -> bool {
        matches!(
            self,
            Self::Confidence
                | Self::ChannelConfidence
                | Self::Consistency
                | Self::Residual
                | Self::Problems
        )
    }
}

pub struct Map {
    pub pixels: Vec<Pixel>,
    pub size: [u32; 2],
    pub quality: Vec<Quality>,
    pub registration: Option<Registration>,
    pub condition: f64,
    pub redundancy: usize,
    pub origin: Origin,
    pub pitch_mm: Option<f64>,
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
        }
    }
    pub fn source_name(&self) -> &'static str {
        match self.origin {
            Origin::MeasuredFull => "Measured I, Q, U, V",
            Origin::MeasuredLinear => "Measured I, Q, U · V assumed zero",
            Origin::Painted => "Painted polarization",
            Origin::Estimated => "Estimated polarization",
            Origin::Generated => "Synthetic light",
        }
    }
    pub fn image(&self, view: View, angle: f32) -> RgbaImage {
        RgbaImage::from_fn(self.size[0], self.size[1], |x, y| {
            let k = (x + y * self.size[0]) as usize;
            let [r, g, b] = self.pixels[k].display(view, angle, self.quality.get(k));
            image::Rgba([r, g, b, 255])
        })
    }

    /// Area average I, Q, U and V, never the wrapped orientation. Upscaling a
    /// small map uses the same nonempty footprints without dividing by zero.
    pub fn reduced(&self, w: u32, h: u32) -> Vec<Pixel> {
        if [w, h] == self.size {
            return self.pixels.clone();
        }
        let [width, height] = self.size;
        let mut out = Vec::with_capacity((w * h) as usize);
        let span = |i: u32, n: u32, m: u32| {
            let a = f64::from(i) * f64::from(n) / f64::from(m);
            let b = f64::from(i + 1) * f64::from(n) / f64::from(m);
            (a, b)
        };
        let range = |(a, b): (f64, f64), n: u32| (a.floor() as u32)..(b.ceil() as u32).min(n);
        let cover =
            |(a, b): (f64, f64), i: u32| (b.min(f64::from(i + 1)) - a.max(f64::from(i))) / (b - a);
        for y in 0..h {
            let ys = span(y, height, h);
            for x in 0..w {
                let xs = span(x, width, w);
                let mut p = Pixel::default();
                for row in range(ys, height) {
                    let wy = cover(ys, row);
                    for col in range(xs, width) {
                        p.add(
                            &self.pixels[(row * width + col) as usize],
                            (wy * cover(xs, col)) as f32,
                        );
                    }
                }
                out.push(p);
            }
        }
        out
    }

    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let [width, height] = self.size;
        let header = Header {
            width,
            height,
            pitch_mm: self.pitch_mm,
            wavelength_nm: None,
            samples: Samples::StokesRgb32,
            origin: self.origin,
            plane: "photographic source".into(),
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
        if header.samples != Samples::StokesRgb32 {
            return Err("Select a floating-point RGB Stokes map.".into());
        }
        super::super::raster::check_dimensions((header.width, header.height))?;
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact(header.width as usize * header.height as usize)
            .map_err(|e| e.to_string())?;
        for raw in payload.chunks_exact(48) {
            let values: [Color; 4] = std::array::from_fn(|k| {
                std::array::from_fn(|c| {
                    let j = 4 * (3 * k + c);
                    f32::from_le_bytes([raw[j], raw[j + 1], raw[j + 2], raw[j + 3]])
                })
            });
            let [i, q, u, v] = values;
            if !values.iter().flatten().all(|x| x.is_finite())
                || (0..3).any(|k| {
                    i[k] < 0.
                        || q[k].hypot(u[k]).hypot(v[k]) > i[k] * (1. + 5e-6) + 1e-9
                        || header.origin == Origin::MeasuredLinear && v[k] != 0.
                })
            {
                return Err(
                    "Invalid intensity, degree of polarization or circular provenance in map."
                        .into(),
                );
            }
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
        Ok(map)
    }
}
