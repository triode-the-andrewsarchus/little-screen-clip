#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "Integration fixtures exercise real child binaries"
    )
)]
//! Exercise the real executable and descriptor protocol, including exec-time inheritance.
use std::{
    fs::File,
    io::Write,
    os::{fd::AsRawFd, unix::process::CommandExt},
    process::Command,
};

fn command(inputs: &[&File], mode: &str, formats: &str) -> Command {
    let descriptors: Vec<_> = inputs.iter().map(|input| input.as_raw_fd()).collect();
    let mut command = Command::new(env!("CARGO_BIN_EXE_clip-media-worker"));
    command.args([mode, formats]);
    command.args(descriptors.iter().map(|fd| format!("/proc/self/fd/{fd}")));
    // SAFETY: only the child descriptor table changes. fcntl is async-signal-safe,
    // and the parent test retains the live File through command completion.
    unsafe {
        command.pre_exec(move || {
            for descriptor in &descriptors {
                if libc::fcntl(*descriptor, libc::F_SETFD, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    command
}

#[test]
fn executable_probes_and_decodes_a_retained_descriptor_from_eof() {
    let mut input = tempfile::tempfile().unwrap();
    input
        .write_all(include_bytes!("fixtures/silence.aac"))
        .unwrap();
    let probe = command(&[&input], "probe", "aac").output().unwrap();
    assert!(
        probe.status.success(),
        "{}",
        String::from_utf8_lossy(&probe.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&probe.stdout).unwrap();
    assert_eq!(value["streams"][0]["codec_name"], "aac");
    let decoded = command(&[&input], "decode-audio", "aac").output().unwrap();
    assert!(
        decoded.status.success(),
        "{}",
        String::from_utf8_lossy(&decoded.stderr)
    );
    assert!(!decoded.stdout.is_empty());
    assert_eq!(decoded.stdout.len() % 8, 0);
    assert!(
        decoded
            .stdout
            .as_chunks::<4>()
            .0
            .iter()
            .all(|sample| f32::from_le_bytes(*sample).is_finite())
    );
}

#[test]
fn executable_denies_secondary_files_even_when_they_exist() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("audio.aac"),
        include_bytes!("fixtures/silence.aac"),
    )
    .unwrap();
    let mut playlist = tempfile::tempfile().unwrap();
    playlist
        .write_all(b"ffconcat version 1.0\nfile audio.aac\n")
        .unwrap();
    let result = command(&[&playlist], "probe", "concat")
        .current_dir(directory.path())
        .output()
        .unwrap();
    assert!(!result.status.success());
    // The full build rejects the file protocol via the empty allowlist.
    // The static preview build also omits the protocol at compile time.
    let reason = String::from_utf8_lossy(&result.stderr);
    assert!(
        reason.contains("whitelist") || reason.contains("Protocol not found"),
        "{reason}"
    );
}

#[cfg(not(feature = "playback-export"))]
#[test]
fn preview_worker_rejects_playback_and_output_commands_before_opening_inputs() {
    for mode in ["playback", "subtitle-track", "render-audio"] {
        let result = command(&[], mode, "{}").output().unwrap();
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("Expected a media command"));
    }
}

#[cfg(feature = "playback-export")]
fn render_settings(count: usize) -> clip_media_protocol::AudioRender {
    let mut job = clip_media_protocol::AudioRender::new(
        (0..count)
            .map(|_| clip_media_protocol::AudioInput {
                formats: "wav".into(),
                stream: None,
            })
            .collect(),
        "wav",
    );
    job.codec = Some("pcm_s16le".into());
    job
}

#[cfg(feature = "playback-export")]
fn constant_wav(frames: usize, values: [i16; 2]) -> File {
    let file = tempfile::tempfile().unwrap();
    let mut writer = hound::WavWriter::new(
        file.try_clone().unwrap(),
        hound::WavSpec {
            channels: 2,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for _ in 0..frames {
        for value in values {
            writer.write_sample(value).unwrap();
        }
    }
    writer.finalize().unwrap();
    file
}

#[cfg(feature = "playback-export")]
fn render(inputs: &[&File], job: &clip_media_protocol::AudioRender) -> File {
    let output = tempfile::tempfile().unwrap();
    let result = command(inputs, "render-audio", &serde_json::to_string(job).unwrap())
        .stdout(output.try_clone().unwrap())
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    output
}

#[cfg(feature = "playback-export")]
fn wav_samples(mut file: File) -> (hound::WavSpec, Vec<i16>) {
    use std::io::Seek;
    file.rewind().unwrap();
    let mut reader = hound::WavReader::new(file).unwrap();
    (
        reader.spec(),
        reader.samples::<i16>().map(Result::unwrap).collect(),
    )
}

#[test]
#[cfg(feature = "playback-export")]
fn executable_filters_selected_frames_and_preserves_mono_channel_selection() {
    let input = constant_wav(16000, [1234, -2468]);
    let mut job = render_settings(1);
    job.range = Some((1.25, 1.5));
    job.filter = Some(clip_media_protocol::AudioFilter::Chain(
        "pan=mono|c0=c1,volume=0.5".into(),
    ));
    let (spec, samples) = wav_samples(render(&[&input], &job));
    assert_eq!(spec.channels, 1);
    assert_eq!(spec.sample_rate, 8000);
    assert_eq!(samples.len(), 2000);
    assert!(samples.iter().all(|sample| *sample == -1234));
}

#[test]
#[cfg(feature = "playback-export")]
fn executable_concatenates_inputs_and_flushes_the_graph_and_encoder() {
    let first = constant_wav(800, [1000, -1000]);
    let second = constant_wav(400, [2000, -2000]);
    let mut job = render_settings(2);
    job.filter = Some(clip_media_protocol::AudioFilter::Graph {
        spec: "[0:a][1:a]concat=n=2:v=0:a=1[out]".into(),
        output: "out".into(),
    });
    let (spec, samples) = wav_samples(render(&[&first, &second], &job));
    assert_eq!(spec.channels, 2);
    assert_eq!(samples.len(), 2400);
    assert!(
        samples[..1600]
            .as_chunks::<2>()
            .0
            .iter()
            .all(|frame| *frame == [1000, -1000])
    );
    assert!(
        samples[1600..]
            .as_chunks::<2>()
            .0
            .iter()
            .all(|frame| *frame == [2000, -2000])
    );
}

#[test]
#[cfg(feature = "playback-export")]
fn executable_writes_seekable_lossless_and_lossy_containers() {
    let input = constant_wav(4000, [1234, -2468]);
    for (format, codec) in [
        ("flac", "flac"),
        ("mp3", "libmp3lame"),
        ("ipod", "aac"),
        ("ogg", "libvorbis"),
        ("opus", "libopus"),
        ("asf", "wmav2"),
        ("aiff", "pcm_s16be"),
    ] {
        let mut job = render_settings(1);
        job.format = format.into();
        job.codec = Some(codec.into());
        let output = render(&[&input], &job);
        let result = command(&[&output], "probe", "flac,mp3,mov,ogg,asf,aiff")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{format}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let value: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(value["streams"][0]["codec_type"], "audio");
        let decoded = command(&[&output], "decode-audio", "flac,mp3,mov,ogg,asf,aiff")
            .output()
            .unwrap();
        assert!(
            decoded.status.success(),
            "{format}: {}",
            String::from_utf8_lossy(&decoded.stderr)
        );
        assert!(!decoded.stdout.is_empty());
    }
}

#[test]
#[cfg(feature = "playback-export")]
fn executable_rejects_non_seekable_outputs_and_file_opening_audio_filters() {
    let input = constant_wav(800, [1234, -2468]);
    let mut job = render_settings(1);
    let result = command(
        &[&input],
        "render-audio",
        &serde_json::to_string(&job).unwrap(),
    )
    .output()
    .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("seekable staging"));
    let output = tempfile::tempfile().unwrap();
    job.filter = Some(clip_media_protocol::AudioFilter::Graph {
        spec: "amovie=/etc/passwd[out]".into(),
        output: "out".into(),
    });
    let result = command(
        &[&input],
        "render-audio",
        &serde_json::to_string(&job).unwrap(),
    )
    .stdout(output)
    .output()
    .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("Unsupported audio filter: amovie"));
}

#[test]
#[cfg(feature = "playback-export")]
fn executable_streams_only_bounded_raw_pcm_windows() {
    let input = constant_wav(16000, [1234, -2468]);
    let mut job = render_settings(1);
    job.format = "s16le".into();
    job.range = Some((1.25, 1.5));
    job.sample_rate = Some(16000);
    job.channels = Some(1);
    job.filter = Some(clip_media_protocol::AudioFilter::Chain(
        "pan=mono|c0=c1,volume=0.5".into(),
    ));
    let result = command(
        &[&input],
        "render-audio",
        &serde_json::to_string(&job).unwrap(),
    )
    .output()
    .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(result.stdout.len(), 8000);
    assert!(
        result
            .stdout
            .as_chunks::<2>()
            .0
            .iter()
            .all(|sample| (i32::from(i16::from_le_bytes(*sample)) + 1234).abs() <= 2)
    );
    job.range = None;
    let result = command(
        &[&input],
        "render-audio",
        &serde_json::to_string(&job).unwrap(),
    )
    .output()
    .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("bounded range"));
}

#[test]
#[ignore = "requires FFmpeg CLI only to generate and reference compressed fixtures"]
#[cfg(feature = "playback-export")]
fn library_ranges_match_cli_priming_and_container_timing() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.wav");
    let mut writer = hound::WavWriter::create(
        &source,
        hound::WavSpec {
            channels: 2,
            sample_rate: 44100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for index in 0..88200 {
        let value = ((index as f64 * 0.063).sin() * 6000.0) as i16;
        writer.write_sample(value).unwrap();
        writer.write_sample(-value).unwrap();
    }
    writer.finalize().unwrap();
    for (extension, codec) in [
        ("flac", "flac"),
        ("mp3", "libmp3lame"),
        ("m4a", "aac"),
        ("ogg", "libvorbis"),
        ("opus", "libopus"),
    ] {
        let path = dir.path().join(format!("source.{extension}"));
        assert!(
            Command::new("ffmpeg")
                .args(["-v", "error", "-i"])
                .arg(&source)
                .args(["-c:a", codec])
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        for (first, last) in [(0.025, 0.075), (1.25, 1.5)] {
            let mut job = render_settings(1);
            job.inputs[0].formats = "flac,mp3,mov,ogg".into();
            job.range = Some((first, last));
            job.sample_rate = Some(44100);
            let (_, actual) = wav_samples(render(&[&File::open(&path).unwrap()], &job));
            // Compare with a full-decode trim. CLI input seeking near MP3's
            // priming interval can emit decoder warm-up silence instead.
            let reference = Command::new("ffmpeg")
                .args(["-v", "error", "-i"])
                .arg(&path)
                .args([
                    "-af",
                    &format!("atrim=start={first}:end={last},asetpts=PTS-STARTPTS"),
                    "-ar",
                    "44100",
                    "-c:a",
                    "pcm_s16le",
                    "-f",
                    "s16le",
                    "pipe:1",
                ])
                .output()
                .unwrap();
            assert!(reference.status.success());
            let expected: Vec<_> = reference
                .stdout
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| i16::from_le_bytes(*pair))
                .collect();
            assert_eq!(actual.len(), expected.len(), "{extension} at {first}");
            let max = actual
                .iter()
                .zip(&expected)
                .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
                .max()
                .unwrap();
            // Independent seeks can restart perceptual-noise synthesis. Reject
            // timing shifts while allowing a small fraction of full scale.
            assert!(
                max < 40,
                "{extension} at {first}: maximum PCM difference {max}"
            );
        }
    }
}

#[test]
fn poster_matches_probe_and_non_cover_frame_for_container_and_unindexed_video() {
    use clip_media_protocol::{POSTER_EDGE, VIDEO_FORMATS, VideoFrame, preview_parts};
    let root = std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../little-clip-core/tests/fixtures/video"
    ));
    for name in [
        "with-cover.mp4",
        "synthetic.m1v",
        "synthetic.m2v",
        "playback-tracks.mkv",
    ] {
        let file = File::open(root.join(name)).unwrap();
        let output = |command_name, options: &str| {
            let result = command(&[&file], command_name, options).output().unwrap();
            assert!(
                result.status.success(),
                "{name}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
            result.stdout
        };
        let record = output("video-poster", VIDEO_FORMATS);
        let (header, poster) = preview_parts(&record).unwrap();
        assert_eq!(header, output("probe", VIDEO_FORMATS));
        let frame = VideoFrame::new(VIDEO_FORMATS, POSTER_EDGE, POSTER_EDGE);
        assert!(!poster.is_empty() && poster.len() <= clip_media_protocol::MAX_POSTER_BYTES);
        assert_eq!(
            poster,
            output("video-frame", &serde_json::to_string(&frame).unwrap())
        );
        assert!(
            !command(&[&file], "video-poster", "all")
                .output()
                .unwrap()
                .status
                .success()
        );
    }
}

#[test]
fn executable_selects_video_and_cover_frames_from_the_same_pinned_input() {
    use clip_media_protocol::{VideoFrame, VideoStream, parse_video_frame};
    let mut input = tempfile::tempfile().unwrap();
    input
        .write_all(include_bytes!(
            "../../little-clip-core/tests/fixtures/video/with-cover.mp4"
        ))
        .unwrap();
    for (stream, dimensions) in [
        (VideoStream::FirstNonCover, (160, 90)),
        (VideoStream::Ordinal(1), (160, 160)),
    ] {
        let mut job = VideoFrame::new("mov", 160, 160);
        job.stream = stream;
        let result = command(
            &[&input],
            "video-frame",
            &serde_json::to_string(&job).unwrap(),
        )
        .output()
        .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let frame = parse_video_frame(&result.stdout, 160, 160)
            .unwrap()
            .unwrap();
        assert_eq!((frame.info.width, frame.info.height), dimensions);
        assert_eq!(
            u32::from_be_bytes(frame.png[16..20].try_into().unwrap()),
            dimensions.0
        );
        assert_eq!(
            u32::from_be_bytes(frame.png[20..24].try_into().unwrap()),
            dimensions.1
        );
        assert_eq!(frame.info.seconds, 0.0);
    }
}

#[test]
#[ignore = "requires FFmpeg CLI to generate and independently decode rotated video fixtures"]
fn library_frame_rotation_matches_reference_pixels() {
    use clip_media_protocol::{VideoFrame, parse_video_frame};
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("original.mp4");
    assert!(
        Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=80x40:rate=5:duration=1",
                "-c:v",
                "mpeg4"
            ])
            .arg(&original)
            .status()
            .unwrap()
            .success()
    );
    for rotation in [0, 90, 180, 270] {
        let path = dir.path().join(format!("rotation-{rotation}.mp4"));
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-display_rotation",
                    &rotation.to_string(),
                    "-i"
                ])
                .arg(&original)
                .args(["-c", "copy"])
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        let settings = VideoFrame::new("mov", 160, 160);
        let result = command(
            &[&File::open(&path).unwrap()],
            "video-frame",
            &serde_json::to_string(&settings).unwrap(),
        )
        .output()
        .unwrap();
        assert!(
            result.status.success(),
            "{rotation}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let frame = parse_video_frame(&result.stdout, 160, 160)
            .unwrap()
            .unwrap();
        let (w, h) = if matches!(rotation, 90 | 270) {
            (40, 80)
        } else {
            (80, 40)
        };
        assert_eq!((frame.info.width, frame.info.height), (2 * w, 2 * h));
        assert_eq!(frame.info.seconds, 0.0);
        assert_rotated_frame(&path, &reference_rgba(frame.png), true);
        #[cfg(feature = "playback-export")]
        {
            let (playing, pixels) = playback::first_frame(&path);
            assert_eq!(
                (playing.width, playing.height),
                (w, h),
                "playback rotation {rotation}"
            );
            assert_rotated_frame(&path, &pixels, false);
        }
    }
}

