//! Reduce a decoded document to the small amount of data that fits on a card.
use super::{Format, Preview};
use clip_file_formats::{cartridge, inspection::binary};
use little_clip_core::file_source::{FileSource, ReadCheck};
use std::{fs::File, os::unix::fs::FileExt, path::Path, sync::atomic::AtomicBool};

pub(crate) struct Summary {
    pub title: String,
    pub subtitle: String,
    pub rows: Vec<(String, String)>,
    pub bars: Vec<f32>,
    /// Named inputs, including absent siblings that could change the preview.
    pub(super) companions: Vec<(std::path::PathBuf, Option<FileSource>)>,
}

// Preview strings can come from untrusted, arbitrarily large archive fields.
// Bound the work as well as the retained string size.
fn line(value: impl AsRef<str>) -> String {
    value
        .as_ref()
        .chars()
        .take(192)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_owned()
}

impl Summary {
    pub(super) fn new(title: impl AsRef<str>, subtitle: impl AsRef<str>) -> Self {
        Self {
            title: line(title),
            subtitle: line(subtitle),
            rows: Vec::new(),
            bars: Vec::new(),
            companions: Vec::new(),
        }
    }

    pub(super) fn row(&mut self, label: impl AsRef<str>, value: impl AsRef<str>) {
        if self.rows.len() < 6 {
            let row = (line(label), line(value));
            if !row.0.is_empty() || !row.1.is_empty() {
                self.rows.push(row);
            }
        }
    }
}

pub(super) fn candidate(path: &Path) -> bool {
    binary::known(path) || Format::for_path(path) == Some(Format::Cartridge)
}

pub(super) fn load(path: &Path, cancel: &AtomicBool) -> Option<Preview> {
    if Format::for_path(path) == Some(Format::Cartridge) {
        let cart = cartridge::Document::read(path, cancel).ok()?;
        let mut card = Summary::new(cartridge::platform_name(cart.platform), cart.title);
        if let Some(notice) = cart.notices.first() {
            card.row("Notice", notice);
        }
        for (label, value) in cart.facts.into_iter().take(6) {
            card.row(label, value);
        }
        return Some(Preview::Summary(card));
    }
    if !binary::known(path) {
        return None;
    }
    let (file, source) = ReadCheck::default().open(path, None, cancel).ok()?;
    let card = bytes(&file)?;
    source.check_file(&file).ok()?;
    Some(Preview::Summary(card))
}

fn bytes(file: &File) -> Option<Summary> {
    let layout = binary::Layout::read(file).ok()?;
    let count = layout.size.min(64 << 10);
    let mut sample = vec![0; count as usize];
    file.read_exact_at(&mut sample, 0).ok()?;
    let mut builder = binary::Builder::new(count);
    builder.push(&sample);
    let profile = builder.finish();
    let range = if layout.size > count {
        "First 64 KiB"
    } else {
        "Whole file"
    };
    let mut card = Summary::new(
        layout.description,
        format!("{range} · {:.2} bits/byte", profile.total.entropy),
    );
    let peak = profile
        .histogram
        .iter()
        .max()
        .copied()
        .unwrap_or_default()
        .max(1) as f32;
    card.bars = profile.histogram.map(|n| (n as f32 / peak).sqrt()).to_vec();
    if layout.sections.is_empty() {
        card.row(
            "Distinct bytes",
            profile
                .histogram
                .iter()
                .filter(|&&n| n > 0)
                .count()
                .to_string(),
        );
        let prefix = sample
            .iter()
            .take(8)
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(" ");
        card.row("Header", prefix);
    }
    for section in layout.sections.into_iter().take(6) {
        card.row(
            section.name,
            format!(
                "0x{:08X} · {} B",
                section.start,
                section.end - section.start
            ),
        );
    }
    Some(card)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ScreenRenderer;
    use little_clip_core::ClipItem;
    use std::fs;

    #[test]
    fn copied_binary_uses_bounded_profile_and_invalidates_cached_cards() {
        let renderer = ScreenRenderer::fallback(Default::default());
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("module.wasm");
        fs::write(&path, b"\0asm\x01\0\0\0\x0a\x01\0").unwrap();
        // A recognized local path is classified as a file at ingestion.
        // Plain text payloads must not trigger additional readers.
        let item = ClipItem::from_text(path.to_str().unwrap());
        let mut plain = item.clone();
        plain.payload = little_clip_core::ClipPayload::Text(path.to_string_lossy().into_owned());
        assert!(renderer.file_preview(&plain).is_none());
        let preview = renderer.file_preview(&item).unwrap();
        let Preview::Summary(card) = preview.as_ref() else {
            panic!("Binary card")
        };
        assert!(card.title.contains("WebAssembly"));
        assert!(card.rows[0].0.contains("Code"));
        assert_eq!(card.bars.len(), 256);

        let new = root.path().join("replacement");
        fs::write(&new, vec![0; 65_537]).unwrap();
        fs::rename(new, &path).unwrap();
        let next = renderer.file_preview(&item).unwrap();
        let Preview::Summary(card) = next.as_ref() else {
            panic!("Updated card")
        };
        assert!(card.subtitle.starts_with("First 64 KiB"));
        assert_eq!(card.bars[0], 1.);
        assert!(card.bars[1..].iter().all(|&v| v == 0.));
        assert!(
            renderer
                .file_preview(&ClipItem::from_files(vec![path.clone(), path]))
                .is_none()
        );
    }

    #[test]
    fn copied_cartridge_uses_header_not_filename() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("test.z64");
        let mut bytes = [0; 64];
        bytes[..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        bytes[32..39].copy_from_slice(b"HORIZON");
        bytes[59..63].copy_from_slice(b"NABE");
        fs::write(&path, bytes).unwrap();
        let renderer = ScreenRenderer::fallback(Default::default());
        let card = renderer
            .file_preview(&ClipItem::from_single_file(&path))
            .unwrap();
        let Preview::Summary(summary) = card.as_ref() else {
            panic!("Expected ROM header")
        };
        assert_eq!(summary.title, "Nintendo 64");
        assert_eq!(summary.subtitle, "HORIZON");
        assert!(summary.rows.iter().any(|(_, v)| v == "NABE"));
    }

    #[test]
    fn karaoke_and_riff_midi_reuse_the_note_view() {
        let root = tempfile::tempdir().unwrap();
        let renderer = ScreenRenderer::fallback(Default::default());
        let score =
            b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk\0\0\0\x0c\0\x90\x3c\x5a\x60\x80\x3c\0\0\xff\x2f\0";
        let len = score.len() as u32;
        let riff = [
            b"RIFF".as_slice(),
            &(len + 12).to_le_bytes(),
            b"RMIDdata",
            &len.to_le_bytes(),
            score,
        ]
        .concat();
        for (name, bytes) in [("song.kar", score.as_slice()), ("track.RMI", &riff)] {
            let path = root.path().join(name);
            fs::write(&path, bytes).unwrap();
            let item = ClipItem::from_files(vec![path]);
            assert!(
                matches!(renderer.file_preview(&item).as_deref(), Some(Preview::Midi(score)) if score.notes.len()==1),
                "{name}"
            );
        }
    }
}
