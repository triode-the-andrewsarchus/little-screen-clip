use super::{Device, Fault, State, pcm::Input};
use rodio::cpal::{
    self, DeviceId, FromSample, SampleFormat, SizedSample, Stream, StreamConfig, StreamError,
    SupportedStreamConfig,
    traits::{DeviceTrait, HostTrait},
};
use std::{sync::Arc, time::Duration};

const RATE: u32 = 48_000;
const MIN_RATE: u32 = 1_000;
const MAX_RATE: u32 = 768_000;

pub(super) fn list() -> Result<Vec<Device>, String> {
    let host = cpal::default_host();
    let default = host.default_input_device();
    let default_id = default.as_ref().and_then(|device| device.id().ok());
    let mut inputs = host
        .input_devices()
        .map_err(|error| format!("Could not list audio inputs: {error}"))?
        .filter_map(|device| describe(&device, default_id.as_ref()))
        .collect::<Vec<_>>();
    if let Some(default) = default
        && !inputs.iter().any(|device| device.is_default)
        && let Some(default) = describe(&default, default_id.as_ref())
    {
        inputs.push(default);
    }
    inputs.sort_unstable_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.id.1.cmp(&b.id.1))
    });
    inputs.dedup_by(|a, b| a.id == b.id);
    Ok(inputs)
}

fn describe(device: &cpal::Device, default: Option<&DeviceId>) -> Option<Device> {
    let id = device.id().ok()?;
    let description = device.description().ok();
    // ALSA exposes a sink that captures generated silence among its inputs.
    if description.as_ref().and_then(|desc| desc.driver()) == Some("null") {
        return None;
    }
    let channels = device
        .supported_input_configs()
        .ok()
        .into_iter()
        .flatten()
        .filter(|config| {
            pcm(config.sample_format())
                && config.max_sample_rate() >= MIN_RATE
                && config.min_sample_rate() <= MAX_RATE
        })
        .map(|config| usize::from(config.channels()))
        .max()
        .or_else(|| {
            let config = device.default_input_config().ok()?;
            usable(&config, 1).then_some(usize::from(config.channels()))
        })?;
    let name = description.map_or_else(|| id.to_string(), |desc| desc.name().to_owned());
    Some(Device {
        is_default: default == Some(&id),
        id,
        name,
        channels,
    })
}

pub(super) fn select(
    selected: Option<DeviceId>,
    needed: usize,
) -> Result<(cpal::Device, SupportedStreamConfig), String> {
    let host = cpal::default_host();
    let device = match selected {
        Some(id) => {
            let default = host
                .default_input_device()
                .filter(|device| device.id().ok().as_ref() == Some(&id));
            default
                .or_else(|| host.device_by_id(&id))
                .ok_or("The selected audio input is unavailable")?
        }
        None => host
            .default_input_device()
            .ok_or("No default audio input is available")?,
    };
    let default = device.default_input_config().ok();
    if let Some(config) = default.as_ref().filter(|config| usable(config, needed)) {
        return Ok((device, config.clone()));
    }
    let preferred = default.as_ref().map_or(RATE, |config| config.sample_rate());
    let config = device
        .supported_input_configs()
        .map_err(|error| format!("Could not query audio input formats: {error}"))?
        .filter_map(|config| {
            let low = config.min_sample_rate().max(MIN_RATE);
            let high = config.max_sample_rate().min(MAX_RATE);
            if low > high {
                return None;
            }
            config.try_with_sample_rate(preferred.clamp(low, high))
        })
        .filter(|config| usable(config, needed))
        .min_by_key(|config| {
            (
                config.channels(),
                config.sample_rate().abs_diff(preferred),
                config.sample_format() != SampleFormat::F32,
            )
        })
        .ok_or_else(|| format!("Audio input has no PCM format with {needed} or more channels"))?;
    Ok((device, config))
}

fn pcm(format: SampleFormat) -> bool {
    format.is_float() || format.is_int() || format.is_uint()
}

fn usable(config: &SupportedStreamConfig, needed: usize) -> bool {
    usize::from(config.channels()) >= needed
        && (MIN_RATE..=MAX_RATE).contains(&config.sample_rate())
        && pcm(config.sample_format())
}

pub(super) fn open(
    device: &cpal::Device,
    config: &SupportedStreamConfig,
    input: Input,
    state: Arc<State>,
) -> Result<Stream, String> {
    let cfg = config.config();
    match config.sample_format() {
        SampleFormat::I8 => build::<i8>(device, &cfg, input, state),
        SampleFormat::I16 => build::<i16>(device, &cfg, input, state),
        SampleFormat::I24 => build::<cpal::I24>(device, &cfg, input, state),
        SampleFormat::I32 => build::<i32>(device, &cfg, input, state),
        SampleFormat::I64 => build::<i64>(device, &cfg, input, state),
        SampleFormat::U8 => build::<u8>(device, &cfg, input, state),
        SampleFormat::U16 => build::<u16>(device, &cfg, input, state),
        SampleFormat::U24 => build::<cpal::U24>(device, &cfg, input, state),
        SampleFormat::U32 => build::<u32>(device, &cfg, input, state),
        SampleFormat::U64 => build::<u64>(device, &cfg, input, state),
        SampleFormat::F32 => build::<f32>(device, &cfg, input, state),
        SampleFormat::F64 => build::<f64>(device, &cfg, input, state),
        format => Err(format!("Unsupported audio input format {format}")),
    }
}

fn build<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut input: Input,
    state: Arc<State>,
) -> Result<Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    device
        .build_input_stream_raw(
            config,
            T::FORMAT,
            move |data, info| {
                if let Some(samples) = data.as_slice::<T>() {
                    input.push(samples, info.timestamp());
                } else {
                    input.malformed();
                }
            },
            move |error| {
                state.fail(match error {
                    StreamError::BufferUnderrun => Fault::Dropout,
                    _ => Fault::Device,
                });
            },
            Some(Duration::from_secs(3)),
        )
        .map_err(|error| format!("Could not open the audio input: {error}"))
}
