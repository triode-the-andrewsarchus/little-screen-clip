//! An image interpreted as a component at the Fourier plane. The reference
//! wavelength, sampling grid and illumination belong to the receiving relay.
use super::{Deserialize, Plate, Serialize};

#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize, Deserialize)]
pub enum ImageMask {
    #[default]
    Off,
    Amplitude,
    Phase,
    Delay,
    /// Raw gray device code. One turn is 256 codes. Ignore the transfer
    /// function of display RGB and use the red byte verbatim.
    PhaseCode,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bitmap {
    pub size: [u32; 2],
    pub mode: ImageMask,
    pub delay_nm: f64,
    /// Absent for the legacy fit-to-grid display.
    pub plate: Option<Plate>,
}

impl Bitmap {
    pub fn valid(self) -> bool {
        self.mode != ImageMask::Off
            && self.delay_nm.abs() <= 1e6
            && self.plate.is_none_or(Plate::valid)
            && !self.size.contains(&0)
    }

    /// A calibrated layer integrates complex transmission across each
    /// sampling cell. The legacy stretch mode resizes linear RGB first.
    #[cfg(feature = "image-plates")]
    pub fn sample(
        self,
        rgba: &[u8],
        g: super::Grid,
        cancel: &super::AtomicBool,
    ) -> Result<Vec<super::C>, String> {
        use crate::{
            C,
            field::phasor,
            sampling::{linear_rgba, resize_linear},
        };
        let [w, h] = self.size;
        let (pixels, tail) = rgba.as_chunks::<4>();
        if !self.valid() || !tail.is_empty() || pixels.len() as u64 != u64::from(w) * u64::from(h) {
            return Err("Check image plate dimensions and settings.".into());
        }
        if self.mode == ImageMask::PhaseCode {
            let code = |x: u32, y: u32| phasor(f64::from(pixels[(y * w + x) as usize][0]) / 256.);
            // Even when stretched, combine phasors instead of averaging
            // device codes across a phase wrap.
            let plate = self.plate.unwrap_or(Plate {
                center_mm: [-0.5 * g.pitch_mm(); 2],
                span_mm: g.span_mm(),
                ..Default::default()
            });
            return plate.sample(g, self.size, code, cancel);
        }
        let transmit = |[r, gc, b]: [f32; 3]| {
            let t = f64::from(0.2126 * r + 0.7152 * gc + 0.0722 * b);
            match self.mode {
                ImageMask::Amplitude => C::from(t),
                ImageMask::Phase => phasor(t),
                ImageMask::Delay => phasor(t * self.delay_nm / g.nm()),
                ImageMask::Off | ImageMask::PhaseCode => C::from(1.),
            }
        };
        let sample = |x: u32, y: u32| linear_rgba(pixels[(y * w + x) as usize]);
        if let Some(plate) = self.plate {
            plate.sample(g, self.size, |x, y| transmit(sample(x, y)), cancel)
        } else {
            let image = resize_linear(self.size, [g.side() as u32; 2], sample);
            Ok(image.pixels().map(|p| transmit(p.0)).collect())
        }
    }
}
