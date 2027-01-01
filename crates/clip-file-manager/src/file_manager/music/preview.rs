//! Visible music cards retain small summaries, never a per-row Audio Studio or PCM buffer.
use super::super::media::PreviewData as Data;
use crate::{
    file_source::{FileSource, ReadCheck},
    icons::Icon,
};
use little_clip_core::audio::{AudioHeader, AudioMetadata, PreparedWaveform};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;

pub(in crate::file_manager) use super::super::media::MusicMetadata as Metadata;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum View {
    Waveform,
    Spectrum,
    Dadaspec(u32),
}

impl View {
    fn read_header(
        self,
        path: &Path,
        cancel: &AtomicBool,
    ) -> Result<(AudioHeader, Option<PreparedWaveform>), String> {
        match self {
            Self::Waveform => AudioHeader::for_waveform(path, cancel),
            _ => Ok((AudioHeader::read(path, cancel)?, None)),
        }
    }
}

pub(in crate::file_manager) fn load(path: &Path, spectrum: bool, cancelled: &AtomicBool) -> Data {
    let view = if spectrum {
        View::Spectrum
    } else {
        View::Waveform
    };
    load_visualization(path, view, cancelled, None)
}

pub(in crate::file_manager) fn load_waveform(
    path: &Path,
    cancelled: &AtomicBool,
    progress: SyncSender<Data>,
) -> Data {
    load_visualization(path, View::Waveform, cancelled, Some(progress))
}

// A short initial pass for native tracks when the visible queue fills.
// The later details pass picks up the same revision-keyed visualization.
pub(in crate::file_manager) fn load_peaks(path: &Path, cancel: &AtomicBool) -> Data {
    let attempt = || {
        let (input, source) = ReadCheck::default().open(path, None, cancel)?;
        let header = AudioHeader::read(path, cancel)?;
        let audio = header.metadata();
        let duration = basic_metadata(path, audio).duration;
        let visual = visualization(path, &source, duration, View::Waveform, None, cancel)?;
        verify_source(&input, path, &source, cancel)?;
        Ok::<_, String>(visual.waveform(path, audio))
    };
    attempt().unwrap_or_else(|_| load(path, false, cancel))
}
pub(in crate::file_manager) fn load_dadaspec(
    path: &Path,
    width: u32,
    cancelled: &AtomicBool,
) -> Data {
    load_visualization(path, View::Dadaspec(width), cancelled, None)
}

fn verify_source(
    input: &std::fs::File,
    path: &Path,
    source: &FileSource,
    cancelled: &AtomicBool,
) -> Result<(), String> {
    if cancelled.load(Ordering::Relaxed) {
        return Err("Music preview cancelled".into());
    }
    source.check_file(input)?;
    if FileSource::capture(path)? != *source {
        return Err("Music path changed while preparing its preview".into());
    }
    Ok(())
}

fn track_details(
    path: &Path,
    header: AudioHeader,
    metadata: Metadata,
    cancelled: &AtomicBool,
) -> (Metadata, Option<little_clip_core::ImageThumbnail>) {
    let (metadata, attached, _) = probe_metadata(path, metadata, cancelled);
    let cover = header
        .into_cover(cancelled)
        .ok()
        .flatten()
        .or_else(|| super::super::media::media_frame(path, attached?, 0, cancelled));
    (metadata, cover)
}

