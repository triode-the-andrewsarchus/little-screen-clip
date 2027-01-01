//! Guarded seekable sources, with bounded PCM preparation for bridged formats.
mod ncw;
use super::{AudioMetadata, tracker};
use std::{
    collections::VecDeque,
    fs::File,
    io::{Cursor, Seek, SeekFrom, Write},
    os::unix::fs::{FileExt, MetadataExt},
    path::Path,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use symphonia::core::io::MediaSource;
const MAX_PCM: usize = clip_media_protocol::MAX_PCM_BYTES;
const MAX_INPUT: u64 = 512 * 1024 * 1024;
const PCM_WAV_HEADER_LEN: usize = 56;
const ASF: &[u8] = b"\x30\x26\xb2\x75\x8e\x66\xcf\x11\xa6\xd9\x00\xaa\x00\x62\xce\x6c";

fn au_data_offset(header: &[u8]) -> Option<u64> {
    let [b'.', b's', b'n', b'd', offset @ ..] = header.first_chunk::<24>()? else {
        return None;
    };
    let offset_bytes = offset.first_chunk::<4>()?;
    let offset = u32::from_be_bytes(*offset_bytes);
    let encoding = u32::from_be_bytes(header[12..16].try_into().ok()?);
    let sample_rate = u32::from_be_bytes(header[16..20].try_into().ok()?);
    let channels = u32::from_be_bytes(header[20..24].try_into().ok()?);
    (offset >= 24 && encoding != 0 && sample_rate != 0 && channels != 0).then_some(offset.into())
}

fn container_format(header: &[u8]) -> Option<&'static str> {
    const SIGNATURES: &[(&[u8], &str)] = &[
        (ASF, "asf"),
        (b"DSD \x1c\x00\x00\x00\x00\x00\x00\x00", "dsf"),
        (b"MAC ", "ape"),
        (b"MPCK", "mpc8"),
        (b"TTA1", "tta"),
        (b"wvpk", "wv"),
        (b"#!AMR\n", "amr"),
        (b"#!AMR-WB\n", "amr"),
    ];
    match header {
        _ if header.starts_with(b"RIFF") && header.get(8..12) == Some(b"XWMA") => Some("xwma"),
        _ if header.starts_with(b"FRM8") && header.get(12..16) == Some(b"DSD ") => Some("iff"),
        [b'M', b'P', b'+', version, ..] if version & 0x0f == 7 => Some("mpc"),
        [0x0b, 0x77, _, _, rate_and_frame_size, version, ..]
            if *rate_and_frame_size >> 6 < 3
                && *rate_and_frame_size & 0x3f < 38
                && *version >> 3 <= 10 =>
        {
            Some("ac3")
        }
        // Raw DTS core has four wire representations (16/14 bit, big/little endian).
        header
            if header.len() >= 12
                && matches!(
                    header.first_chunk::<4>(),
                    Some(
                        b"\x7f\xfe\x80\x01"
                            | b"\xfe\x7f\x01\x80"
                            | b"\x1f\xff\xe8\x00"
                            | b"\xff\x1f\x00\xe8"
                    )
                ) =>
        {
            Some("dts")
        }
        header if ncw::recognizes(header) => Some("ncw"),
        _ => SIGNATURES
            .iter()
            .find_map(|(prefix, format)| header.starts_with(prefix).then_some(*format)),
    }
}

fn ambiguous_demuxer(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?;
    if extension.eq_ignore_ascii_case("snd") {
        Some("au")
    } else if extension.eq_ignore_ascii_case("dts") {
        Some("dts")
    } else {
        None
    }
}

/// A filename whose audio interpretation requires a positive header match.
pub fn is_ambiguous_audio_path(path: &Path) -> bool {
    ambiguous_demuxer(path).is_some()
}

/// Tests a filename and an already guarded, retained input on a worker.
/// This reads only a bounded prefix and leaves the file offset unchanged.
pub fn is_audio_input(path: &Path, file: &File) -> bool {
    super::is_audio_path(path)
        || ambiguous_demuxer(path)
            .is_some_and(|format| read_container(file).is_ok_and(|actual| actual == Some(format)))
}

/// Recognizes a file on a worker, using a guarded open for ambiguous names.
pub fn is_audio_file(path: &Path, cancelled: &AtomicBool) -> bool {
    !cancelled.load(Ordering::Relaxed)
        && (super::is_audio_path(path)
            || (is_ambiguous_audio_path(path)
                && crate::kernel_interface::open_content(path, true)
                    .is_ok_and(|file| is_audio_input(path, &file))))
}

fn container_for_path(file: &File, path: &Path) -> Result<Option<&'static str>, String> {
    let container = read_container(file)?;
    if let Some(expected) = ambiguous_demuxer(path)
        && container != Some(expected)
    {
        return Err("Audio input header does not match its format".into());
    }
    Ok(container)
}

