//! Metadata from the saved score, independent of the short staff excerpt.
//! Never evaluate LilyPond, follow includes, or synthesize a MIDI performance.
mod midi;
mod xml;

use super::{bytes, packages, visual};
use crate::reference::score::{self, Mark};
use std::{fs::File, sync::atomic::AtomicBool};

/// Score totals are absent when only a short excerpt is available.
#[derive(Default, Debug)]
pub struct Inventory {
    pub title: String,
    pub composer: String,
    pub meter: String,
    pub key: String,
    pub tempo: Option<f64>,
    pub notes: Option<usize>,
    pub measures: Option<usize>,
    pub parts: Option<usize>,
    pub tracks: Option<usize>,
    pub range: Option<(u8, u8)>,
    pub scale: Option<(usize, f64)>,
}

impl Inventory {
    fn pitch(&mut self, key: u8) {
        let (low, high) = self.range.get_or_insert((key, key));
        *low = (*low).min(key);
        *high = (*high).max(key);
    }
    fn signature(&mut self, fifths: i8, mode: Option<&str>) {
        let count = fifths.unsigned_abs();
        self.key = match fifths {
            0 => "0 accidentals".into(),
            -7..=-1 => format!("{count} flat{}", if count > 1 { "s" } else { "" }),
            1..=7 => format!("{count} sharp{}", if count > 1 { "s" } else { "" }),
            _ => return,
        };
        if let Some(mode) = mode.filter(|m| !m.is_empty()) {
            self.key.push(' ');
            self.key.push_str(mode)
        }
    }
}

/// Read notation or tuning properties from one ordinary guarded file.
pub fn inventory(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Inventory, String> {
    if ext == "mscz" {
        return xml::read(&packages::document(file, ext, None)?);
    }
    let data = bytes(file, 8 << 20)?;
    match ext {
        "mid" | "midi" | "kar" | "rmi" => midi::read(&data, cancel),
        "musicxml" => xml::read(&data),
        "mxl" => xml::read(&score::unpack(&data)?),
        "scl" | "scala" => {
            let (title, scale) = visual::tuning::parse_scale(&data, None, cancel)?;
            Ok(Inventory {
                title,
                scale: scale.cents.last().map(|&c| (scale.cents.len() - 1, c)),
                ..Default::default()
            })
        }
        "abc" | "ly" | "ily" => text(
            ext,
            std::str::from_utf8(&data)
                .map_err(|e| e.to_string())?
                .trim_start_matches('\u{feff}'),
        ),
        _ => Err("Unsupported notation".into()),
    }
}

fn text(ext: &str, source: &str) -> Result<Inventory, String> {
    let mut summary = Inventory::default();
    let value = |tag: &str| {
        source
            .lines()
            .map(str::trim_start)
            .find_map(|line| {
                let tail = line.strip_prefix(tag)?.split('%').next()?.trim();
                if ext == "abc" {
                    Some(tail)
                } else {
                    tail.strip_prefix('=')?
                        .trim()
                        .strip_prefix('"')?
                        .split_once('"')
                        .map(|p| p.0)
                }
            })
            .unwrap_or_default()
            .to_owned()
    };
    if ext == "abc" {
        summary.title = value("T:");
        summary.composer = value("C:");
        summary.meter = value("M:");
        summary.key = value("K:");
    } else {
        summary.title = value("title");
        summary.composer = value("composer");
    }
    let notes = score::marks(ext, source)?;
    if notes.len() < score::EXCERPT_LIMIT {
        summary.notes = Some(
            notes
                .iter()
                .filter(|m| matches!(m, Mark::Note { .. }))
                .count(),
        )
        .filter(|&n| n > 0);
    }
    Ok(summary)
}
