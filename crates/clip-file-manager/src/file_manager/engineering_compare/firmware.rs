//! Compare the bytes actually declared at each target address. Gaps are
//! absent, including when the other file explicitly writes zeroes or 0xFF.
use super::{AtomicBool, Facts, File, Input, Ordering, Path, Ui};
use clip_file_formats::inspection::firmware::{self, Image, Segment};
use little_clip_core::file_format::lowercase_extension;
use std::io::Seek;

pub(super) fn load(
    path: &Path,
    file: &mut File,
    cancel: &AtomicBool,
    facts: &mut Facts,
) -> Option<Image> {
    let ext = lowercase_extension(path)?;
    match &*ext {
        "uf2" | "srec" | "s19" | "s28" | "s37" => (),
        "hex" if super::probe::recognize(file, path, cancel) == Some("hex") => (),
        _ => return None,
    }
    file.rewind().ok()?;
    match firmware::parse(file, &ext, cancel) {
        Ok(image) => {
            super::records::add(facts, firmware::inspect(&image, &ext));
            Some(image)
        }
        Err(error) => {
            facts.add("Address comparison unavailable", error);
            None
        }
    }
}

pub(super) fn pair(sources: &[Input], a: usize, b: usize) -> Option<[&Image; 2]> {
    Some([sources[a].firmware.as_ref()?, sources[b].firmware.as_ref()?])
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Changed,
    Left,
    Right,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Changed => "Changed",
            Self::Left => "Only in A",
            Self::Right => "Only in B",
        }
    }
}

struct Change {
    start: u64,
    end: u64,
    kind: Kind,
}

#[derive(Default)]
pub(super) struct Diff {
    changes: Vec<Change>,
    matched: u64,
    counts: [u64; 3],
    partial: bool,
    selected: usize,
    address: u64,
}

/// Advance only at span boundaries. In particular, a hole spanning gigabytes
/// costs the same as a one-byte gap and is never materialized or iterated.
fn span<'a>(segments: &mut &'a [Segment], at: u64) -> (Option<&'a [u8]>, u64) {
    while let Some((first, rest)) = segments.split_first() {
        if at < first.address {
            return (None, first.address);
        }
        let end = first.address + first.bytes.len() as u64;
        if at < end {
            return (Some(&first.bytes[(at - first.address) as usize..]), end);
        }
        *segments = rest;
    }
    (None, u64::MAX)
}

