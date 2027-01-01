use super::*;
use little_clip_core::engineering::can;
use std::collections::BTreeSet;

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    if input.ext == "dbc" {
        let bytes = snapshot(input.file, can::dbc::MAX_BYTES)?;
        let db = can::dbc::Database::parse(&bytes, input.cancel)?;
        out.text(Field::MediaFormat, "CAN database");
        out.number(Field::Messages, db.message_count());
        out.number(Field::CanIds, db.message_count());
        out.number(
            Field::Signals,
            db.messages().map(|m| m.signals.len()).sum::<usize>(),
        );
        if let Some(kbps) = db.bitrate_kbps {
            out.amount(Field::Baud, kbps, format!("{kbps} kbit/s"));
        }
        return Ok(());
    }
    let c = can::Capture::open(input.file.try_clone().map_err(|e| e.to_string())?)?;
    let s = c.inventory(input.cancel)?;
    out.text(Field::MediaFormat, s.format.label());
    if !s.complete {
        out.number(Field::PrefixFrames, s.frames);
        return Ok(());
    }
    out.number(Field::Messages, s.frames.saturating_sub(s.errors));
    out.number(Field::Errors, s.errors);
    if let Some([start, end]) = s.time_bounds_ns {
        duration(out, (end - start) as f64 / 1e9);
    }
    if s.omitted_channel_frames == 0 {
        out.number(Field::Channels, s.channels.len());
    }
    if s.omitted_identifier_frames == 0 {
        let ids: BTreeSet<_> = s.identifiers.iter().map(|i| i.id).collect();
        out.number(Field::CanIds, ids.len());
    }
    Ok(())
}
