//! Collect container, primary stream and track metadata from the same guarded
//! probe used by posters. Optional properties may be absent on older workers.
use super::*;
pub(super) mod analysis;
use crate::file_manager::media::{self, video_details};
use little_clip_core::{media_backend, subtitles};
use serde_json::Value;
use std::collections::BTreeSet;
use video_details::positive_integer;

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    if input.family == Category::Subtitle {
        return captions(input, out);
    }
    let probe =
        media_backend::probe_streams(input.file, media_backend::VIDEO_FORMATS, input.cancel)?;
    properties(&probe, input.ext, out)?;
    analysis::video(&input, out);
    Ok(())
}

fn properties(probe: &Value, ext: &str, out: &mut Summary) -> Result<(), String> {
    let (_, video) = media::selected_video_stream(probe)?;
    let (_, w, h, duration) = media::stream_metadata(probe)?;
    out.dimensions(w, h);
    if duration > 0 {
        out.number(Field::Duration, duration)
    }
    aspect(video, w, h, out);
    clocks(video, out);
    tracks(probe, out);
    let format = &probe["format"];
    let container = format["format_name"].as_str().unwrap_or(ext);
    let name = container
        .split(',')
        .find(|s| *s == ext)
        .unwrap_or(container);
    out.text(Field::MediaFormat, name.to_ascii_uppercase());
    if let Some(n) = format["chapter_count"].as_u64() {
        out.number(Field::Chapters, n)
    }
    if let Some(n) = video_details::video_bitrate(video) {
        bitrate(out, Field::VideoBps, n)
    }
    if let Some(n) = positive_integer(&format["bit_rate"]) {
        bitrate(out, Field::Bitrate, n)
    }
    if let Some(n) = positive_integer(&video["bits_per_raw_sample"]) {
        out.number(Field::ColorDepth, n)
    }
    for (field, key) in [
        (Field::Codec, "codec_name"),
        (Field::Profile, "profile"),
        (Field::Chroma, "chroma"),
        (Field::ColorSpace, "color_space"),
        (Field::Primaries, "color_primaries"),
        (Field::Transfer, "color_transfer"),
        (Field::Scan, "field_order"),
        (Field::Projection, "projection"),
        (Field::StereoMode, "stereo_mode"),
    ] {
        if let Some(s) = video[key].as_str() {
            out.text(field, s)
        }
    }
    labels(format, video, out);
    Ok(())
}

pub(super) fn bitrate(out: &mut Summary, field: Field, bps: u64) {
    out.amount(
        field,
        bps,
        if bps >= 1_000_000 {
            format!("{:.2} Mbps", bps as f64 / 1e6)
        } else {
            format!("{:.1} kbps", bps as f64 / 1e3)
        },
    )
}

pub(super) fn tag<'a>(stream: &'a Value, names: &[&str]) -> Option<&'a str> {
    let tags = stream["tags"].as_object()?;
    names.iter().find_map(|key| {
        tags.iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))?
            .1
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    })
}

fn labels(format: &Value, video: &Value, out: &mut Summary) {
    for (field, names) in [
        (Field::Timecode, &["timecode", "timecode_start"][..]),
        (Field::Title, &["title", "episode_title"]),
        (Field::Show, &["show", "series"]),
        (Field::Episode, &["episode_id", "episode_sort", "episode"]),
        (
            Field::Captured,
            &["creation_time", "date", "com.apple.quicktime.creationdate"],
        ),
        (Field::Projection, &["projection", "projection_type"]),
        (Field::StereoMode, &["stereo_mode", "stereo3d"]),
    ] {
        if out.value(field).is_none()
            && let Some(s) = tag(format, names).or_else(|| tag(video, names))
        {
            out.text(field, s)
        }
    }
}

fn aspect(video: &Value, w: u32, h: u32, out: &mut Summary) {
    let pixel = video["sample_aspect_ratio"]
        .as_str()
        .and_then(|s| s.split_once(['/', ':']))
        .and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)))
        .filter(|&(a, b)| a > 0 && b > 0);
    if let Some((a, b)) = pixel {
        out.aspect(Field::PixelAspect, a, b)
    }
    let (a, b) = pixel.unwrap_or((1, 1));
    let (x, y) = (u64::from(w) * u64::from(a), u64::from(h) * u64::from(b));
    if matches!(video["display_rotation"].as_i64(), Some(90 | 270)) {
        out.fraction(Field::DisplayAspect, y, x)
    } else {
        out.fraction(Field::DisplayAspect, x, y)
    }
}

fn clocks(video: &Value, out: &mut Summary) {
    if let Some(fps) = video_details::frame_rate(video) {
        out.measurement(Field::Fps, fps, format!("{fps:.2} fps"));
        // Container averages can differ slightly due to rounding or edit lists.
        // Comparing nominal and average clocks is a hint, never proof of CFR.
        if let Some(nominal) = video["r_frame_rate"]
            .as_str()
            .and_then(|s| s.split_once('/'))
            .and_then(|(a, b)| Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?))
            .filter(|v| v.is_finite() && *v > 0.)
            && video["avg_frame_rate"]
                .as_str()
                .is_some_and(|v| !v.starts_with('0'))
        {
            out.text(
                Field::Cadence,
                if (nominal / fps - 1.).abs() > 0.005 {
                    "Variable hint"
                } else {
                    "Rates agree"
                },
            )
        }
    }
    if let Some(n) = positive_integer(&video["nb_frames"]).or_else(|| {
        tag(video, &["number_of_frames", "number_of_frames-eng"])?
            .parse()
            .ok()
    }) {
        out.number(Field::Frames, n)
    }
}

