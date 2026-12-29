use super::{Content, Preview, Track, TrackSpan};
use std::time::Duration;

#[derive(Default)]
struct Chapter<'a> {
    source: &'a str,
    number: u8,
    audio: bool,
    title: &'a str,
    start: Option<Duration>,
}

impl<'a> Chapter<'a> {
    fn new(source: &'a str, args: &str) -> Result<Self, String> {
        let mut fields = args.split_ascii_whitespace();
        let number = fields
            .next()
            .and_then(|s| s.parse::<u8>().ok())
            .filter(|number| (1..=99).contains(number))
            .ok_or("Invalid CUE track number")?;
        Ok(Self {
            source,
            number,
            audio: fields
                .next()
                .is_some_and(|mode| mode.eq_ignore_ascii_case("AUDIO")),
            ..Default::default()
        })
    }

    fn index(&mut self, args: &str) -> Result<(), String> {
        if let Some(("01", time)) = args.split_once(char::is_whitespace) {
            if self.start.is_some() {
                return Err("Duplicate CUE track start".into());
            }
            self.start = Some(timestamp(time.trim()).ok_or("Invalid CUE track start")?);
        }
        Ok(())
    }
}

pub(super) fn parse(text: &str) -> Result<Preview, String> {
    let mut tracks = Vec::new();
    let mut album = "";
    let mut performer = "";
    let mut source = "";
    let mut chapter = Chapter::default();
    let mut previous = None;
    for line in text.lines().map(str::trim) {
        let Some((command, args)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        let args = args.trim();
        match command.to_ascii_uppercase().as_str() {
            "FILE" => {
                append(&mut tracks, &chapter, &mut previous)?;
                chapter = Chapter::default();
                previous = None;
                source = file_name(args).ok_or("Invalid CUE file reference")?;
            }
            "TRACK" => {
                append(&mut tracks, &chapter, &mut previous)?;
                chapter = Chapter::new(source, args)?;
            }
            "TITLE" if chapter.number != 0 => chapter.title = args.trim_matches('"'),
            "TITLE" => album = args.trim_matches('"'),
            "PERFORMER" if chapter.number == 0 => performer = args.trim_matches('"'),
            "INDEX" if chapter.number != 0 => chapter.index(args)?,
            _ => {}
        }
    }
    append(&mut tracks, &chapter, &mut previous)?;
    if tracks.is_empty() {
        return Err("No audio tracks found in the cue sheet".into());
    }
    Ok(Preview::new(
        album_title(album, performer),
        Content::Playlist(tracks),
    ))
}

fn album_title(album: &str, performer: &str) -> String {
    let title = [album, performer]
        .into_iter()
        .filter(|part| !part.is_empty())
        .map(|part| part.chars().take(100).collect::<String>())
        .collect::<Vec<_>>()
        .join(" · ");
    if title.is_empty() {
        "Cue sheet".to_owned()
    } else {
        title
    }
}

fn file_name(args: &str) -> Option<&str> {
    match args.strip_prefix('"') {
        Some(quoted) => {
            let (path, kind) = quoted.split_once('"')?;
            (!path.is_empty() && !kind.trim().is_empty()).then_some(path)
        }
        None => args
            .rsplit_once(char::is_whitespace)
            .map(|(path, _)| path.trim()),
    }
    .filter(|path| !path.is_empty() && path.len() <= 4096)
}

fn timestamp(time: &str) -> Option<Duration> {
    let (minutes, rest) = time.split_once(':')?;
    let (seconds, frames) = rest.split_once(':')?;
    let minutes = minutes.parse::<u16>().ok()?;
    let seconds = seconds.parse::<u8>().ok()?;
    let frames = frames.parse::<u8>().ok()?;
    if seconds >= 60 || frames >= 75 {
        return None;
    }
    Some(Duration::new(
        u64::from(minutes) * 60 + u64::from(seconds),
        u32::from(frames) * 40_000_000 / 3,
    ))
}

fn append(
    tracks: &mut Vec<Track>,
    chapter: &Chapter<'_>,
    previous: &mut Option<usize>,
) -> Result<(), String> {
    if chapter.number == 0 {
        return Ok(());
    }
    let start = chapter.start.ok_or("CUE track is missing INDEX 01")?;
    if let Some(index) = previous.take()
        && let Some(span) = &mut tracks[index].span
    {
        if start <= span.start {
            return Err("CUE track starts must increase within a file".into());
        }
        span.end = Some(start);
    }
    if chapter.audio {
        if chapter.source.is_empty() || tracks.len() >= 512 {
            return Err("CUE audio track is missing a file or exceeds the track limit".into());
        }
        let mut track = super::track(chapter.source, Some(chapter.title));
        let secs = start.as_secs();
        let frames = (u64::from(start.subsec_nanos()) * 75 + 500_000_000) / 1_000_000_000;
        track.label = format!(
            "{:02}:{:02}:{frames:02}  {}",
            secs / 60,
            secs % 60,
            track.label
        );
        track.number = Some(chapter.number);
        track.span = Some(TrackSpan { start, end: None });
        *previous = Some(tracks.len());
        tracks.push(track);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cue_chapters_keep_exact_cd_frames_and_reset_at_each_file() {
        let preview = parse("PERFORMER \"Example\"\nTITLE \"Harbor\"\nFILE \"side one.flac\" WAVE\n TRACK 01 AUDIO\n TITLE \"Morning\"\n INDEX 01 00:00:00\n TRACK 02 AUDIO\n INDEX 00 00:01:00\n INDEX 01 00:02:37\nFILE side-two.flac WAVE\n TRACK 03 AUDIO\n INDEX 01 00:00:00\n").unwrap();
        assert_eq!(preview.title, "Harbor · Example");
        let Content::Playlist(tracks) = preview.content else {
            panic!("expected tracks")
        };
        assert_eq!(tracks.len(), 3);
        assert_eq!(tracks[0].label, "00:00:00  Morning");
        assert_eq!(tracks[0].source, "side one.flac");
        let end = Duration::new(2, 493_333_333);
        assert_eq!(
            tracks[0].span,
            Some(TrackSpan {
                start: Duration::ZERO,
                end: Some(end)
            })
        );
        assert_eq!(
            tracks[1].span,
            Some(TrackSpan {
                start: end,
                end: None
            })
        );
        assert_eq!(tracks[2].source, "side-two.flac");
        assert_eq!(tracks[2].number, Some(3));
        assert_eq!(tracks[2].span.unwrap().start, Duration::ZERO);
    }

    #[test]
    fn cue_rejects_missing_invalid_or_reversed_starts() {
        assert!(parse("FILE t.wav WAVE\nTRACK 01 AUDIO").is_err());
        assert!(parse("FILE t.wav WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:75").is_err());
        assert!(parse("FILE t.wav WAVE\nTRACK 01 AUDIO\nINDEX 01 00:01:00\nTRACK 02 AUDIO\nINDEX 01 00:00:00").is_err());
    }
}
