use super::{Report, arrangement_report, check, number, timed};
use std::sync::atomic::AtomicBool;

struct Chunk<'a> {
    key: &'a str,
    args: &'a str,
    props: Vec<(&'a str, &'a str)>,
    children: Vec<Chunk<'a>>,
}

impl<'a> Chunk<'a> {
    fn open(
        stack: &mut Vec<Self>,
        header: &'a str,
        items: usize,
        closed: bool,
    ) -> Result<(), String> {
        if stack.len() >= 128 || items >= 100_000 || closed {
            return Err("Invalid or oversized REAPER project hierarchy".into());
        }
        let (key, args) = fields(header);
        if stack.is_empty() && key != "REAPER_PROJECT" {
            return Err("Missing REAPER project header".into());
        }
        stack.push(Self {
            key,
            args,
            props: Vec::new(),
            children: Vec::new(),
        });
        Ok(())
    }

    fn property(&mut self, line: &'a str) -> bool {
        // Record only the small WAVE format descriptor, never plug-in state.
        if self.key == "RECORD_CFG" && self.props.is_empty() && line.len() <= 256 {
            self.props.push(("config", line));
            return true;
        }
        let (key, args) = fields(line);
        if !matches!(
            key,
            "TEMPO"
                | "NAME"
                | "POSITION"
                | "LENGTH"
                | "PEAKCOL"
                | "FILE"
                | "PT"
                | "SOFFS"
                | "MARKER"
                | "SAMPLERATE"
        ) {
            return false;
        }
        self.props.push((key, args));
        true
    }

    fn prop(&self, key: &str) -> Option<&'a str> {
        self.props
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, value)| *value)
    }

    fn labeled(&self, key: &str) -> impl Iterator<Item = &Self> {
        self.children.iter().filter(move |child| child.key == key)
    }
}

pub(super) fn inventory(bytes: &[u8], cancel: &AtomicBool) -> Result<super::Inventory, String> {
    let project = project(bytes, cancel)?;
    let tracks = project.labeled("TRACK");
    let mut tempo = project
        .prop("TEMPO")
        .unwrap_or_default()
        .split_ascii_whitespace();
    let bpm = tempo.next();
    Ok(super::Inventory {
        bpm: super::number(bpm),
        tracks: Some(tracks.count()),
        clips: Some(
            project
                .labeled("TRACK")
                .map(|track| track.labeled("ITEM").count())
                .sum(),
        ),
        application: "REAPER".into(),
        signature: super::signature(tempo.next(), tempo.next()),
        rate: project
            .prop("SAMPLERATE")
            .and_then(first_field)
            .and_then(|s| s.parse().ok())
            .filter(|&n| n > 0),
        record_bits: project
            .labeled("RECORD_CFG")
            .next()
            .and_then(|c| c.prop("config"))
            .and_then(wave_depth),
        arrangement: Some(arrangement(&project)),
        ..Default::default()
    })
}

fn wave_depth(encoded: &str) -> Option<u8> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let bytes = STANDARD.decode(encoded).ok()?;
    match bytes.strip_prefix(b"evaw")?.first()? {
        &bits @ (8 | 16 | 24 | 32 | 64) => Some(bits),
        33 => Some(32),
        _ => None,
    }
}

fn plugin(key: &str) -> bool {
    matches!(
        key,
        "VST" | "AU" | "CLAP" | "JS" | "LV2" | "DX" | "VIDEO_EFFECT"
    )
}

fn arrangement(project: &Chunk<'_>) -> super::Counts {
    let mut counts = super::Counts {
        markers: project.props.iter().filter(|(k, _)| *k == "MARKER").count(),
        ..Default::default()
    };
    let mut stack = vec![project];
    while let Some(chunk) = stack.pop() {
        if chunk.key == "SOURCE" && chunk.prop("FILE").is_some() {
            counts.references += 1;
        }
        if plugin(chunk.key) {
            counts.plugins += 1
        }
        if chunk.prop("PT").is_some() && chunk.key.contains("ENV") {
            counts.automation += 1;
        }
        stack.extend(&chunk.children);
    }
    counts
}

fn project<'a>(bytes: &'a [u8], cancel: &AtomicBool) -> Result<Chunk<'a>, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "Expected a UTF-8 REAPER project")?;
    parse(text.trim_start_matches('\u{feff}'), cancel)
}

pub(super) fn read(bytes: &[u8], cancel: &AtomicBool) -> Result<Report, String> {
    let project = project(bytes, cancel)?;
    let mut report = arrangement_report("REAPER project", "s");
    if let Some(tempo) = project.prop("TEMPO") {
        let mut fields = tempo.split_ascii_whitespace();
        let bpm = fields.next().unwrap_or("");
        let numerator = fields.next().unwrap_or("?");
        let denominator = fields.next().unwrap_or("?");
        report.row(
            "Tempo",
            format!("{bpm} BPM"),
            format!("Time signature {numerator}/{denominator}"),
        );
    }
    envelopes(&mut report, &project, 0);
    let mut track_count = 0;
    let mut clip_count = 0;
    for track in project.labeled("TRACK") {
        check(cancel)?;
        track_count += 1;
        let label = track
            .prop("NAME")
            .and_then(first_field)
            .filter(|label| !label.is_empty())
            .unwrap_or("Track");
        let color = track
            .prop("PEAKCOL")
            .and_then(|value| value.parse::<u32>().ok())
            .filter(|value| value & 0x1000000 != 0)
            .map_or_else(
                || "Default".into(),
                |color| {
                    let [red, green, blue, _] = color.to_le_bytes();
                    format!("#{red:02X}{green:02X}{blue:02X}")
                },
            );
        if !report.row(
            label,
            "Track",
            format!("Saved color: {color}\nTrack ID: {}", track.args),
        ) {
            break;
        }
        report.track_color(track_count, &color);
        for item in track.labeled("ITEM") {
            if !clip(&mut report, track_count, label, item) {
                break;
            }
            clip_count += 1;
        }
        plugins(&mut report, track, label);
        envelopes(&mut report, track, track_count);
        if report.limited {
            break;
        }
    }
    report.summary = format!("{track_count} tracks · {clip_count} arrangement items");
    Ok(report)
}