fn load_visualization(
    path: &Path,
    view: View,
    cancelled: &AtomicBool,
    progress: Option<SyncSender<Data>>,
) -> Data {
    let mut data = Data::new(
        super::super::display_path(path),
        "Music".into(),
        Icon::Audio,
    );
    let result: Result<(), String> = (|| {
        let (input, source) = ReadCheck::default().open(path, None, cancelled)?;
        let (header, prepared) = view.read_header(path, cancelled)?;
        let metadata = basic_metadata(path, header.metadata());
        let interim = progress.map(|tx| (tx, header.metadata().cloned()));
        let duration = metadata.duration;
        let ((mut metadata, image), result) = std::thread::scope(|scope| {
            let details = scope.spawn(move || track_details(path, header, metadata, cancelled));
            let result = visualization(path, &source, duration, view, prepared, cancelled);
            if let (Some((tx, basic)), Ok(visual)) = (interim, &result)
                && !visual.peaks.is_empty()
                && !details.is_finished()
            {
                verify_source(&input, path, &source, cancelled)?;
                let _ = tx.try_send(visual.waveform(path, basic.as_ref()));
            }
            details
                .join()
                .map(|details| (details, result))
                .map_err(|_| "Music details worker failed".to_owned())
        })?;
        let detail = technical_details(path, &metadata, cancelled);
        verify_source(&input, path, &source, cancelled)?;
        metadata.source = Some(source);
        data.title = metadata.title.clone();
        data.detail = detail;
        data.image = image;
        data.music = Some(metadata);
        result?.apply(&mut data);
        Ok(())
    })();
    if let Err(error) = result {
        data.detail = format!("{}\n\nMusic preview unavailable: {error}", data.detail);
    }
    data
}

#[derive(Default)]
struct Visual {
    peaks: Vec<f32>,
    colors: Vec<[u8; 3]>,
    image: Option<little_clip_core::ImageThumbnail>,
}

impl Visual {
    // Only the final checked duration and source enable range interaction.
    fn waveform(&self, path: &Path, audio: Option<&AudioMetadata>) -> Data {
        let metadata = basic_metadata(path, audio);
        let mut wave = Data::new(metadata.title.clone(), "Music".into(), Icon::Audio);
        wave.music = Some(metadata);
        self.apply(&mut wave);
        wave
    }

    fn apply(&self, data: &mut Data) {
        data.spectrum = self.image.clone();
        data.waveform = self.peaks.clone();
        data.waveform_colors = self.colors.clone();
    }
}

fn visualization(
    path: &Path,
    source: &FileSource,
    duration: f32,
    view: View,
    prepared: Option<PreparedWaveform>,
    cancel: &AtomicBool,
) -> Result<std::sync::Arc<Visual>, String> {
    use little_clip_core::preview_cache::Cache;
    static VISUALS: Cache<(u32, View), Visual> = Cache::new(12 << 20);
    VISUALS.load(source, (duration.to_bits(), view), cancel, || {
        let mut visual = Visual::default();
        match view {
            View::Dadaspec(width) => {
                visual.image = Some(little_clip_core::audio::dadaspec::render_file(
                    super::audio_file(path)?,
                    path,
                    0.0,
                    duration as f64,
                    width,
                    60,
                    cancel,
                )?);
            }
            View::Spectrum => {
                visual.image = Some(super::spectrum::render(path, duration, cancel)?);
            }
            View::Waveform => {
                (visual.peaks, visual.colors) = match prepared {
                    Some(samples) => samples.summarize(duration, 512, cancel)?,
                    None => waveform(path, duration, 512, None, cancel)?,
                };
            }
        }
        let bytes = visual.peaks.capacity() * size_of::<f32>()
            + visual.colors.capacity() * size_of::<[u8; 3]>()
            + visual
                .image
                .as_ref()
                .map_or(0, |img| img.premultiplied_rgba.capacity());
        Ok((visual, bytes))
    })
}

/// Keep extra tags in the background reader only. The visible strip retains
/// its compact metadata, independent of the listing's column selection.
pub(in crate::file_manager) fn inventory(
    path: &Path,
    cancelled: &AtomicBool,
) -> (Metadata, Option<serde_json::Value>) {
    let audio = little_clip_core::audio::read_audio_metadata_cancellable(path, cancelled);
    let (summary, _, probe) = probe_metadata(path, basic_metadata(path, audio.as_ref()), cancelled);
    (summary, probe)
}

fn basic_metadata(path: &Path, audio: Option<&AudioMetadata>) -> Metadata {
    let mut metadata = Metadata {
        title: path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
        ..Default::default()
    };
    if let Some(audio) = audio {
        metadata.duration = audio.duration_ms as f32 / 1000.0;
        metadata.sample_rate = (audio.sample_rate > 0).then_some(audio.sample_rate);
        metadata.channels = (audio.channels > 0).then_some(audio.channels);
    }
    metadata
}