fn assert_rotated_frame(path: &std::path::Path, pixels: &[u8], scaled: bool) {
    let mut command = Command::new("ffmpeg");
    command.args(["-v", "error", "-i"]).arg(path);
    if scaled {
        command.args(["-vf", "scale=160:160:force_original_aspect_ratio=decrease"]);
    }
    let reference = command
        .args([
            "-frames:v",
            "1",
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(reference.status.success());
    assert_eq!(pixels.len(), reference.stdout.len());
    // Subsampled chroma rotation before RGB conversion may differ slightly.
    let mean = pixels
        .iter()
        .zip(reference.stdout)
        .map(|(a, b)| u64::from(a.abs_diff(b)))
        .sum::<u64>() as f64
        / pixels.len() as f64;
    assert!(
        mean < 2.0,
        "{path:?} scaled={scaled}, mean RGBA error {mean}"
    );
}

#[test]
fn executable_preview_samples_variable_holds_and_respects_its_frame_limit() {
    use clip_media_protocol::{VideoFrame, VideoPreview};
    let mut input = tempfile::tempfile().unwrap();
    input
        .write_all(include_bytes!(
            "../../little-clip-core/tests/fixtures/video/timed-colors.gif"
        ))
        .unwrap();
    for (limit, expected) in [(25, 8), (3, 3)] {
        let settings = VideoPreview {
            frame: VideoFrame::new("gif", 80, 80),
            fps: 8,
            frames: limit,
            duration: None,
        };
        let result = command(
            &[&input],
            "video-preview",
            &serde_json::to_string(&settings).unwrap(),
        )
        .output()
        .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(
            result
                .stdout
                .windows(2)
                .filter(|bytes| *bytes == [0xff, 0xd8])
                .count(),
            expected
        );
        assert!(result.stdout.ends_with(&[0xff, 0xd9]));
    }
}

#[test]
fn executable_timeline_reduces_each_column_at_the_requested_resolution() {
    use clip_media_protocol::{VideoFrame, VideoTimeline};
    let mut input = tempfile::tempfile().unwrap();
    input
        .write_all(include_bytes!(
            "../../little-clip-core/tests/fixtures/video/timed-colors.gif"
        ))
        .unwrap();
    let settings = VideoTimeline {
        frame: VideoFrame::new("gif", 1, 64),
        decoder_threads: None,
        columns: 16,
        start_ms: None,
        duration_ms: 1000,
    };
    let jpeg = timeline_jpeg(&input, &settings);
    assert!(jpeg.starts_with(&[0xff, 0xd8]));
    assert!(jpeg.ends_with(&[0xff, 0xd9]));
}

#[test]
fn localized_timeline_starts_at_the_requested_source_time() {
    use clip_media_protocol::{VideoFrame, VideoTimeline};
    let source = File::open(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../little-clip-core/tests/fixtures/video/playback-colors.mp4"
    ))
    .unwrap();
    let settings = VideoTimeline {
        frame: VideoFrame::new("mov", 1, 16),
        decoder_threads: Some(4),
        columns: 32,
        start_ms: Some(1100),
        duration_ms: 1700,
    };
    let pixels = reference_rgba(&timeline_jpeg(&source, &settings));
    assert_eq!(pixels.len(), 32 * 16 * 4);
    let at = |x: usize| &pixels[4 * (32 * 8 + x)..][..3];
    let [r, g, b] = at(2) else { unreachable!() };
    assert!(*g > 100 && *r < 30 && *b < 30);
    let [r, g, b] = at(29) else { unreachable!() };
    assert!(*b > 200 && *r < 30 && *g < 30);

    // This window intersects just the last millisecond of the blue frame.
    // Frame-count padding used to round down to zero and leave a black tail.
    let mut tail = settings;
    tail.start_ms = Some(2999);
    tail.duration_ms = 2;
    let rgba = reference_rgba(&timeline_jpeg(&source, &tail));
    assert_eq!(rgba.len(), pixels.len());
    assert!(
        rgba.as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[2] > 200 && p[0] < 30 && p[1] < 30)
    );

    tail.start_ms = Some(3100);
    let result = command(
        &[&source],
        "video-timeline",
        &serde_json::to_string(&tail).unwrap(),
    )
    .output()
    .unwrap();
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
}

