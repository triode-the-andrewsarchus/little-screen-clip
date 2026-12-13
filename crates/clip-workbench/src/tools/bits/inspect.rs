use super::{Word, readout};
use chrono::{DateTime, Utc};
use crc::Crc;
use egui::Ui;

fn checksums(bytes: &[u8]) -> [u32; 4] {
    const CCITT: Crc<u16> = Crc::<u16>::new(&crc::CRC_16_IBM_3740);
    const IEEE: Crc<u32> = Crc::<u32>::new(&crc::CRC_32_ISO_HDLC);
    const CASTAGNOLI: Crc<u32> = Crc::<u32>::new(&crc::CRC_32_ISCSI);
    let fnv = bytes.iter().fold(0x811c9dc5u32, |hash, &byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x01000193)
    });
    [
        CCITT.checksum(bytes).into(),
        IEEE.checksum(bytes),
        CASTAGNOLI.checksum(bytes),
        fnv,
    ]
}

pub(super) fn checks(ui: &mut Ui, w: Word, little: &mut bool) {
    ui.horizontal(|ui| {
        ui.spacing_mut().interact_size.y = ui.text_style_height(&egui::TextStyle::Body);
        ui.strong("Checksums");
        for (le, label) in [(false, "BE"), (true, "LE")] {
            ui.selectable_value(little, le, label)
                .on_hover_text(w.bytes(le));
        }
    });
    let data = w.active_bytes(*little);
    let names = [
        (
            "CRC-16",
            "IBM-3740 / CCITT-FALSE · poly 0x1021 · init 0xFFFF",
        ),
        (
            "CRC-32",
            "ISO-HDLC / IEEE · poly 0x04C11DB7 · init and xorout 0xFFFFFFFF · reflected",
        ),
        (
            "CRC-32C",
            "Castagnoli · poly 0x1EDC6F41 · init and xorout 0xFFFFFFFF · reflected",
        ),
        ("FNV-1a", "32-bit · offset 0x811C9DC5 · prime 0x01000193"),
    ];
    for ((label, tip), value) in names.into_iter().zip(checksums(&data)) {
        let digits = if label == "CRC-16" { 4 } else { 8 };
        ui.scope(|ui| readout(ui, label, &format!("0x{value:0digits$X}"), false))
            .response
            .on_hover_text(tip);
    }
}

fn timestamp(dt: Option<DateTime<Utc>>) -> String {
    dt.map(|d| d.format("%Y-%m-%d %H:%M:%S%.f").to_string())
        .unwrap_or_else(|| "Out of range".into())
}

pub(super) fn unix(ui: &mut Ui, w: Word) {
    ui.strong("Unix time · UTC")
        .on_hover_text("Signed seconds since 1970-01-01. Negative values precede the epoch.");
    readout(
        ui,
        "Seconds",
        &timestamp(DateTime::from_timestamp(w.signed(), 0)),
        false,
    );
    if w.width == 64 {
        readout(
            ui,
            "Millis",
            &timestamp(DateTime::from_timestamp_millis(w.signed())),
            false,
        );
    } else if w.signed() < 0 {
        readout(
            ui,
            "Unsigned s",
            &timestamp(DateTime::from_timestamp(w.raw as i64, 0)),
            false,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_check_values() {
        assert_eq!(
            checksums(b"123456789"),
            [0x29b1, 0xcbf43926, 0xe3069283, 0xbb86b11c]
        );
    }

    #[test]
    fn active_bytes_keep_padding_in_both_orders() {
        let w = Word::new(0x010203, 32);
        assert_eq!(w.active_bytes(false), [0, 1, 2, 3]);
        assert_eq!(w.active_bytes(true), [3, 2, 1, 0]);
    }

    #[test]
    fn unix_time_handles_negative_and_extreme_values() {
        assert_eq!(
            timestamp(DateTime::from_timestamp(-1, 0)),
            "1969-12-31 23:59:59"
        );
        assert_eq!(
            timestamp(DateTime::from_timestamp_millis(-1)),
            "1969-12-31 23:59:59.999"
        );
        assert_eq!(
            timestamp(DateTime::from_timestamp(i64::MAX, 0)),
            "Out of range"
        );
    }
}