fn probe_metadata(
    path: &Path,
    mut metadata: Metadata,
    cancelled: &AtomicBool,
) -> (Metadata, Option<usize>, Option<serde_json::Value>) {
    let mut cover = None;
    if cancelled.load(Ordering::Acquire) || plain_pcm_wave(path, &mut metadata).is_some() {
        return (metadata, None, None);
    }
    let probe = little_clip_core::audio::inspect_audio_streams(path, cancelled).ok();
    if let Some(value) = &probe {
        cover = value["streams"].as_array().and_then(|streams| {
            streams
                .iter()
                .filter(|stream| stream["codec_type"] == "video")
                .position(|stream| stream["disposition"]["attached_pic"] == 1)
        });
        let format = &value["format"];
        metadata.bit_rate = json_u64(&format["bit_rate"]);
        if (metadata.duration == 0.0 || !little_clip_core::audio::needs_audio_preparation(path))
            && let Some(duration) = format["duration"]
                .as_str()
                .and_then(|n| n.parse::<f32>().ok())
                .filter(|n| n.is_finite() && *n > 0.0)
        {
            metadata.duration = duration;
        }
        for (key, output) in [
            ("title", &mut metadata.title),
            ("artist", &mut metadata.artist),
            ("album", &mut metadata.album),
            ("genre", &mut metadata.genre),
        ] {
            if let Some(tag) = json_text(&format["tags"], key) {
                *output = tag.chars().take(512).collect();
            }
        }
        if let Some(stream) = value["streams"].as_array().and_then(|streams| {
            streams
                .iter()
                .find(|stream| stream["codec_type"].as_str() == Some("audio"))
        }) {
            metadata.codec = stream["codec_name"].as_str().map(str::to_owned);
            metadata.profile = stream["profile"].as_str().map(str::to_owned);
            metadata.channel_layout = stream["channel_layout"].as_str().map(str::to_owned);
            metadata.sample_format = stream["sample_fmt"].as_str().map(str::to_owned);
            metadata.channels = json_u64(&stream["channels"]).and_then(|n| n.try_into().ok());
            if let Some(sample_rate) =
                json_u64(&stream["sample_rate"]).and_then(|n| n.try_into().ok())
            {
                metadata.sample_rate = Some(sample_rate);
            }
            metadata.bit_rate =
                json_u64(&stream["bit_rate"]).or_else(|| json_u64(&format["bit_rate"]));
            metadata.bit_depth = ["bits_per_raw_sample", "bits_per_sample"]
                .into_iter()
                .find_map(|key| json_u64(&stream[key]).and_then(|bits| bits.try_into().ok()));
            metadata.encoder_settings = ["encoder_settings", "encoder"]
                .into_iter()
                .find_map(|key| json_text(&stream["tags"], key));
            metadata.bitrate_mode = json_text(&stream["tags"], "bitrate_mode")
                .or_else(|| json_text(&format["tags"], "bitrate_mode"));
        }
        if metadata.encoder_settings.is_none() {
            metadata.encoder_settings = ["encoder_settings", "encoder"]
                .into_iter()
                .find_map(|key| json_text(&format["tags"], key));
        }
    }
    (metadata, cover, probe)
}

// Only the canonical PCM layout proves there is no space for tags, cover
// art, extra streams or a channel mask. Leave all other files to the probe.
fn plain_pcm_wave(path: &Path, metadata: &mut Metadata) -> Option<()> {
    use std::io::Read;
    let extension = path.extension()?.to_str()?;
    if !extension.eq_ignore_ascii_case("wav") && !extension.eq_ignore_ascii_case("wave") {
        return None;
    }
    let mut file = crate::file_source::open_regular_file(path, true).ok()?;
    let mut bytes = [0; 44];
    file.read_exact(&mut bytes).ok()?;
    let len = pcm_payload_length(&bytes, file.metadata().ok()?.len())?;
    set_pcm_format(metadata, &bytes, len)
}

