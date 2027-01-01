use super::{Collector, wire::Wire};
use mcap::{
    records::op,
    sans_io::{LinearReadEvent, LinearReader, LinearReaderOptions},
};
use std::{collections::HashMap, io::Read};

#[derive(Default)]
struct Directory {
    schemas: HashMap<u16, String>,
    channels: HashMap<u16, usize>,
    header: bool,
    end: bool,
}

pub(super) fn read(mut input: impl Read, c: &mut Collector<'_>) -> Result<(), String> {
    let options = LinearReaderOptions::default()
        .with_record_length_limit(c.bytes_left.min(48 << 20))
        .with_validate_chunk_crcs(true);
    let mut reader = LinearReader::new_with_options(options);
    let mut directory = Directory::default();
    let mut remaining = c.bytes_left;
    while let Some(event) = reader.next_event() {
        let event = event.map_err(|e| format!("MCAP: {e}"))?;
        match event {
            LinearReadEvent::ReadRequest(n) => {
                if remaining == 0 {
                    c.partial = true;
                    break;
                }
                let size = n.clamp(4096, 64 << 10).min(remaining);
                let n = input.read(reader.insert(size)).map_err(|e| e.to_string())?;
                remaining -= n;
                reader.notify_read(n);
            }
            LinearReadEvent::Record { opcode, data } => {
                if !c.admit(data.len() + 9)? {
                    break;
                }
                directory.record(opcode, data, c)?;
                if directory.end {
                    break;
                }
            }
        }
    }
    if !directory.header || !directory.end && !c.partial {
        return Err("Incomplete MCAP data section".into());
    }
    Ok(())
}

impl Directory {
    fn record(&mut self, opcode: u8, data: &[u8], c: &mut Collector<'_>) -> Result<(), String> {
        let mut r = Wire::plain(data);
        match opcode {
            op::HEADER => {
                r.text().ok_or("Missing MCAP profile")?;
                r.text().ok_or("Missing recording library")?;
                self.header = true;
            }
            op::SCHEMA => {
                let id = r.u16().ok_or("Missing schema ID")?;
                let name = r.text().ok_or("Missing schema name")?;
                if self.schemas.len() >= 1024 || name.len() > 1024 {
                    return Err("MCAP schema budget exceeded".into());
                }
                self.schemas.insert(id, name.to_owned());
            }
            op::CHANNEL => self.channel(&mut r, c)?,
            op::MESSAGE => self.message(&mut r, c)?,
            op::DATA_END => self.end = true,
            _ => {}
        }
        Ok(())
    }
    fn message(&mut self, r: &mut Wire<'_>, c: &mut Collector<'_>) -> Result<(), String> {
        let id = r.u16().ok_or("Missing channel")?;
        // A salvaged chunk can lack its channel declaration. Keep its
        // timeline and bytes without inferring a payload schema.
        let topic = if let Some(&topic) = self.channels.get(&id) {
            topic
        } else {
            let topic = c.topic(&format!("Channel {id}"), "Undeclared", "opaque")?;
            self.channels.insert(id, topic);
            topic
        };
        r.u32().ok_or("Missing sequence number")?;
        let t = r.u64().ok_or("Missing log time")?;
        let publish = r.u64().ok_or("Missing publication time")?;
        c.message(topic, t, Some(publish), r.rest())?;
        Ok(())
    }
    fn channel(&mut self, r: &mut Wire<'_>, c: &mut Collector<'_>) -> Result<(), String> {
        let id = r.u16().ok_or("Invalid MCAP channel")?;
        let schema = r.u16().ok_or("Missing MCAP schema ID")?;
        let name = r.text().ok_or("Invalid topic")?;
        let encoding = r.text().ok_or("Invalid message encoding")?;
        let kind = self.schemas.get(&schema).map_or("", String::as_str);
        self.channels.insert(id, c.topic(name, kind, encoding)?);
        Ok(())
    }
}

pub(super) fn inventory(
    file: &mut std::fs::File,
    size: u64,
    token: &super::AtomicBool,
) -> Result<Option<super::Inventory>, String> {
    use mcap::sans_io::{SummaryReadEvent, SummaryReader, SummaryReaderOptions};
    use std::io::Seek;
    let mut remaining = 4 << 20;
    let options = SummaryReaderOptions::default()
        .with_file_size(size)
        .with_record_length_limit(remaining);
    let mut reader = SummaryReader::new_with_options(options);
    while let Some(event) = reader.next_event() {
        if token.load(super::Ordering::Relaxed) {
            return Err("Cancelled MCAP summary".into());
        }
        match event.map_err(|e| e.to_string())? {
            SummaryReadEvent::SeekRequest(offset) => {
                reader.notify_seeked(file.seek(offset).map_err(|e| e.to_string())?)
            }
            SummaryReadEvent::ReadRequest(n) => {
                if remaining == 0 {
                    return Ok(None);
                }
                let n = file
                    .read(reader.insert(n.clamp(1, 65536).min(remaining)))
                    .map_err(|e| e.to_string())?;
                remaining -= n;
                reader.notify_read(n);
            }
        }
    }
    let Some(summary) = reader.finish() else {
        return Ok(None);
    };
    let Some(stats) = summary.stats else {
        return Ok(None);
    };
    // Channel IDs are not topic IDs. A single topic may use multiple channels.
    if summary.channels.len() != stats.channel_count as usize {
        return Ok(None);
    }
    let names = summary
        .channels
        .values()
        .map(|c| c.topic.as_str())
        .collect::<std::collections::HashSet<_>>();
    Ok(Some(super::Inventory::from_times(
        names.len(),
        stats.message_count,
        [stats.message_start_time, stats.message_end_time],
    )))
}
