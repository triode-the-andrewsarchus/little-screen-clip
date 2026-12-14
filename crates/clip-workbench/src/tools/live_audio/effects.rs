//! Independent mono amp instances and uniform partitioned convolution.
//! All decoding, planning, allocation and model warmup happen before activation.
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::{io::Cursor, sync::Arc};

pub const AMPS: &[&str] = &[
    "Off",
    "Glass · clean",
    "Ember · crunch",
    "Monolith · lead",
    "Custom NAM",
];
pub const CABS: &[&str] = &["Off", "Vintage 4×12", "Modern 4×12", "Custom WAV"];
const ASSETS_AMPS: [&[u8]; 3] = [
    include_bytes!("../../../assets/live_audio/glass.nam"),
    include_bytes!("../../../assets/live_audio/ember.nam"),
    include_bytes!("../../../assets/live_audio/monolith.nam"),
];
const ASSETS_CABS: [&[u8]; 2] = [
    include_bytes!("../../../assets/live_audio/vintage.wav"),
    include_bytes!("../../../assets/live_audio/modern.wav"),
];
#[derive(Default, Clone)]
pub struct Choice {
    pub index: usize,
    pub file: String,
}
impl Choice {
    fn read(&self, assets: &[&'static [u8]]) -> Result<Vec<u8>, String> {
        match assets.get(self.index - 1) {
            Some(data) => Ok(data.to_vec()),
            None => little_clip_core::file_source::read_file_snapshot(
                self.file.trim().as_ref(),
                32 << 20,
            ),
        }
    }
}
#[derive(Default)]
pub struct Chain {
    amp: Option<[nam_rs::Model; 2]>,
    cab: Option<[Cab; 2]>,
}
impl Chain {
    pub fn new(amp: &Choice, cab: &Choice, rate: u32) -> Result<Self, String> {
        let mut chain = Self::default();
        if amp.index > 0 {
            let nam = nam_rs::NamModel::from_slice(&amp.read(&ASSETS_AMPS)?)
                .map_err(|e| format!("NAM · {e}"))?;
            let make = || {
                let mut model = nam_rs::Model::from_nam(&nam).map_err(|e| format!("NAM · {e}"))?;
                if let Some(slim) = model.as_slimmable_mut() {
                    slim.set_slim_size_and_reset(1.0);
                }
                let hz = model.expected_sample_rate();
                if (hz - rate as f64).abs() > 0.5 {
                    return Err(format!(
                        "This amp requires {hz} Hz. Match the graph and rig rates."
                    ));
                }
                Ok(model)
            };
            chain.amp = Some([make()?, make()?]);
        }
        if cab.index > 0 {
            let ir = read_ir(&cab.read(&ASSETS_CABS)?, rate)?;
            chain.cab = Some(ir.map(|taps| Cab::new(&taps)));
        }
        Ok(chain)
    }
    pub fn apply(&mut self, channel: usize, audio: &mut [f32]) {
        if let Some(amps) = &mut self.amp {
            amps[channel].process_buffer(audio);
        }
        if let Some(cabs) = &mut self.cab {
            for x in audio {
                *x = cabs[channel].sample(*x);
            }
        }
    }
}

fn read_ir(data: &[u8], rate: u32) -> Result<[Vec<f32>; 2], String> {
    let mut reader = hound::WavReader::new(Cursor::new(data)).map_err(|e| format!("WAV · {e}"))?;
    let spec = reader.spec();
    if !(1..=2).contains(&spec.channels)
        || spec.sample_rate != rate
        || reader.duration() == 0
        || reader.duration() > 2 * rate
    {
        return Err(format!(
            "Use a mono or stereo WAV up to 2 seconds long at {rate} Hz."
        ));
    }
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<Vec<_>, _>>(),
        hound::SampleFormat::Int => {
            let scale = 2f32.powi(spec.bits_per_sample as i32 - 1);
            reader
                .samples::<i32>()
                .map(|v| v.map(|x| x as f32 / scale))
                .collect()
        }
    }
    .map_err(|e: hound::Error| e.to_string())?;
    if samples.iter().any(|x| !x.is_finite()) {
        return Err("IR contains invalid samples".into());
    }
    Ok(std::array::from_fn(|ch| {
        samples
            .chunks_exact(spec.channels as usize)
            .map(|f| f[ch % f.len()])
            .collect()
    }))
}

