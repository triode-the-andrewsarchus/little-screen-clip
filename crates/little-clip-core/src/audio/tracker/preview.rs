//! Bounded tracker event excerpts. Sample payloads and plug-in data are skipped.
mod formats;
use super::{HEADER_BYTES, format};
use crate::file_source::FileSource;
use std::{
    fs::File,
    os::unix::fs::FileExt,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_ORDERS: usize = 64;
const MAX_PATTERNS: usize = 12;
const MAX_ROWS: usize = 12;
const MAX_CHANNELS: usize = 8;
const MAX_VOICES: usize = 64;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackerPreview {
    pub orders: Vec<u16>,
    pub patterns: Vec<TrackerPattern>,
    pub voices: Vec<TrackerVoice>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackerPattern {
    pub index: u16,
    pub row_count: u16,
    pub channel_count: u8,
    pub rows: Vec<Vec<TrackerCell>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackerCell {
    pub channel: u8,
    pub note: String,
    pub instrument: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackerVoice {
    pub number: u16,
    pub kind: &'static str,
    pub name: String,
}

impl TrackerPattern {
    /// Formats the available rows in the module's channel order.
    pub fn grid(&self, rows: usize, channels: u8) -> String {
        use std::fmt::Write;
        let mut output = String::new();
        for (index, row) in self.rows.iter().take(rows).enumerate() {
            let _ = write!(output, "{index:02} ");
            for channel in 0..self.channel_count.min(channels) {
                if let Some(cell) = row.iter().find(|cell| cell.channel == channel) {
                    let note = if cell.note.is_empty() {
                        "···"
                    } else {
                        &cell.note
                    };
                    let instrument = cell
                        .instrument
                        .map_or_else(|| "··".into(), |id| format!("{id:02X}"));
                    let _ = write!(output, " │ {note:>3} {instrument}");
                } else {
                    output.push_str(" │ ··· ··");
                }
            }
            output.push('\n');
        }
        output
    }
}

/// Reads a short arrangement and instrument excerpt from a pinned tracker file.
///
/// Call on a background worker. Returns `None` for unsupported or invalid content.
pub fn read_tracker_preview(file: &File, cancelled: &AtomicBool) -> Option<TrackerPreview> {
    let source = FileSource::capture_file(file).ok()?;
    let header_bytes = file.metadata().ok()?.len().min(HEADER_BYTES as u64) as usize;
    let reader = Reader { file, cancelled };
    let header = reader.bytes(0, header_bytes)?;
    let result = match format(&header)? {
        "mod" => formats::protracker(&reader, &header),
        "xm" => formats::fasttracker(&reader, &header),
        "s3m" => formats::scream_tracker(&reader, &header),
        "it" => formats::impulse_tracker(&reader, &header),
        _ => None,
    }?;
    source.check_file(file).ok()?;
    (!cancelled.load(Ordering::Relaxed)).then_some(result)
}

struct Reader<'a> {
    file: &'a File,
    cancelled: &'a AtomicBool,
}
impl Reader<'_> {
    fn bytes(&self, offset: usize, size: usize) -> Option<Vec<u8>> {
        if self.cancelled.load(Ordering::Relaxed) || size > u16::MAX as usize {
            return None;
        }
        let mut bytes = vec![0; size];
        self.file.read_exact_at(&mut bytes, offset as u64).ok()?;
        Some(bytes)
    }
}

fn word(bytes: &[u8], offset: usize) -> Option<usize> {
    Some(u16::from_le_bytes(bytes.get(offset..offset + 2)?.try_into().ok()?) as usize)
}

fn dword(bytes: &[u8], offset: usize) -> Option<usize> {
    Some(u32::from_le_bytes(bytes.get(offset..offset + 4)?.try_into().ok()?) as usize)
}

fn orders(bytes: &[u8], count: usize) -> Vec<u16> {
    bytes
        .iter()
        .take(MAX_ORDERS)
        .take_while(|&&pattern| pattern != 255)
        .filter(|&&pattern| usize::from(pattern) < count && pattern < 254)
        .map(|&pattern| u16::from(pattern))
        .collect()
}

fn choices(orders: &[u16], fallback: usize) -> Vec<usize> {
    let mut selected = Vec::new();
    for pattern in orders
        .iter()
        .map(|&pattern| usize::from(pattern))
        .chain(0..fallback)
    {
        if !selected.contains(&pattern) {
            selected.push(pattern);
        }
        if selected.len() == MAX_PATTERNS {
            break;
        }
    }
    selected
}

fn voice(number: usize, kind: &'static str, bytes: &[u8]) -> TrackerVoice {
    let name: String =
        String::from_utf8_lossy(bytes.split(|&byte| byte == 0).next().unwrap_or_default())
            .trim()
            .chars()
            .filter(|character| !character.is_control())
            .collect();
    TrackerVoice {
        number: (number + 1) as u16,
        kind,
        name,
    }
}

fn pattern(index: usize, rows: usize, channels: usize) -> TrackerPattern {
    TrackerPattern {
        index: index as u16,
        row_count: rows as u16,
        channel_count: channels.min(MAX_CHANNELS) as u8,
        rows: vec![Vec::new(); rows.min(MAX_ROWS)],
    }
}

fn cell(rows: &mut [Vec<TrackerCell>], row: usize, channel: usize, note: String, instrument: u8) {
    if channel < MAX_CHANNELS
        && (!note.is_empty() || instrument != 0)
        && let Some(row) = rows.get_mut(row)
    {
        let cell = TrackerCell {
            channel: channel as u8,
            note,
            instrument: (instrument != 0).then_some(instrument),
        };
        if let Some(existing) = row
            .iter_mut()
            .find(|existing| existing.channel == cell.channel)
        {
            *existing = cell;
        } else {
            row.push(cell);
        }
    }
}

fn pitch(note: u8) -> String {
    let names = [
        "C-", "C#", "D-", "D#", "E-", "F-", "F#", "G-", "G#", "A-", "A#", "B-",
    ];
    format!("{}{}", names[note as usize % 12], note / 12)
}

fn next(input: &mut &[u8], size: usize) -> Option<u8> {
    let (bytes, rest) = input.split_at_checked(size)?;
    *input = rest;
    Some(bytes.first().copied().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_tracker_fixtures_expose_orders_note_rows_and_voice_names() {
        let cancelled = AtomicBool::new(false);
        for (extension, note, voice) in [
            ("mod", "428", "Sine wave"),
            ("xm", "C-4", "Sine wave"),
            ("s3m", "C-4", "Sine sample"),
            ("it", "C-5", "Sine sample"),
        ] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("tests/fixtures/audio/synthetic.{extension}"));
            let file = crate::kernel_interface::open_content(&path, true).unwrap();
            let tracker = read_tracker_preview(&file, &cancelled)
                .unwrap_or_else(|| panic!("tracker preview unavailable for {extension}"));
            assert_eq!(tracker.orders, [0]);
            assert_eq!(tracker.patterns[0].row_count, 64);
            assert_eq!(tracker.patterns[0].rows.len(), MAX_ROWS);
            let cell = &tracker.patterns[0].rows[0][0];
            assert_eq!(
                (cell.channel, cell.note.as_str(), cell.instrument),
                (0, note, Some(1))
            );
            assert!(tracker.patterns[0].grid(1, 2).contains(note));
            assert!(tracker.voices.iter().any(|entry| entry.name == voice));
            assert!(read_tracker_preview(&file, &AtomicBool::new(true)).is_none());
        }
    }

    #[test]
    fn repeated_events_leave_at_most_one_cell_per_channel() {
        let mut excerpt = pattern(0, 64, 8);
        for _ in 0..100 {
            cell(&mut excerpt.rows, 0, 0, "C-4".into(), 1);
        }
        assert_eq!(excerpt.rows[0].len(), 1);
    }
}