fn parse<'a>(text: &'a str, cancel: &AtomicBool) -> Result<Chunk<'a>, String> {
    let mut stack: Vec<Chunk<'a>> = Vec::new();
    let mut project = None;
    let mut items = 0_usize;
    for (line, text) in text.lines().enumerate() {
        if line.is_multiple_of(1024) {
            check(cancel)?;
        }
        let text = text.trim();
        if text.len() > 64 * 1024 {
            return Err("REAPER project record exceeds the preview limit".into());
        }
        if let Some(chunk) = text.strip_prefix('<') {
            Chunk::open(&mut stack, chunk, items, project.is_some())?;
            items += 1;
        } else if text == ">" {
            let chunk = stack.pop().ok_or("Unexpected REAPER project terminator")?;
            if let Some(parent) = stack.last_mut() {
                parent.children.push(chunk);
            } else {
                project = Some(chunk);
            }
        } else if stack.last_mut().is_some_and(|chunk| chunk.property(text)) {
            items += 1;
            if items > 100_000 {
                return Err("REAPER project exceeds the preview record limit".into());
            }
        }
    }
    if !stack.is_empty() {
        return Err("Incomplete REAPER project hierarchy".into());
    }
    project.ok_or_else(|| "Missing REAPER project header".into())
}

fn fields(line: &str) -> (&str, &str) {
    line.split_once(char::is_whitespace)
        .map_or((line, ""), |(key, args)| (key, args.trim_start()))
}

fn first_field(text: &str) -> Option<&str> {
    let quote = text.chars().next()?;
    if matches!(quote, '"' | '\'' | '`') {
        text.get(1..)?.split_once(quote).map(|(field, _)| field)
    } else {
        text.split_ascii_whitespace().next()
    }
}

fn clip(report: &mut Report, lane: usize, track: &str, item: &Chunk<'_>) -> bool {
    let start = number(item.prop("POSITION"));
    let length = number(item.prop("LENGTH")).filter(|v| *v >= 0.0);
    let span = start
        .zip(length)
        .map(|(start, length)| (start, start + length));
    let label = item
        .prop("NAME")
        .and_then(first_field)
        .filter(|label| !label.is_empty())
        .unwrap_or("Media item");
    let mut detail = format!(
        "Track: {track}\nPosition: {} s\nLength: {} s",
        item.prop("POSITION").unwrap_or("?"),
        item.prop("LENGTH").unwrap_or("?")
    );
    let mut stack: Vec<_> = item.children.iter().rev().collect();
    while let Some(child) = stack.pop() {
        if child.key == "SOURCE" {
            use std::fmt::Write;
            let _ = writeln!(detail, "\nSource: {}", child.args);
            if let Some(path) = child.prop("FILE").and_then(first_field) {
                report.media_reference(path);
                let _ = writeln!(detail, "Media reference: {path}");
            }
            if detail.len() > 8192 {
                break;
            }
        }
        stack.extend(child.children.iter().rev());
    }
    timed(report, label, "Arrangement item", detail, lane, span)
}

fn plugins(report: &mut Report, track: &Chunk<'_>, label: &str) {
    for plugin in track
        .labeled("FXCHAIN")
        .flat_map(|chain| chain.children.iter())
        .filter(|child| plugin(child.key))
    {
        if !report.row(
            first_field(plugin.args).unwrap_or(plugin.key),
            plugin.key,
            format!("Track: {label}\n{}", plugin.args),
        ) {
            break;
        }
    }
}

fn envelopes(report: &mut Report, track: &Chunk<'_>, lane: usize) {
    for envelope in &track.children {
        let points = envelope
            .props
            .iter()
            .filter(|(name, _)| *name == "PT")
            .map(|(_, args)| *args);
        let count = points.clone().count();
        if count == 0 {
            continue;
        }
        let mut detail = format!("{count} points · time / value");
        let mut limits: Option<(f64, f64)> = None;
        for (index, point) in points.enumerate() {
            if let Some(time) = number(point.split_ascii_whitespace().next()) {
                limits = Some(limits.map_or((time, time), |(start, end)| {
                    (start.min(time), end.max(time))
                }));
            }
            if index < 32 {
                detail.push('\n');
                detail.push_str(
                    point
                        .get(..point.floor_char_boundary(point.len().min(256)))
                        .unwrap_or(""),
                );
            }
        }
        let kind = if envelope.key == "TEMPOENVEX" {
            "Tempo map"
        } else {
            "Automation"
        };
        if !timed(report, envelope.key, kind, detail, lane, limits) {
            break;
        }
    }
}
