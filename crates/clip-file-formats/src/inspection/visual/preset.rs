//! Presets are data only. Never load plugin code or send MIDI messages.
use super::{AtomicBool, Report, Result, at, check, dword, word};
use std::fmt::Write;

pub(super) fn read(data: &[u8], ext: &str, report: &mut Report, token: &AtomicBool) -> Result<()> {
    match ext {
        "sysx" => sysex(data, report, token),
        "vstpreset" => vst(data, Some(report), token).map(drop),
        _ => rack(data, report),
    }
}

#[derive(Default)]
pub struct PresetInfo {
    pub instrument: String,
    pub category: String,
    pub style: String,
    pub class_id: String,
    pub vendor: String,
    pub author: String,
    pub title: String,
    pub parameters: Option<usize>,
    pub messages: Option<usize>,
}

pub fn preset_info(data: &[u8], ext: &str, token: &AtomicBool) -> Result<PresetInfo> {
    check(token)?;
    match ext {
        "vstpreset" => vst(data, None, token),
        "sysx" => sysex_info(data, token),
        _ => {
            let rack = rack_data(data)?;
            Ok(PresetInfo {
                instrument: rack["model"].as_str().ok_or("Missing Rack model")?.into(),
                category: rack["category"].as_str().unwrap_or_default().into(),
                style: rack["style"].as_str().unwrap_or_default().into(),
                vendor: rack["plugin"].as_str().ok_or("Missing Rack plugin")?.into(),
                parameters: rack["params"].as_array().map(Vec::len),
                author: rack["author"].as_str().unwrap_or_default().into(),
                title: rack["name"].as_str().unwrap_or_default().into(),
                ..Default::default()
            })
        }
    }
}

fn sysex_info(mut data: &[u8], token: &AtomicBool) -> Result<PresetInfo> {
    let mut info = PresetInfo::default();
    let mut n = 0;
    while !data.is_empty() {
        check(token)?;
        let (size, maker) = packet(data)?;
        if n == 0 {
            info.vendor = maker
        } else if info.vendor != maker {
            info.vendor = "Multiple".into()
        }
        data = &data[size..];
        n += 1;
        if n > 65536 {
            return Err("SysEx packet limit".into());
        }
    }
    if n == 0 {
        return Err("Empty SysEx".into());
    }
    info.messages = Some(n);
    Ok(info)
}

fn excerpt(bytes: &[u8]) -> String {
    let mut out = String::new();
    for byte in bytes.iter().take(48) {
        let _ = write!(out, "{byte:02X} ");
    }
    if bytes.len() > 48 {
        out.push('…');
    }
    out
}

fn manufacturer(body: &[u8]) -> Result<String> {
    let name = match body {
        [0, a, b, ..] => return Ok(format!("00 {a:02X} {b:02X}")),
        [0, ..] | [] => return Err("Missing SysEx manufacturer ID".into()),
        [0x41, ..] => "Roland",
        [0x42, ..] => "Korg",
        [0x43, ..] => "Yamaha",
        [0x47, ..] => "Akai",
        [0x7d, ..] => "Educational",
        [0x7e, ..] => "Universal non-realtime",
        [0x7f, ..] => "Universal realtime",
        _ => "Manufacturer",
    };
    Ok(format!("{name} ({:02X})", body[0]))
}
fn packet(data: &[u8]) -> Result<(usize, String)> {
    let rest = data
        .strip_prefix(&[0xf0])
        .ok_or("Expected SysEx start byte")?;
    let end = rest
        .iter()
        .position(|v| *v >= 128)
        .ok_or("Unterminated SysEx message")?;
    if rest[end] != 0xf7 {
        return Err("Invalid status byte inside SysEx message".into());
    }
    Ok((end + 2, manufacturer(&rest[..end])?))
}

fn sysex(mut data: &[u8], report: &mut Report, token: &AtomicBool) -> Result<()> {
    report.title = "MIDI System Exclusive".into();
    let mut messages = 0;
    while !data.is_empty() {
        check(token)?;
        let (size, maker) = packet(data)?;
        messages += 1;
        if !report.row(
            format!("#{messages}  {maker}"),
            format!("{size} bytes"),
            excerpt(&data[..size]),
        ) {
            break;
        }
        data = &data[size..];
    }
    if messages == 0 {
        return Err("Empty SysEx file".into());
    }
    report.summary = format!("{messages} messages · offline byte excerpts");
    Ok(())
}