fn pcm_payload_length(header: &[u8; 44], file_size: u64) -> Option<u32> {
    let size = u32::from_le_bytes(header[4..8].try_into().ok()?);
    let len = u32::from_le_bytes(header[40..44].try_into().ok()?);
    // The fmt chunk must be exactly 16 bytes long, with format tag 1.
    (&header[..4] == b"RIFF"
        && &header[8..22] == b"WAVEfmt \x10\0\0\0\x01\0"
        && &header[36..40] == b"data"
        && len > 0
        && size == len.checked_add(36)?
        && file_size == u64::from(len) + 44)
        .then_some(len)
}

fn set_pcm_format(metadata: &mut Metadata, header: &[u8; 44], len: u32) -> Option<()> {
    let word = |i: usize| u16::from_le_bytes([header[i], header[i + 1]]);
    let dword = |i: usize| u32::from(word(i)) | u32::from(word(i + 2)) << 16;
    let bits = word(34);
    let (codec, format) = match bits {
        8 => ("pcm_u8", "u8"),
        16 => ("pcm_s16le", "s16"),
        24 => ("pcm_s24le", "s32"),
        32 => ("pcm_s32le", "s32"),
        _ => return None,
    };
    let (Some(channels @ (1 | 2)), Some(sample_rate)) = (metadata.channels, metadata.sample_rate)
    else {
        return None;
    };
    let align = channels * (bits / 8);
    let rate = sample_rate.checked_mul(u32::from(align))?;
    if rate == 0
        || (channels, sample_rate, rate, align) != (word(22), dword(24), dword(28), word(32))
        || !len.is_multiple_of(u32::from(align))
    {
        return None;
    }
    metadata.bit_rate = Some(8 * u64::from(rate));
    metadata.duration = len as f32 / rate as f32;
    metadata.bit_depth = Some(bits);
    metadata.codec = Some(codec.into());
    metadata.sample_format = Some(format.into());
    Some(())
}

use super::super::media::video_details::positive_integer as json_u64;

