//! Separate media library host. The desktop applications do not link this binary.

mod audio;
#[cfg(feature = "playback-export")]
mod audio_filter;
#[cfg(feature = "playback-export")]
mod audio_render;
#[cfg(feature = "playback-export")]
mod playback;
mod probe;
mod video;
use std::{fs::File, os::fd::FromRawFd};

fn checked_time_base(
    base: ffmpeg_next::Rational,
    source: &str,
) -> Result<ffmpeg_next::Rational, String> {
    if base.numerator() <= 0 || base.denominator() <= 0 {
        return Err(format!("Invalid {source} time base"));
    }
    Ok(base)
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    use rustix::process::{DumpableBehavior, Resource, Rlimit};
    // Persistent playback and accepted exports must be able to finish. Keep
    // their stream-specific limits and prohibit process dumps for every mode.
    rustix::process::setrlimit(
        Resource::Core,
        Rlimit {
            current: Some(0),
            maximum: Some(0),
        },
    )
    .map_err(|e| e.to_string())?;
    rustix::process::set_dumpable_behavior(DumpableBehavior::NotDumpable)
        .map_err(|e| e.to_string())?;
    rustix::thread::set_no_new_privs(true).map_err(|e| e.to_string())?;
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    match arguments.first().map(String::as_str) {
        Some("bpg-plane") => video::bpg::render(
            &arguments[1..],
            &mut std::io::stdin().lock(),
            &mut std::io::stdout().lock(),
        ),
        #[cfg(feature = "playback-export")]
        Some("render-audio") => render_command(&arguments),
        #[cfg(feature = "playback-export")]
        Some("playback" | "subtitle-track") => visual_command(&arguments),
        Some("video-frame" | "video-preview" | "video-timeline" | "video-timeline-stream") => {
            visual_command(&arguments)
        }
        Some("probe" | "decode-audio" | "preview-audio" | "video-poster")
            if arguments.len() == 3 =>
        {
            inspect_command(&arguments)
        }
        _ => Err("Expected a media command and an inherited content descriptor".into()),
    }
}

fn visual_command(arguments: &[String]) -> Result<(), String> {
    let progress = arguments.len() == 4 && arguments[0] == "subtitle-track";
    if (arguments.len() != 3 && !progress)
        || arguments[1].len() > clip_media_protocol::MAX_SETTINGS_BYTES
    {
        return Err("Invalid video/playback request".into());
    }
    let input = inherited_input(&arguments[2])?;
    let settings = &arguments[1];
    #[cfg(feature = "playback-export")]
    if arguments[0] == "playback" {
        return playback::run(
            input,
            serde_json::from_str(settings).map_err(|error| error.to_string())?,
        );
    }
    let mut output = std::io::BufWriter::new(std::io::stdout().lock());
    match arguments[0].as_str() {
        #[cfg(feature = "playback-export")]
        "subtitle-track" => playback::subtitles::read(
            input,
            serde_json::from_str(settings).map_err(|error| error.to_string())?,
            &mut output,
            arguments
                .get(3)
                .map(|descriptor| inherited_input(descriptor))
                .transpose()?,
        ),
        "video-frame" => video::snapshot(
            input,
            &serde_json::from_str(settings).map_err(|error| error.to_string())?,
            &mut output,
        ),
        "video-preview" => video::preview(
            input,
            &serde_json::from_str(settings).map_err(|error| error.to_string())?,
            &mut output,
        ),
        _ => video::timeline(
            input,
            &serde_json::from_str(settings).map_err(|error| error.to_string())?,
            &mut output,
            arguments[0] == "video-timeline-stream",
        ),
    }
}

fn inspect_command(arguments: &[String]) -> Result<(), String> {
    let input = inherited_input(&arguments[2])?;
    if arguments[0] == "video-poster" {
        if arguments[1] != clip_media_protocol::VIDEO_FORMATS {
            return Err("Invalid video poster formats".into());
        }
        return video::poster(input, &mut std::io::stdout().lock());
    }
    if arguments[0] != "probe" {
        return audio::decode(
            input,
            &arguments[1],
            arguments[0] == "preview-audio",
            &mut std::io::BufWriter::new(std::io::stdout().lock()),
        );
    }
    let result = probe::probe(input, &arguments[1])?;
    use std::io::Write;
    std::io::stdout()
        .lock()
        .write_all(&encode_probe(&result)?)
        .map_err(|error| error.to_string())
}

fn encode_probe(result: &serde_json::Value) -> Result<Vec<u8>, String> {
    let bytes = serde_json::to_vec(result).map_err(|error| error.to_string())?;
    if bytes.len() > clip_media_protocol::MAX_PROBE_BYTES {
        return Err("Media metadata exceeds output budget".into());
    }
    Ok(bytes)
}

fn write_preview_probe(
    result: &serde_json::Value,
    output: &mut impl std::io::Write,
) -> Result<(), String> {
    let bytes = encode_probe(result)?;
    output
        .write_all(&(bytes.len() as u32).to_le_bytes())
        .and_then(|()| output.write_all(&bytes))
        .map_err(|error| error.to_string())
}

#[cfg(feature = "playback-export")]
fn render_command(arguments: &[String]) -> Result<(), String> {
    let settings = arguments.get(1).ok_or("Missing audio render settings")?;
    if settings.len() > clip_media_protocol::MAX_SETTINGS_BYTES || arguments.len() > 11 {
        return Err("Audio render request exceeds its budget".into());
    }
    let job = serde_json::from_str(settings).map_err(|error| error.to_string())?;
    let (output, offset) = match arguments
        .get(2)
        .and_then(|value| value.strip_prefix("--output="))
    {
        Some(path) => (inherited_input(path)?, 3),
        None => (duplicate_descriptor(1)?, 2),
    };
    let inputs = arguments[offset..]
        .iter()
        .map(|path| inherited_input(path))
        .collect::<Result<Vec<_>, _>>()?;
    audio_render::render(&job, inputs, output)
}

fn inherited_input(path: &str) -> Result<File, String> {
    // Accept only an inherited descriptor, never a decoder-supplied pathname.
    let descriptor: i32 = path
        .strip_prefix("/proc/self/fd/")
        .ok_or("Expected an inherited input descriptor")?
        .parse()
        .map_err(|_| "Invalid input descriptor")?;
    if descriptor < 3 {
        return Err("Input must be an inherited content descriptor".into());
    }
    duplicate_descriptor(descriptor)
}

fn duplicate_descriptor(descriptor: i32) -> Result<File, String> {
    // SAFETY: fcntl validates the integer and creates a new owned descriptor.
    let duplicate = unsafe { libc::fcntl(descriptor, libc::F_DUPFD_CLOEXEC, 3) };
    if duplicate < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    // SAFETY: the successful fcntl returned a descriptor owned only by us.
    Ok(unsafe { File::from_raw_fd(duplicate) })
}

#[cfg(test)]
mod time_base_tests {
    use super::*;
    use ffmpeg_next::Rational;

    #[test]
    fn rescale_only_accepts_positive_time_base_terms() {
        for base in [
            Rational(0, 1),
            Rational(1, 0),
            Rational(-1, 1000),
            Rational(1, -1000),
        ] {
            assert!(checked_time_base(base, "fixture").is_err());
        }
        assert_eq!(
            checked_time_base(Rational(1, 48_000), "fixture").unwrap(),
            Rational(1, 48_000)
        );
    }
}
