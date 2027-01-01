//! Share the strip's container probe. Keep numeric disc/track prefixes and
//! ReplayGain values separate from display text, and never retain lyric bodies.
use super::*;
use crate::file_manager::music::preview;
use little_clip_core::audio;
use serde_json::Value;

pub(super) fn read(input: &Input<'_>, out: &mut Summary) {
    let path = &input.entry.path;
    let (m, probe) = preview::inventory(path, input.cancel);
    technical(&m, out);
    if let Some(probe) = probe {
        populate(&probe, out)
    } else if m.codec.as_deref().is_some_and(|c| c.starts_with("pcm_")) {
        // The canonical-WAVE shortcut only succeeds for a single, bare data chunk.
        out.flag(Field::Cover, false);
        out.flag(Field::Lyrics, false);
    }
    if matches!(input.ext, "wav" | "wave") {
        wave::read(input.file, input.cancel, out)
    }
    if audio::is_tracker_path(path)
        && let Some(t) = audio::TrackerMetadata::read(input.file)
    {
        if out.value(Field::Title).is_none() {
            out.text(Field::Title, t.title)
        }
        out.number(Field::PatternCount, t.patterns);
        out.number(Field::Instruments, t.instruments);
        out.number(Field::Orders, t.orders);
        if let Some(n) = t.channels {
            out.number(Field::TrackerVoices, n)
        }
        if let Some(name) = t.tracker {
            out.text(Field::Tracker, name)
        }
        if let Some(n) = t.samples {
            out.number(Field::Samples, n)
        } else if input.ext == "mod" {
            out.number(Field::Samples, t.instruments)
        }
    }
}

fn technical(m: &preview::Metadata, out: &mut Summary) {
    out.text(Field::Artist, &m.artist);
    out.text(Field::Album, &m.album);
    out.text(Field::Genre, &m.genre);
    if m.duration.is_finite() && m.duration > 0. {
        out.number(
            Field::Duration,
            (f64::from(m.duration) * 1000.).round() as u64,
        );
    }
    if let Some(n) = m.sample_rate {
        out.number(Field::Rate, n)
    }
    if let Some(n) = m.channels {
        out.number(Field::Channels, n)
    }
    if let Some(n) = m.bit_rate {
        av::bitrate(out, Field::Bitrate, n)
    }
    if let Some(n) = m.bit_depth {
        out.number(Field::SampleDepth, n)
    }
    if let Some(s) = &m.codec {
        out.text(Field::Codec, s);
        if s.starts_with("pcm_") && !matches!(s.as_str(), "pcm_mulaw" | "pcm_alaw") {
            out.text(Field::Compression, "Uncompressed");
            out.text(Field::BpsMode, "CBR")
        } else {
            let class = match s.as_str() {
                "alac" | "ape" | "flac" | "tta" | "als" | "mlp" | "truehd" => "Lossless",
                "mp1" | "mp2" | "mp3" | "aac" | "opus" | "vorbis" | "ac3" | "eac3" | "wmav1"
                | "wmav2" | "amr_nb" | "amr_wb" | "pcm_mulaw" | "pcm_alaw" => "Lossy",
                _ => "",
            };
            out.text(Field::Compression, class)
        }
    }
    let layout = m.channel_layout.as_deref().or(match m.channels {
        Some(1) => Some("Mono"),
        Some(2) => Some("Stereo"),
        _ => None,
    });
    for (field, text) in [
        (Field::Layout, layout),
        (Field::Profile, m.profile.as_deref()),
        (Field::SavedWith, m.encoder_settings.as_deref()),
        (Field::BpsMode, m.bitrate_mode.as_deref()),
    ] {
        if let Some(text) = text {
            out.text(field, text)
        }
    }
}

struct Tags<'a> {
    format: &'a Value,
    stream: &'a Value,
}