fn tracks(probe: &Value, out: &mut Summary) {
    let Some(streams) = probe["streams"].as_array() else {
        return;
    };
    let selected = |kind: &str| {
        streams
            .iter()
            .filter(|s| s["codec_type"] == kind && s["disposition"]["attached_pic"] != 1)
            .collect::<Vec<_>>()
    };
    let audio = selected("audio");
    let subs = selected("subtitle");
    out.number(Field::VideoStreams, selected("video").len());
    out.number(Field::AudioTracks, audio.len());
    out.number(Field::SubtitleTracks, subs.len());
    let languages = |streams: &[&Value]| {
        list(
            streams
                .iter()
                .filter_map(|s| tag(s, &["language"]))
                .filter(|s| *s != "und"),
        )
    };
    out.text(Field::SubtitleLanguages, languages(&subs));
    out.text(
        Field::SubtitleCodecs,
        list(subs.iter().filter_map(|s| s["codec_name"].as_str())),
    );
    out.text(Field::AudioLanguages, languages(&audio));
    if let Some(first) = audio
        .iter()
        .find(|s| s["disposition"]["default"] == 1)
        .or_else(|| audio.first())
    {
        if let Some(codec) = first["codec_name"].as_str() {
            out.text(Field::AudioCodec, codec)
        }
        audio_properties(first, out)
    }
}

fn list<'a>(names: impl Iterator<Item = &'a str>) -> String {
    names
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn audio_properties(stream: &Value, out: &mut Summary) {
    if let Some(layout) = video_details::channel_layout(stream) {
        out.text(Field::Layout, layout)
    }
    for (field, key) in [(Field::Channels, "channels"), (Field::Rate, "sample_rate")] {
        if let Some(n) = positive_integer(&stream[key]) {
            out.number(field, n)
        }
    }
}

fn captions(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let bytes = snapshot(input.file, subtitles::MAX_BYTES)?;
    let source = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
    let format = subtitles::Format::from_path(&input.entry.path).ok_or("Invalid caption format")?;
    let doc = subtitles::Document::parse(source, format, input.cancel)?;
    out.text(Field::MediaFormat, input.ext.to_ascii_uppercase());
    out.number(Field::Cues, doc.cues.len());
    if let (Some(first), Some(last)) = (
        doc.cues.iter().map(|c| c.start_ms).min(),
        doc.cues.iter().map(|c| c.end_ms).max(),
    ) {
        out.number(Field::Duration, last.saturating_sub(first))
    }
    if let Some(lang) = caption_language(source, &input.entry.path) {
        out.text(Field::Language, lang)
    }
    Ok(())
}

fn caption_language(source: &str, path: &std::path::Path) -> Option<String> {
    use std::sync::LazyLock;
    static LANG: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(?im)(?:\bxml:lang\s*=\s*["']|^\s*language\s*:\s*)([a-z]{2,3}(?:-[a-z0-9]{2,8})*)\b"#).unwrap()
    });
    if let Some(c) = LANG.captures(&source[..source.floor_char_boundary(8192)]) {
        return Some(c[1].to_owned());
    }
    let stem = path.file_stem()?.to_str()?;
    stem.rsplit('.')
        .take(stem.split('.').count().saturating_sub(1))
        .take(3)
        .find(|s| {
            let base = s.split('-').next().unwrap_or_default();
            s.len() <= 12
                && (base.len() == 2
                    || matches!(
                        base,
                        "eng"
                            | "deu"
                            | "spa"
                            | "fra"
                            | "jpn"
                            | "ita"
                            | "rus"
                            | "zho"
                            | "kor"
                            | "por"
                            | "ara"
                    ))
                && s.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
        })
        .map(|s| format!("{s} (name)"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn track_groups_exclude_posters_and_use_the_default_audio_track() {
        let data = serde_json::json!({"format":{"format_name":"mov,mp4","duration":"10.0","chapter_count":2,"tags":{"TITLE":"Feature"}},"streams":[
            {"index":0,"codec_type":"video","disposition":{"attached_pic":1}},
            {"index":1,"codec_type":"video","width":720,"height":576,"sample_aspect_ratio":"16/15","display_rotation":90,"nb_frames":250,"tags":{"BPS":"4600000"}},
            {"index":2,"codec_type":"audio","channels":2,"tags":{"language":"deu"}},
            {"index":3,"codec_type":"audio","channels":6,"disposition":{"default":1},"tags":{"language":"eng"}},
            {"index":4,"codec_type":"subtitle","codec_name":"ass","tags":{"language":"deu"}}
        ]});
        let mut out = Summary::default();
        properties(&data, "mp4", &mut out).unwrap();
        for (field, text) in [
            (Field::Title, "Feature"),
            (Field::Chapters, "2"),
            (Field::VideoStreams, "1"),
            (Field::DisplayAspect, "3:4"),
            (Field::Channels, "6"),
            (Field::SubtitleCodecs, "ass"),
            (Field::AudioLanguages, "deu, eng"),
            (Field::VideoBps, "4.60 Mbps"),
            (Field::MediaFormat, "MP4"),
        ] {
            assert_eq!(out.cell(field), text, "{field:?}")
        }
    }
    #[test]
    fn explicit_language_precedes_a_labeled_filename_hint() {
        let file = std::path::Path::new("film.fr.forced.ttml");
        assert_eq!(
            caption_language("<tt xml:lang='en-US'/>", file).as_deref(),
            Some("en-US")
        );
        assert_eq!(caption_language("", file).as_deref(), Some("fr (name)"));
        assert!(caption_language("", std::path::Path::new("my_movie.srt")).is_none());
    }
}