fn vst(data: &[u8], mut report: Option<&mut Report>, token: &AtomicBool) -> Result<PresetInfo> {
    if !data.starts_with(b"VST3") || dword(data, 4)? != 1 {
        return Err("Expected a VST3 preset version 1".into());
    }
    let class = data
        .get(8..40)
        .filter(|s| s.iter().all(u8::is_ascii_hexdigit))
        .ok_or("Invalid VST3 class ID")?;
    let offset = u64::from_le_bytes(at(data, 40)?) as usize;
    let list = data
        .get(offset..)
        .filter(|s| offset >= 48 && s.starts_with(b"List"))
        .ok_or("No VST3 chunk directory")?;
    let count = dword(list, 4)?;
    if count > 1024 {
        return Err("Too many preset chunks".into());
    }
    let mut info = PresetInfo {
        class_id: String::from_utf8_lossy(class).into_owned(),
        ..Default::default()
    };
    if let Some(report) = report.as_deref_mut() {
        report.title = "VST3 preset".into();
        report.summary = format!("{count} chunks · plugin state inspected offline");
        report.row("Class ID", &info.class_id, "");
    }
    let records = list
        .get(8..8 + 20 * count)
        .ok_or("Truncated preset directory")?;
    // A hostile directory can reference the same Info chunk repeatedly.
    let mut xml_budget = 4 << 20;
    for entry in records.as_chunks::<20>().0 {
        check(token)?;
        chunk(
            &data[..offset],
            entry,
            report.as_deref_mut(),
            &mut info,
            &mut xml_budget,
        )?;
    }
    Ok(info)
}

fn chunk(
    payload: &[u8],
    entry: &[u8; 20],
    mut report: Option<&mut Report>,
    info: &mut PresetInfo,
    xml_budget: &mut usize,
) -> Result<()> {
    let kind = &entry[..4];
    let offset = u64::from_le_bytes(at(entry, 4)?) as usize;
    let size = u64::from_le_bytes(at(entry, 12)?) as usize;
    let bytes = payload
        .get(offset..)
        .filter(|_| offset >= 48)
        .and_then(|s| s.get(..size))
        .ok_or("Invalid preset chunk range")?;
    if let Some(report) = report.as_deref_mut() {
        let label = match kind {
            b"Comp" => "Component",
            b"Cont" => "Controller",
            b"Info" => "Metadata",
            _ => std::str::from_utf8(kind).unwrap_or("Chunk"),
        };
        report.row(
            label,
            format!("{size} bytes"),
            format!("Offset {offset}\n{}", excerpt(bytes)),
        );
    }
    if kind == b"Info" && size <= 1 << 20 {
        *xml_budget = xml_budget
            .checked_sub(size)
            .ok_or("VST3 metadata exceeds 4 MiB")?;
        let xml = bytes.strip_suffix(&[0]).unwrap_or(bytes);
        if let Ok(doc) = crate::xml(xml) {
            for node in doc.descendants().filter(|n| n.has_tag_name("Attribute")) {
                let (Some(key), Some(value)) = (node.attribute("id"), node.attribute("value"))
                else {
                    continue;
                };
                match key {
                    "PlugInName" | "PluginName" => info.instrument = value.to_owned(),
                    "PlugInVendor" | "PluginVendor" | "Vendor" => info.vendor = value.to_owned(),
                    "MusicalInstrument" => info.category = value.to_owned(),
                    "MusicalStyle" => info.style = value.to_owned(),
                    "Author" | "PresetAuthor" => info.author = value.to_owned(),
                    "PresetName" | "Name" => info.title = value.to_owned(),
                    _ => {}
                }
                if let Some(r) = report.as_deref_mut()
                    && !r.row(key, value, "VST3 metadata")
                {
                    break;
                }
            }
        } else if let Some(report) = report {
            report.limited = true;
        }
    }
    Ok(())
}

fn rack_data(data: &[u8]) -> Result<serde_json::Value> {
    if data.len() > 2 << 20 {
        return Err("Rack preset exceeds 2 MiB".into());
    }
    serde_json::from_slice(data).map_err(|e| e.to_string())
}

fn rack(data: &[u8], report: &mut Report) -> Result<()> {
    use serde_json::Value;
    let value = rack_data(data)?;
    let plugin = value["plugin"].as_str().ok_or("Missing Rack plugin")?;
    let model = value["model"].as_str().ok_or("Missing Rack model")?;
    report.title = "VCV Rack module preset".into();
    let params = value["params"].as_array().map_or(&[][..], Vec::as_slice);
    report.summary = format!("{} parameter entries · saved values", params.len());
    report.row("Plugin", plugin, "");
    report.row(
        "Module",
        model,
        value["version"].as_str().unwrap_or_default(),
    );
    for (index, p) in params.iter().enumerate() {
        let id = p.get("id").and_then(Value::as_u64).unwrap_or(index as u64);
        if let Some(v) = p.get("value").unwrap_or(p).as_f64()
            && !report.row(format!("Parameter {id}"), v.to_string(), "Saved raw value")
        {
            break;
        }
    }
    if let Some(items) = value["data"].as_object() {
        for (key, v) in items {
            if !report.row(key, "Module data", v.to_string()) {
                break;
            }
        }
    }
    Ok(())
}

pub struct WaveHeader {
    pub width: usize,
    pub count: usize,
    pub size: usize,
    flags: usize,
}