fn read_container(file: &File) -> Result<Option<&'static str>, String> {
    let mut header = [0u8; tracker::HEADER_BYTES];
    let count = file.read_at(&mut header, 0).map_err(|e| e.to_string())?;
    // TTA and raw AC-3 may have a leading ID3v2 tag. Seek past it without
    // allocating for tag contents or letting the tag select a demuxer.
    if let [b'I', b'D', b'3', version @ 2..=4, _, flags, size @ ..] = &header[..count]
        && let [a @ 0..=127, b @ 0..=127, c @ 0..=127, d @ 0..=127, ..] = size
    {
        let size =
            (u64::from(*a) << 21) | (u64::from(*b) << 14) | (u64::from(*c) << 7) | u64::from(*d);
        let footer = u64::from(*version == 4 && flags & 0x10 != 0) * 10;
        let count = file
            .read_at(&mut header, 10 + size + footer)
            .map_err(|e| e.to_string())?;
        return Ok(
            container_format(&header[..count]).filter(|format| matches!(*format, "tta" | "ac3"))
        );
    }
    let header = &header[..count];
    if let Some(offset) = au_data_offset(header)
        && offset < file.metadata().map_err(|e| e.to_string())?.len()
    {
        return Ok(Some("au"));
    }
    Ok(container_format(header).or_else(|| tracker::format(header)))
}
/// Identifies formats whose metadata/PCM preparation belongs on a worker.
/// This filename hint does not replace content identification on the pinned input.
pub fn needs_audio_preparation(path: &Path) -> bool {
    is_ambiguous_audio_path(path)
        || tracker::is_tracker_path(path)
        || path.extension().is_some_and(|extension| {
            [
                "wma", "xwma", "xwm", "ncw", "ac3", "ape", "mpc", "tta", "wv", "au", "dsf", "dff",
                "amr",
            ]
            .iter()
            .any(|hint| extension.eq_ignore_ascii_case(hint))
        })
}
/// Seekable encoded or prepared audio, suitable for Symphonia and Rodio.
pub type SeekableAudio = Box<dyn MediaSource>;
/// One owned source and optional shared playback snapshot.
pub struct AudioInput {
    /// Independent-position reader over ordinary content or prepared WAV bytes.
    pub stream: SeekableAudio,
    /// A complete float PCM WAV snapshot when native decoding needs a bridge.
    pub decoded: Option<Arc<[u8]>>,
}
/// Owned input for tools that cannot decode every native application format.
pub struct ToolAudioInput {
    /// Ordinary source or an unlinked, seekable prepared snapshot.
    pub file: File,
    /// Whether the tool should select its WAV demuxer for this snapshot.
    pub prepared_wav: bool,
}
/// Opens one pinned input and materializes prepared PCM only when needed.
///
/// # Errors
/// Returns source/preparation errors or a failure to write the bounded temporary
/// snapshot. The caller must pass the owned handle to the child, not a temp path.
pub fn open_tool_audio_input(
    path: &Path,
    cancelled: &AtomicBool,
) -> Result<ToolAudioInput, String> {
    let file = crate::kernel_interface::open_content(path, true).map_err(|e| e.to_string())?;
    let input = from_named_file(
        file.try_clone().map_err(|e| e.to_string())?,
        Some(path),
        cancelled,
    )?;
    if let Some(bytes) = input.decoded {
        let mut snapshot = tempfile::tempfile().map_err(|e| e.to_string())?;
        snapshot.write_all(&bytes).map_err(|e| e.to_string())?;
        snapshot
            .seek(SeekFrom::Start(0))
            .map_err(|e| e.to_string())?;
        Ok(ToolAudioInput {
            file: snapshot,
            prepared_wav: true,
        })
    } else if needs_audio_preparation(path) {
        Err("Audio input header does not match its format".into())
    } else {
        Ok(ToolAudioInput {
            file,
            prepared_wav: false,
        })
    }
}
// Probing and regular-file validation precede the bounded decode loop.
pub(super) fn format_reader(
    file: std::fs::File,
    path: &Path,
    cancelled: &AtomicBool,
    probe: &symphonia::core::probe::Probe,
) -> Result<Box<dyn symphonia::core::formats::FormatReader>, String> {
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("Audio source is not a regular file".into());
    }
    format_stream(
        from_named_file(file, Some(path), cancelled)?.stream,
        path,
        probe,
    )
}