impl Diff {
    pub(super) fn new(images: [&Image; 2], cancel: &AtomicBool) -> Result<Self, String> {
        let [mut a, mut b] = images.map(|image| image.segments.as_slice());
        let mut result = Self::default();
        let mut at = 0;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("Comparison cancelled".into());
            }
            let (left, l) = span(&mut a, at);
            let (right, r) = span(&mut b, at);
            let end = l.min(r);
            if end == u64::MAX {
                break;
            }
            match (left, right) {
                (None, None) => (),
                (Some(_), None) => result.push(at, end, Kind::Left),
                (None, Some(_)) => result.push(at, end, Kind::Right),
                (Some(x), Some(y)) => {
                    let n = (end - at).min(65536) as usize;
                    result.compare(at, &x[..n], &y[..n]);
                    at += n as u64;
                    continue;
                }
            }
            at = end;
        }
        result.address = result
            .changes
            .first()
            .map(|r| r.start)
            .or_else(|| images[0].segments.first().map(|s| s.address))
            .unwrap_or(0);
        Ok(result)
    }

    fn compare(&mut self, start: u64, a: &[u8], b: &[u8]) {
        if a == b {
            self.matched += a.len() as u64;
            return;
        }
        let mut i = 0;
        while i < a.len() {
            let begin = i;
            while i < a.len() && a[i] != b[i] {
                i += 1;
            }
            if i > begin {
                self.push(start + begin as u64, start + i as u64, Kind::Changed);
            }
            let equal = i;
            while i < a.len() && a[i] == b[i] {
                i += 1;
            }
            self.matched += (i - equal) as u64;
        }
    }

    fn push(&mut self, start: u64, end: u64, kind: Kind) {
        self.counts[kind as usize] += end - start;
        if let Some(last) = self.changes.last_mut()
            && last.end == start
            && last.kind == kind
        {
            last.end = end;
        } else if self.changes.len() < 8192 {
            self.changes.push(Change { start, end, kind });
        } else {
            self.partial = true;
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, images: [&Image; 2], titles: [&str; 2]) {
        let [changed, left, right] = self.counts;
        if self.changes.is_empty() {
            ui.strong(format!(
                "Identical mapped bytes · {} bytes at the same addresses",
                self.matched
            ));
        } else {
            ui.strong(format!(
                "{changed} changed · {left} only in A · {right} only in B · {} matching bytes",
                self.matched
            ));
        }
        for ((name, title), image) in ["A", "B"].into_iter().zip(titles).zip(images) {
            let entry = image
                .entry
                .map_or_else(|| "unspecified".into(), |addr| format!("0x{addr:08X}"));
            let family = image
                .family
                .map_or_else(String::new, |id| format!(" · family 0x{id:08X}"));
            ui.add(
                egui::Label::new(format!("{name}   {title} · entry {entry}{family}")).truncate(),
            );
        }
        if images[0].entry != images[1].entry {
            ui.weak("Entry addresses differ or one is unspecified.");
        }
        if matches!((images[0].family,images[1].family),(Some(a),Some(b)) if a!=b) {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Different UF2 target families. Matching bytes do not establish compatibility.",
            );
        }
        self.bytes(ui, images);
        if self.changes.is_empty() {
            return;
        }
        ui.separator();
        if self.partial {
            ui.weak("Showing the first 8,192 differing ranges. Counts cover both complete images.");
        }
        let h = ui.spacing().interact_size.y;
        egui::ScrollArea::vertical()
            .id_salt("firmware changes")
            .min_scrolled_height(0.)
            .show_rows(ui, h, self.changes.len(), |ui, rows| {
                for i in rows {
                    let r = &self.changes[i];
                    let n = r.end - r.start;
                    let unit = if n == 1 { "byte " } else { "bytes" };
                    let label = format!(
                        "0x{:08X} – 0x{:08X}     {n:>8} {unit}     {}",
                        r.start,
                        r.end - 1,
                        r.kind.label()
                    );
                    if ui
                        .selectable_label(
                            i == self.selected,
                            egui::RichText::new(label).monospace(),
                        )
                        .clicked()
                    {
                        self.selected = i;
                        self.address = r.start;
                    }
                }
            });
    }

    fn bytes(&mut self, ui: &mut Ui, images: [&Image; 2]) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Address");
            ui.add(
                egui::DragValue::new(&mut self.address)
                    .range(0..=u32::MAX as u64)
                    .hexadecimal(8, false, true),
            );
            if ui.button("−16").clicked() {
                self.address = self.address.saturating_sub(16);
            }
            if ui.button("+16").clicked() {
                self.address = (self.address + 16).min(u32::MAX as u64);
            }
            ui.weak("··  no byte at this address");
        });
        let base = self.address & !15;
        let [a, b] = images.map(|image| line(image, base));
        egui::ScrollArea::horizontal()
            .id_salt("address byte pair")
            .show(ui, |ui| {
                for (label, values) in [("A", a), ("B", b)] {
                    ui.horizontal(|ui| {
                        ui.monospace(format!("{label}  {base:08X}"));
                        for (i, value) in values.iter().enumerate() {
                            let text = value.map_or_else(|| "··".into(), |v| format!("{v:02X}"));
                            let mut text = egui::RichText::new(text).monospace();
                            if a[i] != b[i] {
                                text = text.color(ui.visuals().warn_fg_color).strong();
                            }
                            if base + i as u64 == self.address {
                                text = text.underline();
                            }
                            ui.label(text)
                                .on_hover_text(format!("0x{:08X}", base + i as u64));
                        }
                        let ascii: String = values
                            .into_iter()
                            .map(|byte| match byte {
                                Some(v @ 32..=126) => char::from(v),
                                Some(_) => '.',
                                None => '·',
                            })
                            .collect();
                        ui.monospace(ascii);
                    });
                }
            });
    }
}