const HOP: usize = 256;
type Block = [Complex32; 2 * HOP];
struct Cab {
    fft: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex32>,
    ir: Vec<Block>,
    history: Vec<Block>,
    sum: Block,
    input: [f32; HOP],
    output: [f32; HOP],
    tail: [f32; HOP],
    pos: usize,
    head: usize,
}
impl Cab {
    fn new(taps: &[f32]) -> Self {
        let mut planner = FftPlanner::new();
        let fft = planner.plan_fft_forward(2 * HOP);
        let inverse = planner.plan_fft_inverse(2 * HOP);
        let mut scratch = vec![
            Complex32::ZERO;
            fft.get_inplace_scratch_len()
                .max(inverse.get_inplace_scratch_len())
        ];
        let ir: Vec<_> = taps
            .chunks(HOP)
            .map(|chunk| {
                let mut bins = [Complex32::ZERO; 2 * HOP];
                for (bin, tap) in bins.iter_mut().zip(chunk) {
                    bin.re = *tap / (2 * HOP) as f32;
                }
                fft.process_with_scratch(&mut bins, &mut scratch);
                bins
            })
            .collect();
        Self {
            fft,
            inverse,
            scratch,
            history: vec![[Complex32::ZERO; 2 * HOP]; ir.len()],
            ir,
            sum: [Complex32::ZERO; 2 * HOP],
            input: [0.; HOP],
            output: [0.; HOP],
            tail: [0.; HOP],
            pos: 0,
            head: 0,
        }
    }
    fn sample(&mut self, x: f32) -> f32 {
        let y = self.output[self.pos];
        self.input[self.pos] = x;
        self.pos += 1;
        if self.pos == HOP {
            self.advance();
            self.pos = 0;
        }
        y
    }
    fn advance(&mut self) {
        let bins = &mut self.history[self.head];
        bins.fill(Complex32::ZERO);
        for (bin, x) in bins.iter_mut().zip(self.input) {
            bin.re = x;
        }
        self.fft.process_with_scratch(bins, &mut self.scratch);
        self.sum.fill(Complex32::ZERO);
        for (part, taps) in self.ir.iter().enumerate() {
            let i = (self.head + self.ir.len() - part) % self.ir.len();
            for ((sum, x), h) in self.sum.iter_mut().zip(&self.history[i]).zip(taps) {
                *sum += *x * *h;
            }
        }
        self.inverse
            .process_with_scratch(&mut self.sum, &mut self.scratch);
        for i in 0..HOP {
            self.output[i] = self.sum[i].re + self.tail[i];
            self.tail[i] = self.sum[i + HOP].re;
        }
        self.head = (self.head + 1) % self.ir.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn convolution_spans_partitions_without_wrapping() {
        let mut taps = vec![0.; 2 * HOP + 17];
        taps[0] = 1.;
        taps[HOP - 1] = 0.3;
        taps[2 * HOP + 16] = -0.5;
        let mut cab = Cab::new(&taps);
        for i in 0..8 * HOP {
            let v = cab.sample(if i == HOP - 1 { 1. } else { 0. });
            let expected = taps.get(i.wrapping_sub(2 * HOP - 1)).copied().unwrap_or(0.);
            assert!((v - expected).abs() < 1e-5, "{i} {v} {expected}");
        }
    }
    #[test]
    fn bundled_stereo_amp_channels_are_independent() {
        for index in 1..=3 {
            let mut chain = Chain::new(
                &Choice {
                    index,
                    ..Default::default()
                },
                &Choice::default(),
                48000,
            )
            .unwrap();
            let mut left = [0.1; 512];
            let mut right = [0.; 512];
            chain.apply(0, &mut left);
            chain.apply(1, &mut right);
            assert!(left.iter().all(|s| s.is_finite()));
            assert_ne!(left, right);
            for ir in ASSETS_CABS {
                let channels = read_ir(ir, 48000).unwrap();
                assert_eq!(channels[0], channels[1]);
            }
        }
    }
}
