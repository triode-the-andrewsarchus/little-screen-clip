//! Independent mono amp instances and uniform partitioned convolution.
//! All decoding, planning, allocation and model warmup happen before activation.
use super::engine::{
    BLOCK, Sample, blend, finite,
    mix::{Fader::*, Mix},
};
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
// The bundled IRs are peak-normalized in the time domain. At resonance they
// add 23.12 and 20.27 dB respectively. Expose the compensation on the wet
// fader so users can adjust or remove it. Custom files retain unity gain.
pub fn cabinet_trim(index: usize) -> f32 {
    match index {
        1 => -24.,
        2 => -21.,
        _ => 0.,
    }
}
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
    // Keep I/O and inspection of custom files on the audio setup worker.
    pub fn validate(&self, rate: u32, labels: &[&str]) -> Result<(), String> {
        if self.index == labels.len() - 1 {
            if self.file.trim().is_empty() {
                return Err(format!("Enter a file path for {}", labels[self.index]));
            }
        } else if self.index != 0 && rate != 48_000 {
            return Err("Set the rig and PipeWire to 48 kHz for the bundled presets.".into());
        }
        Ok(())
    }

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
// Fixed complementary crossovers keep their state through bypass and parameter
// moves. Flat gains sum to the original signal exactly, with no added delay.
struct ToneStack {
    coefficient: [f32; 2],
    memory: [f32; 2],
}
impl ToneStack {
    fn new(rate: u32) -> Self {
        let coefficient = [220., 2200.].map(|hz| {
            let g = (std::f32::consts::PI * hz / rate as f32).tan();
            g / (1. + g)
        });
        Self {
            coefficient,
            memory: [0.; 2],
        }
    }
    fn sample(&mut self, x: f32, mix: Mix) -> f32 {
        let [low, body] = std::array::from_fn(|i| {
            let step = (x - self.memory[i]) * self.coefficient[i];
            let value = self.memory[i] + step;
            self.memory[i] = value + step;
            value
        });
        x * mix[Mid] + low * (mix[Bass] - mix[Mid]) + (x - body) * (mix[Treble] - mix[Mid])
    }
}
struct Amp {
    model: nam_rs::Model,
    tone: ToneStack,
}
impl Amp {
    fn process(&mut self, channel: usize, samples: &mut [Sample]) {
        let mut scratch = [0.; BLOCK];
        let wet = &mut scratch[..samples.len()];
        for (s, v) in samples.iter_mut().zip(wet.iter_mut()) {
            *v = finite(s.frame.audio[channel] * s.mix[AmpInput]);
            s.frame.stages.amp_in[channel] = *v;
        }
        self.model.process_buffer(wet);
        for (s, v) in samples.iter_mut().zip(wet) {
            let level = finite(self.tone.sample(finite(*v), s.mix) * s.mix[AmpOutput]);
            let audio = &mut s.frame.audio[channel];
            *audio = blend(*audio, level, s.mix[AmpWet]);
            s.frame.stages.amp_out[channel] = *audio;
        }
    }
}
#[derive(Default)]
pub struct Chain {
    amp: Option<[Amp; 2]>,
    cab: Option<[Cab; 2]>,
}
impl Chain {
    pub fn new(amp: &Choice, cab: &Choice, rate: u32) -> Result<Self, String> {
        Self::load(amp, cab, rate, |_| {})
    }

    // The live rig has an independent cabinet fader. The fretboard has
    // none, so compensate for hot custom IRs just as for bundled cabs.
    pub(super) fn audition(amp: &Choice, cab: &Choice, rate: u32) -> Result<Self, String> {
        Self::load(amp, cab, rate, |ir| {
            if cab.index == CABS.len() - 1 {
                let scale = cabinet_peak(ir).max(1.).recip();
                for tap in ir.iter_mut().flatten() {
                    *tap *= scale;
                }
            }
        })
    }