fn timeline_jpeg(source: &File, settings: &clip_media_protocol::VideoTimeline) -> Vec<u8> {
    let result = command(
        &[source],
        "video-timeline",
        &serde_json::to_string(settings).unwrap(),
    )
    .output()
    .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    result.stdout
}

fn reference_rgba(bytes: &[u8]) -> Vec<u8> {
    use std::process::Stdio;
    let mut decode = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "image2pipe",
            "-i",
            "pipe:0",
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    decode.stdin.take().unwrap().write_all(bytes).unwrap();
    let decoded = decode.wait_with_output().unwrap();
    assert!(
        decoded.status.success(),
        "{}",
        String::from_utf8_lossy(&decoded.stderr)
    );
    decoded.stdout
}

#[test]
#[ignore = "requires FFmpeg CLI to generate and independently compare an AV1 keyframe timeline"]
fn library_av1_timeline_matches_the_existing_sequential_reference() {
    use clip_media_protocol::{VideoFrame, VideoTimeline};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keyframes.mkv");
    assert!(
        Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=80x40:rate=10:duration=3",
                "-c:v",
                "libaom-av1",
                "-cpu-used",
                "8",
                "-g",
                "10",
                "-threads",
                "2"
            ])
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    let settings = VideoTimeline {
        frame: VideoFrame::new("matroska", 1, 16),
        decoder_threads: None,
        columns: 48,
        start_ms: None,
        duration_ms: 3000,
    };
    let result = command(
        &[&File::open(&path).unwrap()],
        "video-timeline",
        &serde_json::to_string(&settings).unwrap(),
    )
    .output()
    .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let reference = Command::new("ffmpeg")
        .args(["-v", "error", "-skip_frame", "nokey", "-threads", "2", "-i"])
        .arg(&path)
        .args([
            "-vf",
            "scale=1:16:flags=area,tpad=stop_mode=clone:stop_duration=3,fps=48000/3000,tile=48x1",
            "-frames:v",
            "1",
            "-q:v",
            "2",
            "-pix_fmt",
            "yuvj444p",
            "-f",
            "image2pipe",
            "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(
        reference.status.success(),
        "{}",
        String::from_utf8_lossy(&reference.stderr)
    );
    let actual = reference_rgba(&result.stdout);
    let expected = reference_rgba(&reference.stdout);
    assert_eq!(actual.len(), 48 * 16 * 4);
    assert_eq!(actual.len(), expected.len());
    let maximum = actual
        .iter()
        .zip(&expected)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap();
    assert_eq!(maximum, 0, "AV1 timeline reference pixel difference");
}