fn json_text(object: &serde_json::Value, key: &str) -> Option<String> {
    object
        .as_object()?
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(key))
        .and_then(|(_, value)| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn audio_heading(path: &Path, metadata: &Metadata) -> String {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("audio")
        .to_ascii_uppercase();
    let codec = metadata.codec.as_deref().map_or_else(
        || extension.clone(),
        |codec| match codec {
            "mp3" => "MP3 (MPEG Audio Layer III)".to_owned(),
            "aac" => "AAC".to_owned(),
            "vorbis" => "Vorbis".to_owned(),
            "flac" => "FLAC".to_owned(),
            "alac" => "ALAC".to_owned(),
            "opus" => "Opus".to_owned(),
            "wmav2" => "Windows Media Audio 2".to_owned(),
            codec if codec.starts_with("pcm_") => "PCM".to_owned(),
            codec => codec.to_ascii_uppercase(),
        },
    );
    let file_type = match extension.as_str() {
        "wave" => "WAVE",
        "aif" => "AIFF",
        "oga" => "OGA",
        _ => extension.as_str(),
    }
    .to_ascii_uppercase();
    match (extension.as_str(), codec.as_str()) {
        ("mp3", _) | ("flac", _) | ("aac", _) | ("opus", _) | ("alac", _) => codec,
        (_, codec) if codec == file_type => codec.to_owned(),
        _ => format!("{file_type} · {codec}"),
    }
}

fn technical_details(path: &Path, metadata: &Metadata, cancelled: &AtomicBool) -> String {
    let bitrate = metadata.bit_rate.map(|bit_rate| {
        let rate = if bit_rate >= 1_000_000 {
            format!("{:.2} Mb/s", bit_rate as f64 / 1_000_000.0)
        } else {
            format!("{} kb/s", (bit_rate + 500) / 1000)
        };
        match metadata.bitrate_mode.as_deref() {
            Some(mode) => format!("Bit rate: {rate} ({mode})"),
            None => format!("Bit rate: {rate}"),
        }
    });
    let layout = metadata.channels.map(|channels| {
        let channel_description = metadata.channel_layout.as_deref().map_or_else(
            || match channels {
                1 => "mono".to_owned(),
                2 => "stereo".to_owned(),
                _ => format!("{channels} channels"),
            },
            str::to_owned,
        );
        format!("{channel_description} ({channels} channels)")
    });
    let duration = (metadata.duration > 0.0).then(|| {
        let seconds = metadata.duration.round() as u64;
        format!("Duration: {}:{:02}", seconds / 60, seconds % 60)
    });
    [
        Some(audio_heading(path, metadata)),
        metadata
            .profile
            .as_deref()
            .filter(|profile| *profile != "unknown")
            .map(|profile| format!("Profile: {profile}")),
        metadata.bit_depth.map(|bits| format!("{bits}-bit")),
        bitrate,
        metadata.sample_rate.map(format_sample_rate),
        layout,
        duration,
        metadata
            .sample_format
            .as_ref()
            .map(|format| format!("Sample format: {format}")),
        metadata
            .encoder_settings
            .as_ref()
            .map(|encoder| format!("Encoder: {encoder}")),
        tracker_details(path, cancelled),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("\n")
}

fn tracker_details(path: &Path, cancelled: &AtomicBool) -> Option<String> {
    use std::fmt::Write;
    let module = little_clip_core::audio::read_tracker_metadata(path)?;
    let mut detail = format!(
        "{} patterns · {} instruments",
        module.patterns, module.instruments
    );
    if let Some(samples) = module.samples {
        let _ = write!(detail, " · {samples} samples");
    }
    let file = little_clip_core::kernel_interface::open_content(path, true).ok();
    let preview = file
        .as_ref()
        .and_then(|file| little_clip_core::audio::read_tracker_preview(file, cancelled));
    if let Some(preview) = preview {
        let first_pattern = preview.orders.first().and_then(|order| {
            preview
                .patterns
                .iter()
                .find(|pattern| pattern.index == *order)
        });
        if let Some(pattern) = first_pattern.or_else(|| preview.patterns.first()) {
            let _ = write!(
                detail,
                "\nPattern {} · first rows\n{}",
                pattern.index,
                pattern.grid(4, 4)
            );
        }
        for voice in preview
            .voices
            .iter()
            .filter(|voice| !voice.name.is_empty())
            .take(6)
        {
            let _ = write!(
                detail,
                "\n{} {:02X} · {}",
                voice.kind, voice.number, voice.name
            );
        }
    }
    Some(detail)
}

fn format_sample_rate(sample_rate: u32) -> String {
    if sample_rate.is_multiple_of(1000) {
        format!("{} kHz", sample_rate / 1000)
    } else {
        format!("{:.1} kHz", sample_rate as f32 / 1000.0)
    }
}

pub(in crate::file_manager) fn waveform(
    path: &Path,
    duration: f32,
    bars: usize,
    max_duration: Option<f32>,
    cancelled: &AtomicBool,
) -> Result<(Vec<f32>, Vec<[u8; 3]>), String> {
    little_clip_core::audio::compute_preview_waveform(
        super::audio_file(path)?,
        path,
        duration,
        bars,
        max_duration,
        cancelled,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_core::process::CommandRequest;
    use rodio::Source;
    use std::time::{Duration, Instant};
    /// Manual release benchmark; the fixture folder is supplied outside the repository.
    #[test]
    #[ignore]
    fn benchmark_music_preview_album() {
        let directory = std::env::var_os("FILES_WAVEFORM_BENCH_DIR")
            .expect("set FILES_WAVEFORM_BENCH_DIR to an album folder");
        let mut paths: Vec<_> = std::fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| little_clip_core::audio::is_audio_path(path))
            .collect();
        paths.sort();
        for round in 0..3 {
            let ctx = egui::Context::default();
            let mut cache = super::super::super::shelf::preview::Previews::default();
            let entries: Vec<_> = paths
                .iter()
                .map(|path| (uuid::Uuid::new_v4(), path))
                .collect();
            let started = Instant::now();
            loop {
                cache.poll(&ctx);
                for (id, path) in &entries {
                    if cache.needs(*id) {
                        cache.request(
                            *id,
                            super::super::super::shelf::preview::Source::Music(
                                (*path).clone(),
                                false,
                            ),
                        );
                    }
                }
                if entries.iter().all(|(id, _)| cache.get(*id).is_some()) {
                    break;
                }
                assert!(started.elapsed() < Duration::from_secs(120));
                std::thread::sleep(Duration::from_millis(16));
            }
            for (id, _) in &entries {
                assert!(!cache.get(*id).unwrap().data.waveform.is_empty());
            }
            println!(
                "CACHE round={round} album_ms={:.3}",
                started.elapsed().as_secs_f64() * 1000.0
            );
        }
        for round in 0..3 {
            for path in &paths {
                let started = Instant::now();
                let info = inventory(path, &AtomicBool::new(false)).0;
                let metadata_ms = started.elapsed().as_secs_f64() * 1000.0;
                let started = Instant::now();
                let _cover =
                    super::super::super::media::media_frame(path, 0, 0, &AtomicBool::new(false));
                let cover_ms = started.elapsed().as_secs_f64() * 1000.0;
                let started = Instant::now();
                let result = waveform(path, info.duration, 512, None, &AtomicBool::new(false));
                let wave_ms = started.elapsed().as_secs_f64() * 1000.0;
                assert!(result.is_ok(), "{}: {:?}", path.display(), result.err());
                println!(
                    "BENCH round={round} track={} duration_s={:.3} metadata_ms={metadata_ms:.3} cover_ms={cover_ms:.3} waveform_ms={wave_ms:.3} total_ms={:.3}",
                    path.file_name().unwrap().to_string_lossy(),
                    info.duration,
                    metadata_ms + cover_ms + wave_ms
                );
            }
        }
    }

    #[test]
    fn common_compressed_music_formats_decode_to_bounded_waveforms() {
        let (directory, source) =
            crate::audio_preview::test_support::generate_fixture_wav("formats", 0.3);
        for (extension, codec) in [("mp3", "libmp3lame"), ("ogg", "libvorbis"), ("m4a", "aac")] {
            let path = directory.path().join(format!("track.{extension}"));
            let output = CommandRequest::new("ffmpeg")
                .args(["-v", "error", "-i"])
                .arg(source.as_os_str())
                .args(["-ar", "44100", "-ac", "2", "-c:a", codec])
                .arg(path.as_os_str())
                .timeout(Duration::from_secs(5))
                .run()
                .unwrap();
            assert!(output.status.success(), "{}", output.stderr_lossy());
            let duration = inventory(&path, &AtomicBool::new(false)).0.duration;
            let mut decoder = super::super::decode_file(&path).unwrap();
            decoder
                .try_seek(Duration::from_secs_f32(duration * 0.5))
                .unwrap();
            let wave = waveform(&path, duration, 512, None, &AtomicBool::new(false))
                .unwrap_or_else(|error| panic!("{extension}: {error}"))
                .0;
            let spectrum = super::super::spectrum::render(&path, duration, &AtomicBool::new(false))
                .unwrap_or_else(|error| panic!("{extension} spectrum: {error}"));
            assert_eq!((spectrum.width, spectrum.height), (512, 64));
            assert!(
                spectrum
                    .premultiplied_rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|pixel| pixel[0] > 20)
            );
            assert_eq!(wave.len(), 512);
            assert!(
                wave.iter().any(|peak| *peak > 0.01),
                "{extension} must decode real samples"
            );
        }
    }
    #[test]
    fn dolby_digital_loads_as_a_music_strip_with_codec_details() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures/audio/tones.ac3");
        let data = load(&path, false, &AtomicBool::new(false));
        let music = data.music.as_ref().expect(&data.detail);
        assert_eq!(music.codec.as_deref(), Some("ac3"));
        assert_eq!((music.sample_rate, music.channels), (Some(48000), Some(2)));
        assert_eq!(data.waveform.len(), 512);
        assert!(data.waveform.iter().any(|peak| *peak > 0.1));
    }

    #[test]
    fn tracker_music_details_include_a_pattern_excerpt_and_named_instrument() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures/audio/synthetic.xm");
        let details = tracker_details(&path, &AtomicBool::new(false)).unwrap();
        assert!(details.contains("Pattern 0 · first rows"));
        assert!(details.contains("C-4 01"));
        assert!(details.contains("Instrument 01 · Sine wave"));
    }

    #[test]
    fn visualizations_reuse_waveforms_only_for_the_same_duration_and_source() {
        let (_dir, path) = crate::audio_preview::test_support::generate_fixture_wav("reuse", 1.0);
        let source = crate::file_source::FileSource::capture(&path).unwrap();
        let active = AtomicBool::new(false);
        let load = |duration| {
            super::visualization(&path, &source, duration, View::Waveform, None, &active)
        };
        let first = load(1.0).unwrap();
        assert!(std::sync::Arc::ptr_eq(&first, &load(1.0).unwrap()));
        assert!(!std::sync::Arc::ptr_eq(&first, &load(0.5).unwrap()));
        std::fs::write(&path, b"changed").unwrap();
        assert!(load(1.0).is_err());
    }
    #[test]
    fn music_waveforms_are_full_length_fixed_size_and_cancellable() {
        let (_dir, path) = crate::audio_preview::test_support::generate_fixture_wav("preview", 2.0);
        let peaks = waveform(&path, 2.0, 512, None, &AtomicBool::new(false))
            .unwrap()
            .0;
        assert_eq!(peaks.len(), 512);
        assert!(
            peaks
                .iter()
                .all(|p| p.is_finite() && (0.0..=1.0).contains(p))
        );
        assert!(peaks[..256].iter().any(|p| *p > 0.0));
        assert!(peaks[256..].iter().any(|p| *p > 0.0));
        assert!(super::waveform(&path, 2.0, 512, None, &AtomicBool::new(true)).is_err());
    }
    #[test]
    fn plain_pcm_skips_the_probe_only_when_no_chunks_can_be_missing() {
        use std::io::Write;
        let (_dir, path) = crate::audio_preview::test_support::generate_fixture_wav("plain", 1.0);
        let mut metadata = super::Metadata {
            sample_rate: Some(44100),
            channels: Some(2),
            ..Default::default()
        };
        super::plain_pcm_wave(&path, &mut metadata).unwrap();
        assert_eq!(metadata.bit_rate, Some(1411200));
        assert_eq!(metadata.duration, 1.);
        assert_eq!(metadata.sample_format.as_deref(), Some("s16"));
        assert_eq!(metadata.codec.as_deref(), Some("pcm_s16le"));
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[32] = 0;
        std::fs::write(&path, &bytes).unwrap();
        assert!(super::plain_pcm_wave(&path, &mut metadata).is_none());
        bytes[32] = 4;
        std::fs::write(&path, &bytes).unwrap();
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"LIST")
            .unwrap();
        assert!(super::plain_pcm_wave(&path, &mut metadata).is_none());
    }
    #[test]
    fn music_metadata_and_missing_cover_keep_playable_waveform_data() {
        let (_dir, path) =
            crate::audio_preview::test_support::generate_fixture_wav("metadata", 1.0);
        let data = load(&path, false, &AtomicBool::new(false));
        assert_eq!(data.waveform.len(), 512);
        let metadata = data.music.unwrap();
        assert!(metadata.title.contains("metadata"));
        assert!((metadata.duration - 1.0).abs() < 0.02);
        assert!(metadata.source.unwrap().check().is_ok());
        assert!(data.image.is_none());
    }
    #[test]
    fn dadaspec_uses_the_music_cache_texture_and_keeps_guarded_metadata() {
        let (_directory, path) =
            crate::audio_preview::test_support::generate_fixture_wav("dadaspec-preview", 0.4);
        let data = load_dadaspec(&path, 1024, &AtomicBool::new(false));
        let image = data.spectrum.as_ref().expect("native mel strip");
        assert_eq!((image.width, image.height), (1024, 60));
        assert!(data.waveform.is_empty());
        assert!(data.music.as_ref().unwrap().source.is_some());
        let cancelled = load_dadaspec(&path, 1024, &AtomicBool::new(true));
        assert!(cancelled.spectrum.is_none());
    }
}