    fn load(
        amp: &Choice,
        cab: &Choice,
        rate: u32,
        prepare: impl FnOnce(&mut [Vec<f32>; 2]),
    ) -> Result<Self, String> {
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
                Ok(Amp {
                    model,
                    tone: ToneStack::new(rate),
                })
            };
            chain.amp = Some([make()?, make()?]);
        }
        if cab.index > 0 {
            let mut ir = read_ir(&cab.read(&ASSETS_CABS)?, rate)?;
            prepare(&mut ir);
            chain.cab = Some(ir.map(|taps| Cab::new(&taps)));
        }
        Ok(chain)
    }
    pub(super) fn process(&mut self, samples: &mut [Sample]) {
        if let Some(amps) = &mut self.amp {
            for (ch, amp) in amps.iter_mut().enumerate() {
                amp.process(ch, samples);
            }
        }
        self.process_cabs(samples);
    }

    // The fretboard has one pickup bus. Evaluate the nonlinear model once
    // and distribute its output to the two independent cabinet responses.
    pub(super) fn process_mono_input(&mut self, samples: &mut [Sample]) {
        if let Some(amps) = &mut self.amp {
            amps[0].process(0, samples);
            for s in samples.iter_mut() {
                s.frame.audio[1] = s.frame.audio[0];
            }
        }
        self.process_cabs(samples);
    }

    fn process_cabs(&mut self, samples: &mut [Sample]) {
        if let Some(cabs) = &mut self.cab {
            for s in samples {
                for (ch, cab) in cabs.iter_mut().enumerate() {
                    // The convolver already holds one hop of input. Read
                    // that delay line before writing the next dry sample.
                    // Mixing or bypassing never jumps 256 samples in time.
                    let dry = cab.input[cab.pos];
                    let wet = finite(cab.sample(s.frame.audio[ch]) * s.mix[CabOutput]);
                    let out = blend(dry, wet, s.mix[CabWet]);
                    s.frame.audio[ch] = out;
                    s.frame.stages.cab[ch] = out;
                }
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

// Use the same attenuation for both channels to preserve stereo balance.
fn cabinet_peak(channels: &[Vec<f32>; 2]) -> f32 {
    let len = (2 * channels[0].len()).next_power_of_two();
    let fft = FftPlanner::<f32>::new().plan_fft_forward(len);
    let mut peak = 0f32;
    for channel in channels {
        let mut response = vec![Complex32::default(); len];
        for (v, x) in response.iter_mut().zip(channel) {
            v.re = *x;
        }
        fft.process(&mut response);
        peak = response.iter().map(|v| v.norm()).fold(peak, f32::max);
    }
    peak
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
            let mut samples = [Sample::default(); BLOCK];
            for s in &mut samples {
                s.frame.audio = [0.1, 0.];
                s.mix = Mix::from(&super::super::Signal::default());
            }
            chain.process(&mut samples);
            assert!(
                samples
                    .iter()
                    .all(|s| s.frame.audio.iter().all(|v| v.is_finite()))
            );
            assert!(samples.iter().any(|s| s.frame.audio[0] != s.frame.audio[1]));
            for ir in ASSETS_CABS {
                let channels = read_ir(ir, 48000).unwrap();
                assert_eq!(channels[0], channels[1]);
            }
        }
    }

    #[test]
    fn cab_blends_aligned_dry_with_delayed_wet_and_bypass() {
        let mut chain = Chain {
            cab: Some([Cab::new(&[1.]), Cab::new(&[-1.])]),
            ..Default::default()
        };
        let mut input = [Sample::default(); HOP];
        for (i, s) in input.iter_mut().enumerate() {
            s.frame.audio = [(i as f32 * 1.7).sin(), (i as f32 * 0.3).cos()];
            s.mix[CabWet] = 1.;
            s.mix[CabOutput] = 1.;
        }
        let original = input;
        chain.process(&mut input);
        assert!(input.iter().all(|s| s.frame.audio == [0.; 2]));
        for (wet, gain) in [(0.5, 1.), (1., 0.5), (0., 2.)] {
            input = original;
            for s in &mut input {
                s.mix[CabWet] = wet;
                s.mix[CabOutput] = gain;
            }
            for part in input.chunks_mut(61) {
                chain.process(part);
            }
            for (s, x) in input.iter().zip(original) {
                assert_eq!(s.frame.stages.cab, s.frame.audio);
                for (ch, sign) in [1., -1.].into_iter().enumerate() {
                    let expected = x.frame.audio[ch] * (1. - wet + sign * wet * gain);
                    assert!((s.frame.audio[ch] - expected).abs() < 1e-5);
                }
            }
        }
    }

    #[test]
    fn amp_gain_stages_apply_around_the_model_and_bypass_is_dry() {
        let mut chain = Chain::new(
            &Choice {
                index: 1,
                ..Default::default()
            },
            &Choice::default(),
            48000,
        )
        .unwrap();
        let mut samples = [Sample::default(); BLOCK];
        for (i, s) in samples.iter_mut().enumerate() {
            s.mix = Mix::from(&super::super::Signal::default());
            s.mix[AmpInput] = 2.;
            s.mix[AmpOutput] = if i % 2 == 0 { 1. } else { 0.5 };
            s.mix[AmpWet] = if i < 8 { 0. } else { 1. };
            s.frame.audio = [0.12; 2];
        }
        let mut reference = samples;
        for s in &mut reference {
            s.mix[AmpInput] = 1.;
            s.mix[AmpOutput] = 1.;
            s.mix[AmpWet] = 1.;
            s.frame.audio = [0.24; 2];
        }
        let mut other = Chain::new(
            &Choice {
                index: 1,
                ..Default::default()
            },
            &Choice::default(),
            48000,
        )
        .unwrap();
        chain.process(&mut samples);
        other.process(&mut reference);
        for (i, (s, r)) in samples.into_iter().zip(reference).enumerate() {
            assert_eq!(s.frame.stages.amp_in, [0.24; 2]);
            assert_eq!(s.frame.stages.amp_out, s.frame.audio);
            let expected = if i < 8 {
                [0.12; 2]
            } else {
                r.frame.audio.map(|x| x * s.mix[AmpOutput])
            };
            assert_eq!(s.frame.audio, expected);
        }
    }

    #[test]
    fn factory_cabinet_faders_compensate_for_resonant_gain() {
        for (i, bytes) in ASSETS_CABS.iter().enumerate() {
            let taps = read_ir(bytes, 48000).unwrap();
            let peak = 20. * cabinet_peak(&taps).log10() + cabinet_trim(i + 1);
            assert!((-2.0..=0.).contains(&peak), "IR {i} peak is {peak} dB");
        }
        assert_eq!(cabinet_trim(CABS.len() - 1), 0.);
    }
    #[test]
    fn complementary_eq_is_flat_at_unity_and_selective_when_boosted() {
        for (band, hz) in [(Bass, 40.), (Mid, 700.), (Treble, 12000.)] {
            let mut eq = ToneStack::new(48000);
            let mut mix = Mix::from(&super::super::Signal::default());
            let mut energy = 0.;
            for i in 0..4800 {
                let x = (std::f32::consts::TAU * hz * i as f32 / 48000.).sin();
                let y = eq.sample(x, mix);
                if i < 2400 {
                    assert_eq!(x, y);
                } else {
                    energy += y * y;
                }
                if i == 2399 {
                    mix[band] = 2.;
                }
            }
            assert!((1.75..2.01).contains(&(energy / 1200.).sqrt()));
        }
    }
}