fn format_stream(
    stream: SeekableAudio,
    path: &Path,
    probe: &symphonia::core::probe::Probe,
) -> Result<Box<dyn symphonia::core::formats::FormatReader>, String> {
    use symphonia::core::{
        formats::FormatOptions, io::MediaSourceStream, meta::MetadataOptions, probe::Hint,
    };
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(extension);
    }
    let format = probe
        .format(
            &hint,
            MediaSourceStream::new(stream, Default::default()),
            &FormatOptions {
                enable_gapless: true,
                ..Default::default()
            },
            &MetadataOptions::default(),
        )
        .map_err(|e| e.to_string())?
        .format;
    Ok(format)
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Revision {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}
fn revision(file: &File) -> Result<Revision, String> {
    let m = file.metadata().map_err(|e| e.to_string())?;
    Ok(Revision {
        device: m.dev(),
        inode: m.ino(),
        size: m.len(),
        modified: (m.mtime(), m.mtime_nsec()),
        changed: (m.ctime(), m.ctime_nsec()),
    })
}
struct Cached {
    revision: Revision,
    source: File,
    bytes: Arc<[u8]>,
}
fn cache() -> &'static Mutex<VecDeque<Cached>> {
    static CACHE: OnceLock<Mutex<VecDeque<Cached>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(VecDeque::new()))
}
pub(crate) fn release_pcm() {
    if let Ok(mut cache) = cache().try_lock() {
        cache.clear();
    }
}
fn cached(key: Revision) -> Option<Arc<[u8]>> {
    let mut cache = cache().lock().ok()?;
    let index = cache
        .iter()
        .position(|entry| entry.revision == key && revision(&entry.source).ok() == Some(key))?;
    let entry = cache.remove(index)?;
    let bytes = entry.bytes.clone();
    cache.push_back(entry);
    Some(bytes)
}
fn remember(key: Revision, source: File, bytes: Arc<[u8]>) {
    if let Ok(mut cache) = cache().lock() {
        cache.retain(|entry| entry.revision != key);
        while cache.len() >= 2
            || cache.iter().map(|entry| entry.bytes.len()).sum::<usize>() + bytes.len()
                > MAX_PCM + 112
        {
            if cache.pop_front().is_none() {
                break;
            }
        }
        cache.push_back(Cached {
            revision: key,
            source,
            bytes,
        });
    }
}
/// Opens ordinary audio and prepares bridged formats into a bounded, seekable PCM snapshot.
/// This may run FFmpeg and belongs on a bounded worker, never the UI thread.
///
/// # Errors
/// Rejects protected/nonregular sources, changed identity, cancellation, decoder failure
/// and output exceeding the 256 MiB decoded-audio budget.
pub fn open_audio_input(path: &Path, cancelled: &AtomicBool) -> Result<AudioInput, String> {
    if cancelled.load(Ordering::Relaxed) {
        return Err("Audio opening cancelled".into());
    }
    let file = crate::kernel_interface::open_content(path, true).map_err(|e| e.to_string())?;
    from_named_file(file, Some(path), cancelled)
}
/// Prepares audio from one retained ordinary file handle.
///
/// # Errors
/// Rejects protected/nonregular handles, cancellation, changed inputs and decoder budgets.
pub fn from_file(file: File, cancelled: &AtomicBool) -> Result<AudioInput, String> {
    from_named_file(file, None, cancelled)
}

fn from_named_file(
    mut file: File,
    path: Option<&Path>,
    cancelled: &AtomicBool,
) -> Result<AudioInput, String> {
    if cancelled.load(Ordering::Relaxed) {
        return Err("Audio opening cancelled".into());
    }
    if crate::kernel_interface::classify_handle(&file)
        .map_err(|e| e.to_string())?
        .protected()
        || !file.metadata().map_err(|e| e.to_string())?.is_file()
    {
        return Err("Audio source is not ordinary file content".into());
    }
    let container = match path {
        Some(path) => container_for_path(&file, path)?,
        None => read_container(&file)?,
    };
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let Some(container) = container else {
        return Ok(AudioInput {
            stream: Box::new(file),
            decoded: None,
        });
    };
    let bytes = prepared_snapshot(file, container, cancelled)?;
    Ok(AudioInput {
        stream: Box::new(Cursor::new(bytes.clone())),
        decoded: Some(bytes),
    })
}
// One cache lifecycle for both native and process-based preparation. Keep the
// original handle until its decoded snapshot has passed the identity check.
fn prepared_snapshot(
    file: File,
    container: &'static str,
    cancelled: &AtomicBool,
) -> Result<Arc<[u8]>, String> {
    let key = revision(&file)?;
    if key.size > MAX_INPUT {
        return Err("Audio source exceeds the 512 MiB input budget".into());
    }
    let bytes = if let Some(bytes) = cached(key) {
        bytes
    } else {
        let bytes = if container == "ncw" {
            ncw::prepare(&file, cancelled)?
        } else {
            prepare(&file, container, cancelled)?
        };
        store_snapshot(file, key, bytes)?
    };
    Ok(bytes)
}

fn store_snapshot(file: File, key: Revision, bytes: Vec<u8>) -> Result<Arc<[u8]>, String> {
    if revision(&file)? != key {
        return Err("Audio source changed while decoding".into());
    }
    let bytes: Arc<[u8]> = bytes.into();
    remember(key, file, bytes.clone());
    Ok(bytes)
}

struct Probe {
    rate: u32,
    channels: u16,
    duration: Option<f64>,
    demuxer: &'static str,
}
fn audio_demuxer(file: &File, container: &'static str) -> Result<&'static str, String> {
    if !tracker::extension(container) {
        return Ok(container);
    }
    if file.metadata().map_err(|e| e.to_string())?.len() > 32 * 1024 * 1024 {
        return Err("Tracker module exceeds the 32 MiB input budget".into());
    }
    Ok("libopenmpt")
}

/// Inspects streams with the same restricted demuxer used for PCM preparation.
///
/// # Errors
/// Returns errors for unavailable, unsupported, over-budget or cancelled inputs.
pub fn inspect_audio_streams(
    path: &Path,
    cancelled: &AtomicBool,
) -> Result<serde_json::Value, String> {
    let file = crate::kernel_interface::open_content(path, true).map_err(|e| e.to_string())?;
    let demuxer = match container_for_path(&file, path)? {
        Some("ncw") => return Err("NCW uses the native audio reader".into()),
        Some(format) => audio_demuxer(&file, format)?,
        None => crate::media_backend::AUDIO_FORMATS,
    };
    crate::media_backend::probe_streams(&file, demuxer, cancelled)
}

fn probe(file: &File, container: &'static str, cancelled: &AtomicBool) -> Result<Probe, String> {
    let demuxer = audio_demuxer(file, container)?;
    let value = crate::media_backend::probe_streams(file, demuxer, cancelled)?;
    stream_info(&value, demuxer)
}

fn stream_info(value: &serde_json::Value, demuxer: &'static str) -> Result<Probe, String> {
    let stream = value["streams"]
        .as_array()
        .and_then(|streams| {
            streams
                .iter()
                .find(|stream| stream["codec_type"] == "audio")
        })
        .ok_or("No audio stream")?;
    let rate = stream["sample_rate"]
        .as_str()
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|v| (1..=384000).contains(v))
        .ok_or("Unsupported audio sample rate")?;
    let channels = stream["channels"]
        .as_u64()
        .filter(|n| (1..=8).contains(n))
        .ok_or("Unsupported audio channel count")? as u16;
    let duration = [&value["format"]["duration"], &stream["duration"]]
        .into_iter()
        .filter_map(|duration| duration.as_str()?.parse::<f64>().ok())
        .find(|duration| duration.is_finite() && *duration > 0.0);
    Ok(Probe {
        rate,
        channels,
        duration,
        demuxer,
    })
}
/// A short-lived waveform input from the same worker pass as a header.
/// Owned by a single preview job, independent of playback cache eviction.
pub struct PreparedWaveform(Arc<[u8]>);