impl<'a> Tags<'a> {
    fn get(&self, keys: &[&str]) -> Option<&'a str> {
        av::tag(self.format, keys).or_else(|| av::tag(self.stream, keys))
    }

    fn labels(&self, out: &mut Summary) {
        for (field, keys) in [
            (Field::Title, &["title"][..]),
            (Field::Artist, &["artist", "performer"]),
            (Field::Album, &["album"]),
            (Field::Genre, &["genre"]),
            (
                Field::AlbumArtist,
                &["album_artist", "albumartist", "album artist", "aart"],
            ),
            (Field::Composer, &["composer"]),
            (
                Field::Lyricist,
                &["lyricist", "writer", "songwriter", "text"],
            ),
            (Field::Producer, &["producer"]),
            (Field::Publisher, &["publisher", "label", "organization"]),
            (
                Field::Release,
                &["date", "year", "release_date", "releaseyear"],
            ),
            (
                Field::OriginalYear,
                &[
                    "originaldate",
                    "originalyear",
                    "original_year",
                    "original_release_time",
                    "tdor",
                ],
            ),
            (Field::Isrc, &["isrc", "tsrc"]),
            (
                Field::MusicalKey,
                &["initialkey", "initial_key", "key", "tkey"],
            ),
            (Field::Narrator, &["narrator", "reader", "performer"]),
            (Field::Series, &["series", "show", "podcast"]),
            (
                Field::SeriesIndex,
                &["series-part", "series_index", "movement", "episode_id"],
            ),
            (Field::Tracker, &["tracker", "tracker_name"]),
            (Field::LoopType, &["loop_type", "looptype"]),
        ] {
            if let Some(s) = self.get(keys) {
                out.text(field, s)
            }
        }
    }

    fn measures(&self, out: &mut Summary) {
        for (field, keys, suffix) in [
            (Field::Tempo, &["bpm", "tbpm", "tempo"][..], " BPM"),
            (Field::Tuning, &["tuning", "tuning_frequency", "a4"], " Hz"),
            (Field::TrackGain, &["replaygain_track_gain"], " dB"),
            (Field::AlbumGain, &["replaygain_album_gain"], " dB"),
            (
                Field::Integrated,
                &["integrated_loudness", "loudness_integrated", "lufs"],
                " LUFS",
            ),
            (Field::LoudnessRange, &["loudness_range", "lra"], " LU"),
            (
                Field::TruePeak,
                &["true_peak_db", "true_peak_level"],
                " dBTP",
            ),
            (
                Field::DrRating,
                &["dynamic range", "dynamicrange", "dr", "dr_track"],
                "",
            ),
            (
                Field::Bookmark,
                &["bookmark_seconds", "playback_position_seconds"],
                " s",
            ),
        ] {
            if let Some(v) = self
                .get(keys)
                .and_then(|s| s.split_whitespace().next())
                .and_then(|s| s.parse::<f64>().ok())
            {
                out.measurement(field, v, format!("{v}{suffix}"))
            }
        }
    }

    fn indexes(&self, out: &mut Summary) {
        for (field, keys) in [
            (Field::Track, &["track", "tracknumber"][..]),
            (Field::Disc, &["disc", "discnumber"]),
            (Field::Beats, &["beats", "beat_count"]),
            (Field::LoopStart, &["loopstart", "loop_start"]),
            (Field::LoopEnd, &["loopend", "loop_end"]),
        ] {
            if let Some(s) = self.get(keys)
                && let Some(n) = s
                    .split('/')
                    .next()
                    .and_then(|v| v.trim().parse::<u32>().ok())
            {
                out.amount(field, n.into(), s.chars().take(40).collect())
            }
        }
        if let Some(v) = self
            .get(&["rootnote", "root_note", "midiunitynote"])
            .and_then(|s| s.parse::<u32>().ok())
        {
            wave::root(v, out)
        }
        if let Some(v) = self.get(&["compilation", "cpil", "tcmp"]) {
            match v.to_ascii_lowercase().as_str() {
                "1" | "yes" | "true" => out.flag(Field::Compilation, true),
                "0" | "no" | "false" => out.flag(Field::Compilation, false),
                _ => {}
            }
        }
        let direct = self.get(&["rating", "rate"]);
        if let Some(stars) = direct
            .or_else(|| self.get(&["fmps_rating"]))
            .and_then(|v| v.parse::<f64>().ok())
            .map(|n| if direct.is_some() { n } else { 5. * n })
            .filter(|v| (0.0..=5.0).contains(v))
        {
            out.measurement(Field::Rating, stars, format!("{stars:.1} ★"))
        }
    }
}

fn populate(probe: &Value, out: &mut Summary) {
    let Some(streams) = probe["streams"].as_array() else {
        return;
    };
    let Some(stream) = streams.iter().find(|s| s["codec_type"] == "audio") else {
        return;
    };
    let format = &probe["format"];
    let tags = Tags { format, stream };
    tags.labels(out);
    tags.measures(out);
    tags.indexes(out);
    if let Some(n) = format["chapter_count"].as_u64() {
        out.number(Field::Chapters, n)
    }
    out.flag(
        Field::Cover,
        streams
            .iter()
            .any(|s| s["disposition"]["attached_pic"] == 1),
    );
    let lyrics = [stream, format]
        .iter()
        .filter_map(|s| s["tags"].as_object())
        .any(|o| {
            o.iter().any(|(k, v)| {
                let key = k.to_ascii_lowercase();
                (key.starts_with("lyrics-")
                    || matches!(
                        key.as_str(),
                        "lyrics"
                            | "unsyncedlyrics"
                            | "unsynced lyrics"
                            | "syncedlyrics"
                            | "uslt"
                            | "sylt"
                    ))
                    && v.as_str().is_some_and(|s| !s.trim().is_empty())
            })
        });
    out.flag(Field::Lyrics, lyrics);
    if let (Some(a), Some(b)) = (out.count(Field::LoopStart), out.count(Field::LoopEnd)) {
        out.flag(Field::HasLoop, b > a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn album_order_is_numeric_and_raw_lyrics_never_enter_cells() {
        let value = serde_json::json!({"format":{"chapter_count":4,"tags":{"ALBUMARTIST":"Group","track":"10/24","replaygain_track_gain":"-6.4 dB","rating":"4"}},"streams":[{"codec_type":"audio","tags":{"BPM":"130.5","lyrics-eng":"not retained"}},{"codec_type":"video","disposition":{"attached_pic":1}}]});
        let mut out = Summary::default();
        populate(&value, &mut out);
        assert_eq!(out.count(Field::Track), Some(10));
        assert_eq!(out.cell(Field::Track), "10/24");
        assert_eq!(out.cell(Field::AlbumArtist), "Group");
        assert_eq!(out.cell(Field::Lyrics), "Yes");
        assert_eq!(out.cell(Field::Cover), "Yes");
        assert_eq!(out.cell(Field::Tempo), "130.5 BPM");
        assert_eq!(out.cell(Field::TrackGain), "-6.4 dB");
        assert_eq!(out.cell(Field::Rating), "4.0 ★");
        assert!(!format!("{out:?}").contains("not retained"));
    }
}