fn line(image: &Image, at: u64) -> [Option<u8>; 16] {
    let index = image
        .segments
        .partition_point(|s| s.address + s.bytes.len() as u64 <= at);
    let mut remaining = &image.segments[index..];
    std::array::from_fn(|i| span(&mut remaining, at + i as u64).0.map(|s| s[0]))
}

#[cfg(test)]
mod tests {
    use super::super::{Mode, Viewer};
    use super::*;

    #[test]
    fn comparison_uses_mapped_addresses_across_containers_and_declines_invalid_inputs() {
        let dir = tempfile::tempdir().unwrap();
        let paths =
            ["base.hex", "other.s19", "board.uf2", "broken.hex"].map(|name| dir.path().join(name));
        std::fs::write(&paths[0], ":04200000FF010002DA\n:00000001FF\n").unwrap();
        std::fs::write(&paths[1], "S1072000FF010002D6\nS9032000DC\n").unwrap();
        let mut block = [0u8; 512];
        for (offset, value) in [
            (0, 0x0A324655u32),
            (4, 0x9E5D5157),
            (12, 0x2000),
            (16, 4),
            (24, 1),
            (508, 0x0AB16F30),
        ] {
            block[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        block[32..36].copy_from_slice(&[255, 1, 0, 2]);
        std::fs::write(&paths[2], block).unwrap();
        std::fs::write(&paths[3], ":04200000FF01000200\n:00000001FF\n").unwrap();
        let viewer = Viewer::load(paths.to_vec(), &AtomicBool::new(false)).unwrap();
        assert!(viewer.mode == Mode::Firmware);
        for i in [1, 2] {
            let diff = viewer.flash[i].as_ref().unwrap();
            assert_eq!(diff.matched, 4);
            assert_eq!(diff.counts, [0; 3]);
            assert!(diff.changes.is_empty());
        }
        assert!(viewer.flash[3].is_none());
    }

    #[test]
    fn sparse_ranges_preserve_explicit_fill_bytes_and_final_address() {
        let mut a = Image::default();
        a.segments = vec![
            Segment {
                address: 0,
                bytes: vec![0, 1, 2, 3, 4],
            },
            Segment {
                address: 0xffff_ffff,
                bytes: vec![255],
            },
        ];
        let mut b = Image::default();
        b.segments = vec![Segment {
            address: 1,
            bytes: vec![1, 7, 8, 4, 255],
        }];
        let diff = Diff::new([&a, &b], &AtomicBool::new(false)).unwrap();
        assert_eq!(diff.counts, [2, 2, 1]);
        assert_eq!(diff.matched, 2);
        assert_eq!(diff.changes.len(), 4);
        assert_eq!(diff.changes[1].start, 2);
        assert_eq!(diff.changes[1].end, 4);
        assert_eq!(diff.changes[3].end, 1 << 32);
        assert_eq!(line(&a, 0xffff_fffe)[..3], [None, Some(255), None]);
        assert!(Diff::new([&a, &b], &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn bounded_range_list_keeps_complete_totals_across_chunks() {
        let mut a = Image::default();
        let mut b = Image::default();
        a.segments.push(Segment {
            address: 0,
            bytes: vec![0; 80_000],
        });
        b.segments.push(Segment {
            address: 0,
            bytes: [0, 1].repeat(40_000),
        });
        let diff = Diff::new([&a, &b], &AtomicBool::new(false)).unwrap();
        assert_eq!(diff.matched, 40_000);
        assert_eq!(diff.counts, [40_000, 0, 0]);
        assert!(diff.partial);
        assert_eq!(diff.changes.len(), 8192);
    }
}