impl PreparedWaveform {
    /// Summarizes the prepared audio using the regular preview decoder.
    ///
    /// # Errors
    /// Returns decoder, budget and cancellation errors.
    pub fn summarize(
        self,
        duration: f32,
        bars: usize,
        cancelled: &AtomicBool,
    ) -> Result<(Vec<f32>, Vec<[u8; 3]>), String> {
        let mut format = format_stream(
            Box::new(Cursor::new(self.0)),
            Path::new("prepared.wav"),
            symphonia::default::get_probe(),
        )?;
        super::waveform::summarize_preview(&mut *format, duration, bars, None, cancelled)
    }
}

// A warm probe must not trigger another decode. A new preview job can keep
// its freshly prepared samples even when other rows evict both playback slots.
fn waveform_probe(
    file: &File,
    key: Revision,
    container: &'static str,
    cancelled: &AtomicBool,
) -> Result<(Probe, Option<PreparedWaveform>), String> {
    if key.size > MAX_INPUT {
        return Ok((probe(file, container, cancelled)?, None));
    }
    let demuxer = audio_demuxer(file, container)?;
    let Ok((value, fresh)) = crate::media_backend::preview_audio(file, demuxer, cancelled) else {
        // Older workers and streams that fail to decode may still have tags.
        return Ok((probe(file, container, cancelled)?, None));
    };
    let info = stream_info(&value, demuxer)?;
    let prepared = if let Some(payload) = fresh {
        let wav = pcm_wav(payload.bytes, payload.prefix, info.rate, info.channels)?;
        let pin = file.try_clone().map_err(|e| e.to_string())?;
        Some(PreparedWaveform(store_snapshot(pin, key, wav)?))
    } else {
        None
    };
    Ok((info, prepared))
}

/// Reads metadata for bridged formats, preparing PCM when duration is unavailable.
///
/// # Errors
/// Returns guarded opening, probing, cancellation or unsupported-stream errors.
pub(super) fn read_prepared_audio_metadata(
    path: &Path,
    cancelled: &AtomicBool,
) -> Result<AudioMetadata, String> {
    prepared_header(path, false, cancelled).map(|(metadata, _)| metadata)
}

pub(super) fn prepared_header(
    path: &Path,
    waveform: bool,
    cancelled: &AtomicBool,
) -> Result<(AudioMetadata, Option<PreparedWaveform>), String> {
    if cancelled.load(Ordering::Relaxed) {
        return Err("Audio metadata opening cancelled".into());
    }
    let file = crate::kernel_interface::open_content(path, true).map_err(|e| e.to_string())?;
    let key = revision(&file)?;
    let container = container_for_path(&file, path)?.ok_or("Unrecognized audio input header")?;
    if container == "ncw" {
        return Ok((ncw::metadata(&file)?, None));
    }
    let (info, mut samples) = if waveform {
        waveform_probe(&file, key, container, cancelled)?
    } else {
        (probe(&file, container, cancelled)?, None)
    };
    let duration_ms = match info.duration {
        Some(duration) if container != "mpc8" => (duration * 1000.0) as u64,
        _ => measured_duration(file, key, container, &info, cancelled, &mut samples)?,
    };
    let format = match container {
        "asf" => "WMA".into(),
        "xwma" => "xWMA".into(),
        "mpc8" => "MPC".into(),
        "iff" => "DFF".into(),
        other => other.to_ascii_uppercase(),
    };
    Ok((
        AudioMetadata {
            duration_ms,
            sample_rate: info.rate,
            channels: info.channels,
            format,
        },
        samples,
    ))
}

