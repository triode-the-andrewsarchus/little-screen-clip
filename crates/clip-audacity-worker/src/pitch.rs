// SPDX-License-Identifier: GPL-3.0-only

use std::{io::Read, ptr};

use serde::Deserialize;

use crate::{Result, read_samples};

const MAX_SAMPLES: usize = 32 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    rate: u32,
    channels: usize,
    stretch: f64,
    cents: f64,
    voice: bool,
    input: usize,
    output: usize,
}

#[allow(unsafe_code)]
unsafe extern "C" {
    fn audacity_pitch(
        rate: u32,
        channels: u32,
        stretch: f64,
        cents: f64,
        voice: bool,
        left: *const f32,
        right: *const f32,
        input_frames: usize,
        out_left: *mut f32,
        out_right: *mut f32,
        output_frames: usize,
    ) -> i32;
}

impl Request {
    fn validate(&self) -> Result<()> {
        if !matches!((self.rate, self.channels), (1000..=768_000, 1 | 2))
            || !(0.125..=8.0).contains(&self.stretch)
            || !(-1200.0..=1200.0).contains(&self.cents)
            || self.cents.fract() != 0.0
        {
            return Err("Invalid Audacity pitch format or settings".into());
        }
        let max_frames = MAX_SAMPLES / self.channels;
        if self.input > max_frames || self.output > max_frames {
            return Err("Audacity pitch payload exceeds the sample limit".into());
        }
        Ok(())
    }

    pub(crate) fn render(self, input: &mut impl Read) -> Result<Vec<f32>> {
        self.validate()?;
        let mut samples = zeroed(self.input * self.channels)?;
        read_samples(input, &mut samples)?;
        if !samples.iter().all(|sample| sample.is_finite()) {
            return Err("Non-finite Audacity pitch input".into());
        }

        let mut output = zeroed(self.output * self.channels)?;
        let (left, right) = samples.split_at(self.input);
        let (out_left, out_right) = output.split_at_mut(self.output);
        let (right, out_right) = if self.channels == 1 {
            (ptr::null(), ptr::null_mut())
        } else {
            (right.as_ptr(), out_right.as_mut_ptr())
        };
        // SAFETY: validate bounds the native settings and both buffer lengths.
        // All input samples are finite. Each channel points to its own plane
        // of the requested length, mono uses null right pointers, and the
        // owned input and output buffers are disjoint through the call.
        #[allow(unsafe_code)]
        let status = unsafe {
            audacity_pitch(
                self.rate,
                self.channels as u32,
                self.stretch,
                self.cents,
                self.voice,
                left.as_ptr(),
                right,
                self.input,
                out_left.as_mut_ptr(),
                out_right,
                self.output,
            )
        };
        match status {
            0 if output.iter().all(|sample| sample.is_finite()) => Ok(output),
            0 => Err("Non-finite Audacity pitch output".into()),
            1 => Err("Invalid native Audacity pitch request".into()),
            _ => Err("Native Audacity pitch processing failed".into()),
        }
    }
}

fn zeroed(samples: usize) -> Result<Vec<f32>> {
    let mut output = Vec::new();
    output.try_reserve_exact(samples)?;
    output.resize(samples, 0.0);
    Ok(output)
}