impl WaveHeader {
    pub fn parse(data: &[u8], length: u64) -> Result<Self> {
        if !data.starts_with(b"vawt") {
            return Err("Expected a vawt wavetable header".into());
        }
        let width = dword(data, 4)?;
        let count = word(data, 8)?;
        let flags = word(data, 10)?;
        if !(2..=65536).contains(&width) || count == 0 {
            return Err("Invalid wavetable dimensions".into());
        }
        let size = if flags & 4 != 0 { 2 } else { 4 };
        if length < 12 + (width * count * size) as u64 {
            return Err("Incomplete wave data".into());
        }
        Ok(Self {
            width,
            count,
            size,
            flags,
        })
    }
}

pub(super) fn waves(data: &[u8], report: &mut Report, token: &AtomicBool) -> Result<Vec<Vec<f32>>> {
    let WaveHeader {
        width,
        count,
        size,
        flags,
    } = WaveHeader::parse(data, data.len() as u64)?;
    let stride = width * size;
    let packed = data
        .get(12..12 + stride * count)
        .ok_or("Incomplete wave data")?;
    let mut frames = Vec::new();
    let keep = count.min(512);
    report.title = "Wavetable".into();
    report.summary = format!(
        "{count} frames · {width} samples per frame · {} bit",
        size * 8
    );
    report.limited = count > keep || width > 2048;
    for (i, frame) in packed.chunks_exact(stride).take(keep).enumerate() {
        check(token)?;
        let decoded = samples(frame, width, flags, size)?;
        let peak = decoded.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        report.row(
            format!("Frame {}", i + 1),
            format!("Sampled peak {peak:.3}"),
            format!("Offset {} · {stride} bytes", 12 + i * stride),
        );
        frames.push(decoded);
    }
    Ok(frames)
}

fn samples(frame: &[u8], width: usize, flags: usize, size: usize) -> Result<Vec<f32>> {
    let scale = if flags & 8 != 0 { 32768.0 } else { 16384.0 };
    let n = width.min(2048);
    (0..n)
        .map(|x| {
            let offset = (x * width / n) * size;
            let v = if size == 2 {
                f32::from(i16::from_le_bytes(at(frame, offset)?)) / scale
            } else {
                f32::from_le_bytes(at(frame, offset)?)
            };
            if v.is_finite() {
                Ok(v)
            } else {
                Err("Invalid wavetable sample".into())
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raw_midi_manufacturers_and_short_packets() {
        let token = AtomicBool::new(false);
        let mut report = Report::default();
        read(
            &[240, 0x41, 3, 247, 240, 0, 1, 2, 247],
            "sysx",
            &mut report,
            &token,
        )
        .unwrap();
        assert_eq!(report.rows.len(), 2);
        assert!(report.rows[0].name.contains("Roland"));
        assert!(report.rows[1].name.contains("00 01 02"));
        assert!(read(&[240, 0x41], "sysx", &mut report, &token).is_err());
    }
    #[test]
    fn rack_reports_an_explicit_parameter_id() {
        let mut report = Report::default();
        rack(
            br#"{"plugin":"Demo","model":"Gain","params":[{"id":10,"value":0.5}]}"#,
            &mut report,
        )
        .unwrap();
        assert_eq!(report.rows[2].name, "Parameter 10");
        assert_eq!(report.rows[2].value, "0.5");
    }
    #[test]
    fn plugin_state_remains_opaque_and_metadata_is_searchable() {
        let mut data = b"VST3\x01\0\0\0".to_vec();
        data.extend([b'B'; 32]);
        let info = br#"<MetaInfo><Attribute id="Bank" value="Banks"/></MetaInfo>"#;
        data.extend((48 + info.len() as u64).to_le_bytes());
        data.extend(info);
        data.extend(b"List\x01\0\0\0Info");
        data.extend(48u64.to_le_bytes());
        data.extend((info.len() as u64).to_le_bytes());
        let mut report = Report::default();
        vst(&data, Some(&mut report), &AtomicBool::new(false)).unwrap();
        assert_eq!(report.rows[2].value, "Banks");
        let tags = preset_info(&data, "vstpreset", &false.into()).unwrap();
        assert_eq!(tags.class_id, "B".repeat(32));
        assert!(tags.instrument.is_empty());
        data.pop();
        assert!(vst(&data, Some(&mut report), &AtomicBool::new(false)).is_err());
    }
    #[test]
    fn wavetable_cycles_are_distinct_and_finite() {
        let input = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/tide.wt"
        ));
        let read = |data: &[u8]| waves(data, &mut Report::default(), &AtomicBool::new(false));
        let frames = read(input).unwrap();
        assert_eq!(frames.len(), 6);
        assert_eq!(frames[0].len(), 2048);
        assert_ne!(frames[0][256], frames[5][256]);
        assert!(read(&input[..64]).is_err());
    }
}