// The Musepack SV8 demuxer counts only full blocks. Keep the measured
// duration including the final partial block after the PCM has been evicted.
fn measured_duration(
    file: File,
    expected: Revision,
    container: &'static str,
    info: &Probe,
    cancelled: &AtomicBool,
    samples: &mut Option<PreparedWaveform>,
) -> Result<u64, String> {
    use crate::{file_source::FileSource, preview_cache::Cache};
    static DURATIONS: Cache<(&'static str, u32, u16), u64> = Cache::new(1024);
    let source = FileSource::capture_file(&file)?;
    if revision(&file)? != expected {
        return Err("Audio source changed while reading its header".into());
    }
    let measure = || {
        let pcm = match samples {
            Some(pcm) => pcm,
            None => samples.insert(PreparedWaveform(prepared_snapshot(
                file, container, cancelled,
            )?)),
        };
        let frames = (pcm.0.len() - PCM_WAV_HEADER_LEN) as u64 / (u64::from(info.channels) * 4);
        Ok(frames * 1000 / u64::from(info.rate))
    };
    if source.check().is_err() {
        return measure(); // An unlinked input can still be read through its handle.
    }
    let key = (container, info.rate, info.channels);
    let duration = DURATIONS.load(&source, key, cancelled, || {
        Ok((measure()?, size_of::<u64>()))
    })?;
    Ok(*duration)
}

fn prepare(
    file: &File,
    container: &'static str,
    cancelled: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let info = probe(file, container, cancelled)?;
    let output = crate::media_backend::decode_audio_request(info.demuxer)
        .preview_worker()
        .arg_owned_content_file(file.try_clone().map_err(|error| error.to_string())?)
        .map_err(|error| error.to_string())?
        .timeout(Duration::from_secs(30))
        .max_output_bytes(MAX_PCM)
        .run_cancellable(cancelled)
        .map_err(|e| e.to_string())?;
    if output.stdout_truncated {
        return Err("Decoded audio exceeds the 256 MiB source budget".into());
    }
    if !output.status.success() {
        return Err(format!(
            "Audio decoding failed: {}",
            output.stderr_lossy().chars().take(512).collect::<String>()
        ));
    }
    pcm_wav(output.stdout, 0, info.rate, info.channels)
}
fn pcm_wav(mut pcm: Vec<u8>, prefix: usize, rate: u32, channels: u16) -> Result<Vec<u8>, String> {
    let align = channels * 4;
    let length = pcm.len().saturating_sub(prefix);
    if length == 0 || !length.is_multiple_of(align as usize) || length > MAX_PCM {
        return Err("Invalid or oversized float PCM output".into());
    }
    let length = length as u32;
    let mut header = Vec::with_capacity(PCM_WAV_HEADER_LEN);
    header.extend_from_slice(b"RIFF");
    header.extend_from_slice(&(length + 48).to_le_bytes());
    header.extend_from_slice(b"WAVEfmt ");
    header.extend_from_slice(&16u32.to_le_bytes());
    header.extend_from_slice(&3u16.to_le_bytes());
    header.extend_from_slice(&channels.to_le_bytes());
    header.extend_from_slice(&rate.to_le_bytes());
    header.extend_from_slice(&(rate * u32::from(align)).to_le_bytes());
    header.extend_from_slice(&align.to_le_bytes());
    header.extend_from_slice(&32u16.to_le_bytes());
    header.extend_from_slice(b"fact");
    header.extend_from_slice(&4u32.to_le_bytes());
    header.extend_from_slice(&(length / u32::from(align)).to_le_bytes());
    header.extend_from_slice(b"data");
    header.extend_from_slice(&length.to_le_bytes());
    pcm.splice(..prefix, header);
    Ok(pcm)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    static TEST_CACHE: Mutex<()> = Mutex::new(());
    fn path(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/audio")
            .join(name)
    }
    #[test]
    fn native_ncw_uses_the_shared_snapshot_cache_from_any_descriptor_position() {
        let _cache = TEST_CACHE.lock().unwrap();
        let values = vec![16384i32; 22050 * 2];
        let bytes = ::ncw::encode_pcm(
            &values,
            ::ncw::PcmSpec {
                channels: 1,
                bits_per_sample: 16,
                sample_rate: 22050,
            },
            ::ncw::StereoMode::Direct,
        )
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("owned.NCW");
        let mut file = std::fs::File::create_new(&path).unwrap();
        file.write_all(&bytes).unwrap();
        drop(file);
        let mut file = std::fs::File::open(&path).unwrap();
        file.seek(SeekFrom::End(0)).unwrap();
        let first = from_file(file, &AtomicBool::new(false)).unwrap();
        let second = open_audio_input(&path, &AtomicBool::new(false)).unwrap();
        assert!(Arc::ptr_eq(
            first.decoded.as_ref().unwrap(),
            second.decoded.as_ref().unwrap()
        ));
        let metadata = super::super::read_audio_metadata(&path).unwrap();
        assert_eq!(metadata.format, "NCW");
        assert_eq!(metadata.duration_ms, 2000);
        assert!(super::super::is_audio_path(&path));
        assert!(needs_audio_preparation(&path));
        assert!(from_file(std::fs::File::open(&path).unwrap(), &AtomicBool::new(true)).is_err());
    }
    #[test]
    fn float_wav_snapshots_are_seekable_shared_and_keep_channel_metadata() {
        let _cache = TEST_CACHE.lock().unwrap();
        let cancel = AtomicBool::new(false);
        for (name, channels, rate) in [
            ("tones.wma", 2, 44100),
            ("mono.wma", 1, 22050),
            ("tones.xwma", 2, 44100),
            ("mono.xwma", 1, 22050),
        ] {
            let path = path(name);
            let original = std::fs::read(&path).unwrap();
            let metadata = read_prepared_audio_metadata(&path, &cancel).unwrap();
            assert_eq!((metadata.channels, metadata.sample_rate), (channels, rate));
            let mut first = open_audio_input(&path, &cancel).unwrap();
            let mut second = open_audio_input(&path, &cancel).unwrap();
            assert!(Arc::ptr_eq(
                first.decoded.as_ref().unwrap(),
                second.decoded.as_ref().unwrap()
            ));
            first.stream.seek(SeekFrom::Start(80)).unwrap();
            let mut magic = [0u8; 4];
            second.stream.read_exact(&mut magic).unwrap();
            assert_eq!(&magic, b"RIFF");
            first.stream.seek(SeekFrom::Start(0)).unwrap();
            let format = symphonia::default::get_probe()
                .format(
                    &symphonia::core::probe::Hint::new(),
                    symphonia::core::io::MediaSourceStream::new(first.stream, Default::default()),
                    &Default::default(),
                    &Default::default(),
                )
                .unwrap()
                .format;
            let params = &format.default_track().unwrap().codec_params;
            assert_eq!(params.sample_rate, Some(rate));
            assert_eq!(params.channels.unwrap().count(), channels as usize);
            assert_eq!(std::fs::read(&path).unwrap(), original);
        }
    }
    #[test]
    fn replaced_sources_cannot_reuse_the_previous_pcm_snapshot() {
        let _cache = TEST_CACHE.lock().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("same.wma");
        let cancel = AtomicBool::new(false);
        std::fs::copy(path("tones.wma"), &file).unwrap();
        let first = open_audio_input(&file, &cancel).unwrap();
        std::fs::rename(&file, directory.path().join("old.wma")).unwrap();
        std::fs::copy(path("mono.wma"), &file).unwrap();
        let second = open_audio_input(&file, &cancel).unwrap();
        assert!(!Arc::ptr_eq(
            first.decoded.as_ref().unwrap(),
            second.decoded.as_ref().unwrap()
        ));
        assert!(open_audio_input(&file, &AtomicBool::new(true)).is_err());
        assert!(open_audio_input(Path::new("/proc/cpuinfo"), &cancel).is_err());
    }
    #[test]
    fn oversized_inputs_and_disguised_playlists_do_not_enter_a_decoder() {
        let directory = tempfile::tempdir().unwrap();
        let large = directory.path().join("large.wma");
        let mut file = File::create(&large).unwrap();
        std::io::Write::write_all(&mut file, ASF).unwrap();
        file.set_len(512 * 1024 * 1024 + 1).unwrap();
        assert!(
            open_audio_input(&large, &AtomicBool::new(false))
                .err()
                .unwrap()
                .contains("512 MiB")
        );
        let playlist = directory.path().join("playlist.wma");
        std::fs::write(&playlist, b"#EXTM3U\nhttp://example.invalid/music\n").unwrap();
        assert!(read_prepared_audio_metadata(&playlist, &AtomicBool::new(false)).is_err());
    }
    #[test]
    fn xwma_signature_selects_a_restricted_demuxer_and_enters_shared_analysis() {
        assert!(super::super::is_audio_path(Path::new("GAME.XWM")));
        assert!(needs_audio_preparation(Path::new("GAME.XWMA")));
        assert!(needs_audio_preparation(Path::new("GAME.XWM")));
        assert_eq!(container_format(b"RIFF0000XWMA0000"), Some("xwma"));
        assert_eq!(container_format(ASF), Some("asf"));
        assert!(container_format(b"RIFF0000WAVE0000").is_none());
        let analysis =
            super::super::compute_audio_analysis_progressive(&path("tones.xwma"), 120, |_| {})
                .unwrap();
        assert!(analysis.decoded_source.is_some());
        assert_eq!((analysis.channels, analysis.sample_rate), (2, 44100));
        assert!((3900..4300).contains(&analysis.duration_ms));
        assert!(analysis.ch1_samples.iter().any(|value| value.abs() > 0.2));
        let directory = tempfile::tempdir().unwrap();
        let playlist = directory.path().join("fake.xwma");
        std::fs::write(&playlist, b"#EXTM3U\nhttp://example.invalid/audio\n").unwrap();
        assert!(read_prepared_audio_metadata(&playlist, &AtomicBool::new(false)).is_err());
    }
    #[test]
    #[ignore = "set LITTLE_CLIP_XWMA_REFERENCE to an ordinary RIFF xWMA reference file"]
    fn standard_xwma_without_codec_extradata_uses_the_same_guarded_bridge() {
        let path = std::path::PathBuf::from(
            std::env::var_os("LITTLE_CLIP_XWMA_REFERENCE").expect("reference file path"),
        );
        let info = read_prepared_audio_metadata(&path, &AtomicBool::new(false)).unwrap();
        assert!(info.duration_ms > 0);
        assert_eq!(info.format, "xWMA");
        let source = open_audio_input(&path, &AtomicBool::new(false)).unwrap();
        assert!(source.decoded.unwrap().len() > 1000);
    }
    #[test]
    fn prepared_audio_flows_through_full_analysis_and_preview_waveforms() {
        let _cache = TEST_CACHE.lock().unwrap();
        let path = path("tones.wma");
        let analysis =
            super::super::compute_audio_analysis_progressive(&path, 120, |_| {}).unwrap();
        assert_eq!((analysis.channels, analysis.sample_rate), (2, 44100));
        assert!(analysis.decoded_source.is_some());
        assert!((3900..4300).contains(&analysis.duration_ms));
        assert!(analysis.ch1_samples.iter().any(|value| value.abs() > 0.2));
        let file = crate::kernel_interface::open_content(&path, true).unwrap();
        let (peaks, colors) = super::super::compute_preview_waveform(
            file,
            &path,
            4.0,
            100,
            None,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(peaks.len(), 100);
        assert_eq!(colors.len(), 100);
        assert!(peaks.iter().any(|p| *p > 0.2));
    }

    #[test]
    fn combined_waveforms_match_separate_decoding_after_pcm_eviction() {
        use super::super::{AudioHeader, compute_preview_waveform};
        let _cache = TEST_CACHE.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let token = AtomicBool::new(false);
        for name in ["tones.mpc", "mono.wma", "synthetic.it", "tones.dsf"] {
            let clip = dir.path().join(name);
            std::fs::copy(path(name), &clip).unwrap();
            let (header, samples) = AudioHeader::for_waveform(&clip, &token).unwrap();
            let samples = samples.unwrap_or_else(|| panic!("no combined result for {name}"));
            let meta = header.metadata().unwrap();
            let duration = meta.duration_ms as f32 / 1000.0;
            let file = File::open(&clip).unwrap();
            let key = revision(&file).unwrap();
            cache()
                .lock()
                .unwrap()
                .retain(|entry| entry.revision != key);
            let (warm, second) = AudioHeader::for_waveform(&clip, &token).unwrap();
            assert_eq!(warm.metadata(), Some(meta));
            assert!(second.is_none() && cached(key).is_none());
            let actual = samples.summarize(duration, 512, &token).unwrap();
            let reference =
                compute_preview_waveform(file, &clip, duration, 512, None, &token).unwrap();
            assert_eq!(actual, reference, "combined waveform changed for {name}");
        }
    }

    #[test]
    fn metadata_only_does_not_decode_and_replacement_cannot_reuse_prepared_audio() {
        use super::super::AudioHeader;
        let _cache = TEST_CACHE.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("preview.wma");
        let token = AtomicBool::new(false);
        std::fs::copy(path("mono.wma"), &clip).unwrap();
        let header = AudioHeader::read(&clip, &token).unwrap();
        assert_eq!(header.metadata().unwrap().channels, 1);
        assert!(cached(revision(&File::open(&clip).unwrap()).unwrap()).is_none());
        let replacement = dir.path().join("stereo.wma");
        std::fs::copy(path("tones.wma"), &replacement).unwrap();
        std::fs::rename(replacement, &clip).unwrap();
        let (header, samples) = AudioHeader::for_waveform(&clip, &token).unwrap();
        assert_eq!(header.metadata().unwrap().channels, 2);
        assert!(samples.unwrap().summarize(2.0, 512, &true.into()).is_err());
        assert!(AudioHeader::for_waveform(&clip, &true.into()).is_err());
    }

    #[test]
    fn measured_duration_survives_pcm_eviction_but_not_source_replacement() {
        let _cache = TEST_CACHE.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("preview.mpc");
        std::fs::copy(path("tones.mpc"), &clip).unwrap();
        let token = AtomicBool::new(false);
        let first = read_prepared_audio_metadata(&clip, &token).unwrap();
        let key = revision(&File::open(&clip).unwrap()).unwrap();
        cache().lock().unwrap().retain(|e| e.revision != key);
        let second = read_prepared_audio_metadata(&clip, &token).unwrap();
        assert_eq!(first.duration_ms, second.duration_ms);
        assert!(cached(key).is_none());
        assert!(read_prepared_audio_metadata(&clip, &true.into()).is_err());
        std::fs::write(&clip, b"MPCK").unwrap();
        assert!(read_prepared_audio_metadata(&clip, &token).is_err());
    }

    #[test]
    fn legacy_and_dsd_audio_share_waveforms_metadata_and_seekable_pcm() {
        let _cache = TEST_CACHE.lock().unwrap();
        let cancelled = AtomicBool::new(false);
        // Original 440 Hz and 670 Hz sine tones. AC-3, AU, TTA and WavPack
        // were encoded with FFmpeg, APE with Monkey's Audio 12.95 and SV8
        // with mpcenc 1.30.1. DSF/DFF use synthesized pulse-density modulation.
        // AMR and DTS are generated 440 Hz test tones encoded with FFmpeg.
        for (extension, rate, channels) in [
            ("ac3", 48_000, 2),
            ("amr", 8_000, 1),
            ("dts", 48_000, 1),
            ("ape", 44_100, 2),
            ("mpc", 44_100, 2),
            ("tta", 44_100, 2),
            ("wv", 44_100, 2),
            ("au", 22_050, 1),
            ("dsf", 352_800, 2),
            ("dff", 352_800, 2),
        ] {
            let path = path(&format!("tones.{extension}"));
            assert!(is_audio_file(&path, &cancelled));
            let metadata = read_prepared_audio_metadata(&path, &cancelled)
                .unwrap_or_else(|error| panic!("{extension}: {error}"));
            assert_eq!(metadata.format, extension.to_ascii_uppercase());
            assert_eq!((metadata.sample_rate, metadata.channels), (rate, channels));
            assert!((50..300).contains(&metadata.duration_ms));
            let analysis = super::super::compute_audio_analysis_progressive(&path, 120, |_| {})
                .unwrap_or_else(|| panic!("{extension}: missing analysis"));
            assert!(analysis.decoded_source.is_some());
            assert_eq!((analysis.sample_rate, analysis.channels), (rate, channels));
            if extension == "mpc" {
                assert_eq!(metadata.duration_ms, analysis.duration_ms);
            }
            let file = crate::kernel_interface::open_content(&path, true).unwrap();
            let (peaks, colors) = super::super::compute_preview_waveform(
                file,
                &path,
                metadata.duration_ms as f32 / 1000.0,
                120,
                None,
                &cancelled,
            )
            .unwrap_or_else(|error| panic!("{extension}: {error}"));
            assert_eq!(peaks.len(), colors.len());
            assert!(peaks.iter().any(|peak| *peak > 0.1), "{extension}");
            assert!(matches!(
                crate::item::ClipItem::from_single_file(&path).payload,
                crate::item::ClipPayload::AudioRef { .. }
            ));
        }
    }

    #[test]
    fn ambiguous_audio_requires_its_own_valid_header() {
        let dir = tempfile::tempdir().unwrap();
        let stop = AtomicBool::new(false);
        let sample = dir.path().join("sample.SND");
        std::fs::copy(path("tones.au"), &sample).unwrap();
        let file = crate::kernel_interface::open_content(&sample, true).unwrap();
        assert!(is_audio_input(&sample, &file));
        assert!(is_audio_file(&sample, &stop));
        assert!(!is_audio_file(&sample, &true.into()));
        assert_eq!(
            read_prepared_audio_metadata(&sample, &stop).unwrap().format,
            "AU"
        );
        assert!(open_tool_audio_input(&sample, &stop).unwrap().prepared_wav);
        assert!(matches!(
            crate::item::ClipItem::from_text(sample.to_str().unwrap()).payload,
            crate::item::ClipPayload::AudioRef { .. }
        ));

        for (name, bytes) in [
            ("board.dts", b"/dts-v1/;\n/ {};" as &[u8]),
            ("truncated.dts", b"\x7f\xfe\x80\x01"),
            ("akai.snd", b"\x01\x04SYNTH SAMPLE\0\xff"),
            ("truncated.snd", b".snd"),
            ("unrelated.snd", b"#!AMR\n"),
        ] {
            let source = dir.path().join(name);
            std::fs::write(&source, bytes).unwrap();
            assert!(!is_audio_file(&source, &stop), "{name}");
            assert!(
                read_prepared_audio_metadata(&source, &stop).is_err(),
                "{name}"
            );
            assert!(open_audio_input(&source, &stop).is_err(), "{name}");
            assert!(!matches!(
                crate::item::ClipItem::from_text(source.to_str().unwrap()).payload,
                crate::item::ClipPayload::AudioRef { .. }
            ));
        }
    }

    #[test]
    fn legacy_audio_uses_pinned_container_signatures() {
        assert_eq!(container_format(b"MAC \x96\x0f"), Some("ape"));
        assert_eq!(container_format(b"MP+\x07"), Some("mpc"));
        assert_eq!(container_format(b"MPCK"), Some("mpc8"));
        assert_eq!(container_format(b"FRM8\0\0\0\0\0\0\0\0ILBM"), None);
        assert_eq!(container_format(b"\x0b\x77\0\0\xff\xff"), None);
        for name in ["track.APE", "track.MPC"] {
            assert!(super::super::is_audio_path(Path::new(name)));
        }
        for name in ["board.dts", "sample.snd", "track.wvc"] {
            assert!(!super::super::is_audio_path(Path::new(name)));
        }

        let dir = tempfile::tempdir().unwrap();
        let tagged = dir.path().join("tagged.tta");
        let mut bytes = b"ID3\x04\0\0\0\0\0\0".to_vec();
        bytes.extend(std::fs::read(path("tones.tta")).unwrap());
        std::fs::write(&tagged, &bytes).unwrap();
        let cancelled = AtomicBool::new(false);
        assert!(
            open_audio_input(&tagged, &cancelled)
                .unwrap()
                .decoded
                .is_some()
        );

        let fake = dir.path().join("playlist.dff");
        std::fs::write(&fake, b"#EXTM3U\nhttp://example.invalid/audio\n").unwrap();
        assert!(read_prepared_audio_metadata(&fake, &cancelled).is_err());
        assert!(open_tool_audio_input(&fake, &cancelled).is_err());
    }

    #[test]
    fn tracker_modules_render_original_synthetic_samples_in_the_media_worker() {
        let _cache = TEST_CACHE.lock().unwrap();
        let cancelled = AtomicBool::new(false);
        // Each fixture contains an original one-note pattern and a synthesized sine sample.
        for extension in ["mod", "xm", "s3m", "it"] {
            let path = path(&format!("synthetic.{extension}"));
            assert!(super::super::is_audio_path(&path));
            let tracker = super::super::read_tracker_metadata(&path).unwrap();
            assert_eq!(tracker.patterns, 1);
            assert_eq!(tracker.instruments + tracker.samples.unwrap_or(0), 1);
            let metadata = read_prepared_audio_metadata(&path, &cancelled).unwrap();
            assert_eq!(metadata.format, extension.to_ascii_uppercase());
            assert_eq!((metadata.sample_rate, metadata.channels), (48_000, 2));
            assert!((7600..7800).contains(&metadata.duration_ms));
            let file = crate::kernel_interface::open_content(&path, true).unwrap();
            let (peaks, _) = super::super::compute_preview_waveform(
                file,
                &path,
                metadata.duration_ms as f32 / 1000.0,
                128,
                None,
                &cancelled,
            )
            .unwrap();
            assert!(peaks.iter().any(|peak| *peak > 0.1), "{extension}");
        }
        assert!(!super::super::is_audio_path(Path::new("go.mod")));
    }
}
