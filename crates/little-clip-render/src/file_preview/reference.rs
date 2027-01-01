//! Passive previews of reference files supplied through the clipboard.

#[cfg(test)]
mod tests;
mod visual;

use super::{Preview, Summary, raster};
use clip_file_formats::reference::{self, Content, Track, score::Mark};
use little_clip_core::{
    file_format::lowercase_extension,
    file_source::{ReadCheck, read_held_snapshot},
};
use std::{
    borrow::Cow,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

fn extension(path: &Path) -> Option<Cow<'_, str>> {
    let ext = lowercase_extension(path)?;
    matches!(
        ext.as_ref(),
        "act"
            | "ase"
            | "cube"
            | "gpl"
            | "pal"
            | "aseprite"
            | "vcard"
            | "vcf"
            | "abc"
            | "ily"
            | "ly"
            | "musicxml"
            | "mxl"
            | "asx"
            | "cue"
            | "m3u"
            | "m3u8"
            | "pls"
            | "xspf"
            | "gdoc"
            | "gdraw"
            | "gform"
            | "gsheet"
            | "gslides"
            | "url"
            | "webloc"
    )
    .then_some(ext)
}

pub(super) fn candidate(path: &Path) -> bool {
    extension(path).is_some()
}

pub(super) fn load(path: &Path, cancel: &AtomicBool) -> Option<Preview> {
    let ext = extension(path)?;
    let limit = match ext.as_ref() {
        "act" | "ase" | "aseprite" | "cube" | "gpl" | "pal" => 32 << 20,
        _ => 4 << 20,
    };
    let (mut file, held) = ReadCheck::default().open(path, None, cancel).ok()?;
    let (bytes, _) = read_held_snapshot(&mut file, limit).ok()?;
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let document =
        if matches!(ext.as_ref(), "ase" | "aseprite") && reference::sprite::recognizes(&bytes) {
            reference::sprite::render(bytes, None, cancel).ok()?
        } else {
            reference::parse(path, &bytes).ok()?
        };
    let preview = card(document, &ext)?;
    held.check_file(&file).ok()?;
    (!cancel.load(Ordering::Relaxed)).then_some(preview)
}

fn card(doc: reference::Preview, ext: &str) -> Option<Preview> {
    let summary = match doc.content {
        Content::Swatches(swatches) => return visual::swatches(&swatches).map(Preview::thumbnail),
        Content::Chart => return raster::fitted(doc.image?, false).map(Preview::thumbnail),
        Content::Sprite(animation) => {
            return visual::frame(&animation, doc.image?).map(Preview::thumbnail);
        }
        Content::Score(marks) => score(&doc.title, &marks),
        Content::Playlist(tracks) => playlist(&doc.title, ext, &tracks),
        Content::Inspection(report) => {
            let mut summary = Summary::new(report.title, report.summary);
            let timeline = report.rows.iter().filter(|row| row.span.is_some());
            let metadata = report.rows.iter().filter(|row| row.span.is_none());
            for row in timeline.chain(metadata).take(6) {
                summary.row(&row.name, &row.value);
            }
            summary
        }
        Content::Lines(fields) => {
            let mut summary = Summary::new(doc.title, "vCard contact");
            for (label, value) in fields
                .iter()
                .filter(|(name, _)| name != "Formatted name")
                .take(6)
            {
                summary.row(label, value);
            }
            summary
        }
        Content::Link(address) => {
            let mut summary = Summary::new(doc.title, "Web shortcut");
            summary.row("Address", address);
            summary
        }
        Content::Html(..) => return None,
    };
    Some(Preview::Summary(summary))
}

fn playlist(title: &str, ext: &str, tracks: &[Track]) -> Summary {
    let subtitle = if ext == "cue" {
        format!("{} audio tracks", tracks.len())
    } else {
        format!("{} playlist", ext.to_uppercase())
    };
    let mut summary = Summary::new(title, subtitle);
    for (index, track) in tracks.iter().take(6).enumerate() {
        let number = track.number.map_or(index + 1, usize::from);
        summary.row(format!("Track {number}"), &track.label);
    }
    summary
}

fn score(title: &str, marks: &[Mark]) -> Summary {
    let mut low = i16::MAX;
    let mut high = i16::MIN;
    let [mut notes, mut rests, mut bars] = [0, 0, 0];
    for mark in marks {
        match mark {
            Mark::Note { step, alter, .. } => {
                notes += 1;
                let degree = [0, 2, 4, 5, 7, 9, 11][step.rem_euclid(7) as usize];
                let pitch = step.div_euclid(7) * 12 + degree + i16::from(*alter);
                low = low.min(pitch);
                high = high.max(pitch);
            }
            Mark::Rest => rests += 1,
            Mark::Bar => bars += 1,
        }
    }
    let pitch = |pitch: i16| {
        let name = [
            "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
        ][pitch.rem_euclid(12) as usize];
        format!("{name}{}", pitch.div_euclid(12) + 4)
    };
    let mut summary = Summary::new(title, "Parsed notation");
    summary.row("Notes", notes.to_string());
    summary.row("Rests", rests.to_string());
    summary.row("Bar lines", bars.to_string());
    if notes != 0 {
        summary.row("Pitch range", format!("{} – {}", pitch(low), pitch(high)));
    }
    summary
}
