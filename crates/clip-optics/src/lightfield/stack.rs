use super::{Array, Frame, MAX_BYTES, frame::check};
use crate::archive::{self, Header};
use std::sync::{Arc, atomic::AtomicBool};

/// A rectangular array of radiance or polarized images on one physical
/// reference plane. All views use the same calibration and provenance.
#[derive(Clone)]
pub struct Stack {
    pub(super) array: Array,
    pub(super) pitch_mm: f64,
    pub(super) frames: Vec<Arc<Frame>>,
}

impl Stack {
    pub fn new(array: Array, pitch_mm: f64, frames: Vec<Arc<Frame>>) -> Result<Self, String> {
        array.validate()?;
        if frames.len() != array.views() {
            return Err(format!(
                "Supply {} registered views in row order.",
                array.views()
            ));
        }
        let first = &frames[0];
        if !frames.iter().all(|f| f.compatible(first)) {
            return Err(
                "Views must share dimensions, polarization provenance and channel calibration."
                    .into(),
            );
        }
        let stack = Self {
            array,
            pitch_mm,
            frames,
        };
        stack.header().length()?;
        Ok(stack)
    }

    pub fn frames(&self) -> &[Arc<Frame>] {
        &self.frames
    }
    pub fn array(&self) -> Array {
        self.array
    }
    pub fn pitch_mm(&self) -> f64 {
        self.pitch_mm
    }
    pub fn size(&self) -> [u32; 2] {
        self.frames[0].size()
    }

    pub fn header(&self) -> Header {
        let [width, height] = self.size();
        let frame = &self.frames[0];
        let simulation = frame.simulation();
        Header {
            width,
            height,
            pitch_mm: Some(self.pitch_mm),
            array: Some(self.array),
            samples: frame.samples(),
            origin: frame.origin(),
            simulation,
            wavelength_nm: simulation.filter(|s| !s.rgb).map(|s| s.wavelengths_nm[0]),
            plane: "Registered light field".into(),
            convention: archive::CONVENTION.into(),
        }
    }

    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let mut bytes = self.header().begin()?;
        for frame in &self.frames {
            frame.write(&mut bytes);
        }
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8], cancel: &AtomicBool) -> Result<Self, String> {
        check(cancel)?;
        let (header, raw) = archive::unpack(bytes)?;
        let array = header
            .array
            .ok_or("This file contains a single plane. Add it to one view instead.")?;
        let pitch = header.pitch_mm.ok_or("Missing light-field pitch.")?;
        let frames = raw
            .chunks_exact(header.frame_bytes()?)
            .map(|chunk| Frame::read(&header, chunk, cancel).map(Arc::new))
            .collect::<Result<_, _>>()?;
        Self::new(array, pitch, frames)
    }

    /// Resample complete views at the desired camera resolution, sharing
    /// the original data for a 1:1 render. Preserve the reference height.
    pub fn resized(&self, size: [u32; 2], cancel: &AtomicBool) -> Result<Self, String> {
        check(cancel)?;
        if size == self.size() {
            return Ok(self.clone());
        }
        let bytes = self.frames[0].samples().stride() * self.array.views();
        if u64::from(size[0]) * u64::from(size[1])
            > ((MAX_BYTES - archive::MAX_PREFIX) / bytes) as u64
        {
            return Err("Reduce the view resolution or number of views.".into());
        }
        let pitch = self.pitch_mm * f64::from(self.size()[1]) / f64::from(size[1]);
        let mut frames = vec![None; self.frames.len()];
        crate::try_tiles(frames.iter_mut().zip(&self.frames), |(slot, frame)| {
            *slot = Some(Arc::new(frame.resized(size, cancel)?));
            Ok::<_, String>(())
        })?;
        Self::new(self.array, pitch, frames.into_iter().flatten().collect())
    }
}