#[cfg(feature = "playback-export")]
mod playback {
    use super::*;
    use clip_media_protocol::playback::{Control, Settings, Update};
    use std::{
        io::Read,
        process::{Child, ChildStdin, ChildStdout, Stdio},
        time::{Duration, Instant},
    };

    #[test]
    fn dialogue_reader_and_player_use_the_same_sparse_subtitle_timeline() {
        use clip_media_protocol::playback::{Options, SubtitleCue};
        let fixture = std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../little-clip-core/tests/fixtures/video/playback-tracks.mkv"
        ));
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("delayed.mkv");
        let status = Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(fixture)
            .args(["-itsoffset", "1.6", "-i"])
            .arg(fixture)
            .args(["-itsoffset", "2.2", "-i"])
            .arg(fixture)
            .args([
                "-map", "0:v:0", "-map", "1:s:0", "-map", "2:s:1", "-c", "copy",
            ])
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());
        for (track, expected, start_ms) in
            [(0, "FIRST SUBTITLE", 1600), (1, "SECOND SUBTITLE", 2200)]
        {
            let source = File::open(&path).unwrap();
            let result = command(&[&source], "subtitle-track", &track.to_string())
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            let cues: Vec<SubtitleCue> = serde_json::from_slice(&result.stdout).unwrap();
            assert_eq!(cues.len(), 1);
            assert_eq!(cues[0].text, expected);
            assert_eq!(cues[0].start_ms, start_ms);
        }

        // A nonzero opening seek must not expose the initial preroll, even
        // when both subtitle tracks start much later than the video.
        let mut offset = Player::source(
            &path,
            Settings {
                silent: false,
                ..Player::settings(600)
            },
        );
        let (start, _) = offset.until(|update| update.bytes > 0);
        assert!((600..651).contains(&start.position_ms), "{start:?}");
        drop(offset);

        let mut player = Player::source(
            &path,
            Settings {
                silent: false,
                ..Player::settings(0)
            },
        );
        let (first, _) = player.until(|update| update.bytes > 0);
        assert_eq!(first.position_ms, 0);
        player.until(|update| update.playing && update.bytes > 0);
        player.control(1, Some(600), false);
        player.until(|update| update.epoch == 1 && !update.playing);
        let mut control = Control {
            epoch: 2,
            seek_ms: Some(600),
            playing: false,
            volume: 1.0,
            options: Options {
                subtitles_enabled: true,
                subtitle_track: Some(1),
                ..Options::default()
            },
        };
        player.send(&control);
        player.until(|update| update.epoch == 2 && update.bytes > 0);
        control.epoch = 3;
        control.seek_ms = Some(2200);
        player.send(&control);
        let (cue, _) = player.until(|update| update.epoch == 3 && update.bytes > 0);
        assert!((2200..2251).contains(&cue.position_ms), "{cue:?}");
    }

    struct Player {
        child: Child,
        input: Option<ChildStdin>,
        output: ChildStdout,
    }
    impl Player {
        fn open(settings: Settings) -> Self {
            Self::source(
                std::path::Path::new(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../little-clip-core/tests/fixtures/video/playback-colors.mp4"
                )),
                settings,
            )
        }
        fn settings(start_ms: u64) -> Settings {
            Settings {
                stream: 0,
                width: 320,
                height: 180,
                fps: 20,
                start_ms,
                end_ms: None,
                duration_ms: 3000,
                silent: true,
                start_muted: false,
                options: Default::default(),
            }
        }
        fn source(path: &std::path::Path, settings: Settings) -> Self {
            let input = File::open(path).unwrap();
            let mut child = command(
                &[&input],
                "playback",
                &serde_json::to_string(&settings).unwrap(),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
            Self {
                input: child.stdin.take(),
                output: child.stdout.take().unwrap(),
                child,
            }
        }
        fn control(&mut self, epoch: u64, seek_ms: Option<u64>, playing: bool) {
            self.send(&Control {
                epoch,
                seek_ms,
                playing,
                volume: 0.5,
                options: Default::default(),
            });
        }
        fn send(&mut self, control: &Control) {
            writeln!(
                self.input.as_mut().unwrap(),
                "{}",
                serde_json::to_string(control).unwrap()
            )
            .unwrap();
        }
        fn until(&mut self, accept: impl Fn(&Update) -> bool) -> (Update, Vec<u8>) {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let packet = Update::read(&mut Timed {
                    output: &mut self.output,
                    deadline,
                })
                .unwrap();
                assert!(packet.0.error.is_none(), "{:?}", packet.0);
                if accept(&packet.0) {
                    return packet;
                }
            }
        }
    }
    impl Drop for Player {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
    struct Timed<'a> {
        output: &'a mut ChildStdout,
        deadline: Instant,
    }
    impl Read for Timed<'_> {
        fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
            loop {
                if Instant::now() >= self.deadline {
                    return Err(std::io::Error::other("Playback test timed out"));
                }
                let mut fd = libc::pollfd {
                    fd: self.output.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                // SAFETY: poll borrows the test's live child stdout descriptor.
                let ready = unsafe { libc::poll(&mut fd, 1, 25) };
                if ready < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if ready > 0 {
                    return self.output.read(bytes);
                }
            }
        }
    }
    pub(super) fn first_frame(path: &std::path::Path) -> (Update, Vec<u8>) {
        let mut player = Player::source(
            path,
            Settings {
                width: 160,
                height: 160,
                duration_ms: 1000,
                ..Player::settings(0)
            },
        );
        player.until(|packet| packet.bytes > 0)
    }
    #[test]
    fn vp8_playback_survives_single_pixel_frames_and_restores_the_original_height() {
        let path = std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/resize.webm"
        ));
        let mut player = Player::source(
            path,
            Settings {
                duration_ms: 1000,
                ..Player::settings(0)
            },
        );
        let (start, _) = player.until(|packet| packet.bytes > 0);
        assert_eq!((start.width, start.height), (320, 180));
        let (line, _) = player.until(|packet| packet.height == 1 || packet.ended);
        assert_eq!((line.width, line.height), (320, 1), "{line:?}");
        let (restored, _) = player.until(|packet| packet.height == 180 || packet.ended);
        assert_eq!(
            (restored.width, restored.height),
            (320, 180),
            "{restored:?}"
        );
        assert!(restored.position_ms >= 750);
    }

    #[test]
    fn one_shot_playback_stops_at_the_exclusive_selection_edge() {
        let span = 720..1550;
        let mut player = Player::open(Settings {
            end_ms: Some(span.end),
            ..Player::settings(span.start)
        });
        let (first, _) = player.until(|packet| packet.bytes > 0);
        assert!((span.start..span.start + 100).contains(&first.position_ms));
        let last = std::cell::Cell::new(first.position_ms);
        let (finished, _) = player.until(|packet| {
            if packet.bytes > 0 {
                assert!(span.contains(&packet.position_ms), "{packet:?}");
                last.set(packet.position_ms);
            }
            packet.ended
        });
        assert!(!finished.playing);
        assert!((span.end - 100..span.end).contains(&last.get()));
        let mut data = [0];
        let mut reader = Timed {
            output: &mut player.output,
            deadline: Instant::now() + Duration::from_secs(2),
        };
        assert_eq!(reader.read(&mut data).unwrap(), 0);
    }

    #[test]
    fn bounded_loop_returns_to_the_selected_start_without_crossing_the_end() {
        let span = 720..1550;
        let mut settings = Player::settings(span.start);
        settings.end_ms = Some(span.end);
        settings.options.looping = true;
        let mut player = Player::open(settings);
        let in_range = |packet: &Update| {
            assert!(!packet.ended);
            if packet.bytes == 0 {
                return false;
            }
            assert!(span.contains(&packet.position_ms), "{packet:?}");
            true
        };
        for _ in 0..2 {
            player.until(|packet| in_range(packet) && packet.position_ms >= span.end - 100);
            player.until(|packet| in_range(packet) && packet.position_ms < span.start + 100);
        }
    }

    #[test]
    fn fast_rate_switches_keep_delivering_frames_and_resume_after_pause() {
        let mut player = Player::open(Player::settings(1200));
        player.until(|p| p.bytes > 0);
        for (index, rate) in [10.0, 4.0, 10.0, 2.0, 4.0, 1.5, 10.0, 4.0]
            .into_iter()
            .cycle()
            .take(32)
            .enumerate()
        {
            let epoch = index as u64 + 1;
            let options = clip_media_protocol::playback::Options {
                rate,
                ..Default::default()
            };
            let control = Control {
                epoch,
                seek_ms: Some(100),
                playing: true,
                volume: 1.0,
                options,
            };
            player.send(&control);
            player.until(|p| p.epoch == epoch && p.bytes > 0 && p.position_ms >= 300);
            let mut paused = control.clone();
            paused.seek_ms = None;
            paused.playing = false;
            player.send(&paused);
            player.until(|p| p.epoch == epoch && !p.playing && p.bytes == 0);
            paused.playing = true;
            player.send(&paused);
            player.until(|p| p.epoch == epoch && p.playing && p.bytes > 0 && p.position_ms >= 500);
        }
    }

    #[test]
    fn embedded_tracks_render_subtitles_and_options_seek_at_the_requested_rate_and_loop() {
        use clip_media_protocol::playback::Options;
        let mut player = Player::source(
            std::path::Path::new(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../little-clip-core/tests/fixtures/video/playback-tracks.mkv"
            )),
            Player::settings(1000),
        );
        let (initial, dark) = player.until(|p| p.bytes > 0 && p.tracks.is_some());
        let tracks = initial.tracks.unwrap();
        assert_eq!(tracks.audio.len(), 2);
        assert_eq!(tracks.subtitles.len(), 2);
        assert!(tracks.subtitles[0].label.contains("en"), "{tracks:?}");
        let mut options = Options {
            subtitles_enabled: true,
            subtitle_track: Some(0),
            audio_track: Some(1),
            ..Options::default()
        };
        let send = |player: &mut Player, epoch, seek_ms, playing, options: &Options| {
            writeln!(
                player.input.as_mut().unwrap(),
                "{}",
                serde_json::to_string(&Control {
                    epoch,
                    seek_ms: Some(seek_ms),
                    playing,
                    volume: 1.0,
                    options: options.clone()
                })
                .unwrap()
            )
            .unwrap();
        };
        send(&mut player, 1, 1000, false, &options);
        let (selected, subtitled) = player.until(|p| p.epoch == 1 && p.bytes > 0);
        assert_eq!(selected.tracks.unwrap().audio.len(), 2);
        let bright = |pixels: &[u8]| {
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] > 120 && p[1] > 120 && p[2] > 120)
                .count()
        };
        assert!(
            bright(&subtitled) > bright(&dark) + 100,
            "subtitles must change actual video pixels"
        );
        options.subtitle_track = Some(1);
        send(&mut player, 2, 1000, false, &options);
        let (_, second) = player.until(|p| p.epoch == 2 && p.bytes > 0);
        assert_ne!(
            subtitled, second,
            "switching subtitle track changes rendered text"
        );
        options.subtitles_enabled = false;
        options.rate = 4.0;
        options.looping = true;
        send(&mut player, 3, 1000, true, &options);
        let (_, off) = player.until(|p| p.epoch == 3 && p.bytes > 0);
        assert!(bright(&off) <= bright(&dark) + 5);
        let start = Instant::now();
        player.until(|p| p.epoch == 3 && p.position_ms >= 2400 && p.bytes > 0);
        assert!(
            start.elapsed() < Duration::from_millis(1000),
            "4x playback should advance 1.4 seconds in substantially less than real time"
        );
        player.until(|p| p.epoch == 3 && p.position_ms < 500 && p.bytes > 0);
    }

    #[test]
    fn player_clocks_frames_pauses_seeks_with_epochs_and_reports_eof_without_a_window() {
        let mut player = Player::open(Player::settings(1200));
        let (start, pixels) = player.until(|packet| packet.bytes > 0);
        assert!((1200..1400).contains(&start.position_ms), "{start:?}");
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[1] > 80 && pixel[0] < 10 && pixel[2] < 10)
        );
        let clock = Instant::now();
        player.until(|packet| packet.position_ms >= 1600 && packet.bytes > 0);
        assert!(
            clock.elapsed() >= Duration::from_millis(250),
            "frames must be clocked, not decoded as fast as possible"
        );
        player.control(0, None, false);
        let (paused, _) = player.until(|packet| !packet.playing && packet.bytes == 0);
        let (still, _) = player.until(|packet| !packet.playing && packet.bytes == 0);
        assert!(paused.position_ms.abs_diff(still.position_ms) <= 20);
        player.control(1, Some(2200), false);
        let (seek, pixels) = player.until(|packet| packet.epoch == 1 && packet.bytes > 0);
        assert!((2200..2300).contains(&seek.position_ms), "{seek:?}");
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[2] > 200 && pixel[0] < 10)
        );
        player.control(2, Some(200), true);
        let (_, pixels) = player.until(|packet| packet.epoch == 2 && packet.bytes > 0);
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[0] > 200 && pixel[2] < 10)
        );
        let (end, _) = player.until(|packet| packet.epoch == 2 && packet.ended);
        assert!(!end.playing);
        assert_eq!(end.duration_ms, 3000);
        drop(player.input.take());
        let deadline = Instant::now() + Duration::from_secs(3);
        while player.child.try_wait().unwrap().is_none() {
            assert!(
                Instant::now() < deadline,
                "closing controls must retire playback"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
