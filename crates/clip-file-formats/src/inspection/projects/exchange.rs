use super::{Report, Xml, arrangement_report, check, item, number, timed};
use little_clip_core::zip_content::{archive_file, entry};
use std::{collections::HashMap, fs::File, sync::atomic::AtomicBool};

fn project<T>(
    file: &File,
    cancel: &AtomicBool,
    limit: usize,
    visit: impl FnOnce(Xml<'_, '_>, &[(&str, &str)], &zip::ZipArchive<File>) -> Result<T, String>,
) -> Result<T, String> {
    let mut archive = archive_file(file.try_clone().map_err(|e| e.to_string())?, 1 << 30)?;
    let project = entry(&mut archive, "project.xml", limit)?;
    check(cancel)?;
    let xml = crate::xml(&project)?;
    let root = xml.root_element();
    if !root.has_tag_name("Project") {
        return Err("Invalid DAWproject document root".into());
    }
    let metadata = entry(&mut archive, "metadata.xml", 256 << 10).ok();
    let doc = metadata.as_deref().and_then(|data| crate::xml(data).ok());
    let fields: Vec<_> = doc
        .iter()
        .flat_map(|d| d.root_element().children())
        .filter(Xml::is_element)
        .filter_map(|node| {
            Some((
                node.tag_name().name(),
                node.text().filter(|s| !s.trim().is_empty())?,
            ))
        })
        .collect();
    visit(root, &fields, &archive)
}

pub(super) fn inventory(file: &File, cancel: &AtomicBool) -> Result<super::Inventory, String> {
    project(
        file,
        cancel,
        super::INDEX_LIMIT as usize,
        |root, fields, archive| {
            let (counts, absent_members) = counts(root, archive);
            let signature = item(root, "Transport")
                .and_then(|n| item(n, "TimeSignature"))
                .and_then(|t| {
                    super::signature(t.attribute("numerator"), t.attribute("denominator"))
                });
            let mut info = super::Inventory {
                signature,
                arrangement: Some(counts),
                absent_members,
                application: item(root, "Application")
                    .and_then(|n| n.attribute("name"))
                    .unwrap_or_default()
                    .to_owned(),
                bpm: number(
                    item(root, "Transport")
                        .and_then(|t| item(t, "Tempo"))
                        .and_then(|n| n.attribute("value")),
                ),
                tracks: item(root, "Structure")
                    .map(|s| s.descendants().filter(|n| n.has_tag_name("Track")).count()),
                clips: item(root, "Arrangement").map(|a| {
                    a.descendants()
                        .filter(|n| n.has_tag_name("Clip") && !nested(*n))
                        .count()
                }),
                ..Default::default()
            };
            for &(name, text) in fields {
                match name {
                    "Title" => info.title = text.into(),
                    "Artist" | "Creator" => info.creator = text.into(),
                    _ => {}
                }
            }
            Ok(info)
        },
    )
}

// Only compare package-local audio references with the ZIP directory.
// Plug-in state files and paths marked external are never opened or counted as missing.
fn counts(root: Xml<'_, '_>, archive: &zip::ZipArchive<File>) -> (super::Counts, Option<usize>) {
    let mut counts = super::Counts::default();
    let mut missing = None;
    for n in root.descendants().filter(Xml::is_element) {
        match n.tag_name().name() {
            "Marker" => counts.markers += 1,
            "Points" if item(n, "Target").is_some() => counts.automation += 1,
            name if name.ends_with("Plugin")
                && n.parent().is_some_and(|p| p.has_tag_name("Devices")) =>
            {
                counts.plugins += 1
            }
            "File" if n.parent().is_some_and(|p| p.has_tag_name("Audio")) => {
                counts.references += 1;
                if !matches!(n.attribute("external"), Some("1" | "true")) {
                    let path = n
                        .attribute("path")
                        .unwrap_or_default()
                        .trim_start_matches("./");
                    *missing.get_or_insert(0) +=
                        usize::from(archive.index_for_name(path).is_none());
                }
            }
            _ => {}
        }
    }
    (counts, missing)
}

fn nested(node: Xml<'_, '_>) -> bool {
    node.ancestors()
        .skip(1)
        .any(|parent| parent.has_tag_name("Clip"))
}

pub(super) fn read(file: &File, cancel: &AtomicBool) -> Result<Report, String> {
    project(file, cancel, 24 << 20, |root, fields, _| {
        let arrangement = item(root, "Arrangement");
        let unit = arrangement
            .and_then(|node| item(node, "Lanes"))
            .map(unit)
            .unwrap_or("beats");
        let mut report = arrangement_report("DAWproject", unit);
        for &(name, text) in fields {
            report.row(name, text, "Project metadata");
        }
        transport(&mut report, root);
        let tracks = tracks(&mut report, root, cancel)?;
        let clips = match arrangement {
            Some(arrangement) => read_arrangement(&mut report, arrangement, &tracks, unit, cancel)?,
            None => 0,
        };
        report.summary = format!("{} tracks · {clips} arrangement clips", tracks.len());
        Ok(report)
    })
}

fn transport(report: &mut Report, root: Xml<'_, '_>) {
    if let Some(application) = item(root, "Application") {
        report.row(
            "Saved by",
            application.attribute("name").unwrap_or("?"),
            application.attribute("version").unwrap_or(""),
        );
    }
    let Some(transport) = item(root, "Transport") else {
        return;
    };
    if let Some(bpm) = item(transport, "Tempo").and_then(|node| node.attribute("value")) {
        report.row("Tempo", format!("{bpm} BPM"), "Saved transport tempo");
    }
    if let Some(signature) = item(transport, "TimeSignature") {
        super::meter(
            report,
            signature.attribute("numerator"),
            signature.attribute("denominator"),
        );
    }
}

type Tracks<'a> = HashMap<&'a str, (usize, &'a str)>;

fn tracks<'a>(
    report: &mut Report,
    root: Xml<'a, '_>,
    cancel: &AtomicBool,
) -> Result<Tracks<'a>, String> {
    let mut tracks = Tracks::new();
    let Some(structure) = item(root, "Structure") else {
        return Ok(tracks);
    };
    for (index, track) in structure
        .descendants()
        .filter(|node| node.has_tag_name("Track"))
        .enumerate()
    {
        check(cancel)?;
        let name = track.attribute("name").unwrap_or("Track");
        let kind = track.attribute("contentType").unwrap_or("Track");
        let color = track.attribute("color").unwrap_or("Default");
        if !report.row(name, kind, format!("Track color: {color}")) {
            break;
        }
        report.track_color(index + 1, color);
        if let Some(id) = track.attribute("id") {
            tracks.insert(id, (index + 1, name));
        }
        let Some(devices) = item(track, "Channel").and_then(|node| item(node, "Devices")) else {
            continue;
        };
        for device in devices.children().filter(|node| node.is_element()) {
            let kind = device.tag_name().name();
            let label = device
                .attribute("name")
                .or_else(|| device.attribute("deviceName"))
                .unwrap_or(kind);
            let role = device.attribute("deviceRole").unwrap_or("Device");
            let id = device.attribute("deviceID").unwrap_or("");
            if !report.row(
                label,
                kind,
                format!("Track: {name}\nRole: {role}\nDevice identifier: {id}"),
            ) {
                break;
            }
        }
    }
    Ok(tracks)
}

fn unit(node: Xml<'_, '_>) -> &'static str {
    node.ancestors()
        .find_map(|node| node.attribute("timeUnit"))
        .map_or(
            "beats",
            |unit| if unit == "seconds" { "s" } else { "beats" },
        )
}

fn read_arrangement(
    report: &mut Report,
    arrangement: Xml<'_, '_>,
    tracks: &Tracks<'_>,
    display_unit: &str,
    cancel: &AtomicBool,
) -> Result<usize, String> {
    let mut count = 0;
    for (index, node) in arrangement.descendants().enumerate() {
        if index.is_multiple_of(512) {
            check(cancel)?;
        }
        let kind = node.tag_name().name();
        if !matches!(kind, "Clip" | "Points" | "Marker") || nested(node) {
            continue;
        }
        let (lane, track) = node
            .ancestors()
            .find_map(|parent| parent.attribute("track"))
            .and_then(|id| tracks.get(id).copied())
            .unwrap_or((0, "Arrangement"));
        let node_unit = if kind == "Clip" {
            node.parent().map(unit).unwrap_or("beats")
        } else {
            unit(node)
        };
        let rendered = match kind {
            "Points" => points(report, node, lane, track, node_unit, display_unit),
            "Marker" => {
                let time = number(node.attribute("time"));
                timed(
                    report,
                    node.attribute("name").unwrap_or("Marker"),
                    "Marker",
                    format!(
                        "Position: {} {node_unit}",
                        node.attribute("time").unwrap_or("?")
                    ),
                    lane,
                    time.filter(|_| node_unit == display_unit)
                        .map(|time| (time, time)),
                )
            }
            _ => {
                count += 1;
                clip(report, node, lane, track, node_unit, display_unit)
            }
        };
        if !rendered {
            break;
        }
    }
    Ok(count)
}

fn clip(
    report: &mut Report,
    node: Xml<'_, '_>,
    lane: usize,
    track: &str,
    unit: &str,
    display_unit: &str,
) -> bool {
    let start = node.attribute("time");
    let duration = node.attribute("duration");
    let name = node.attribute("name").unwrap_or("Arrangement clip");
    let mut detail = format!(
        "Track: {track}\nPosition: {} {unit}\nLength: {} {unit}",
        start.unwrap_or("?"),
        duration.unwrap_or("?")
    );
    for path in node
        .descendants()
        .filter(|child| child.has_tag_name("File"))
        .filter_map(|child| {
            let path = child.attribute("path")?;
            if child.attribute("external") == Some("true") {
                report.media_reference(path);
            }
            Some(path)
        })
        .take(16)
    {
        use std::fmt::Write;
        let _ = write!(detail, "\nMedia reference: {path}");
        if detail.len() > 8192 {
            break;
        }
    }
    let span = number(start)
        .zip(number(duration))
        .filter(|(_, duration)| *duration >= 0.0 && unit == display_unit)
        .map(|(start, duration)| (start, start + duration));
    timed(report, name, "Arrangement clip", detail, lane, span)
}

fn points(
    report: &mut Report,
    node: Xml<'_, '_>,
    lane: usize,
    track: &str,
    unit: &str,
    display_unit: &str,
) -> bool {
    let target = item(node, "Target")
        .and_then(|target| target.attribute("parameter"))
        .unwrap_or("Unknown target");
    let points = node
        .children()
        .filter_map(|point| Some((number(point.attribute("time"))?, point.attribute("value"))));
    super::automation_points(report, track, target, lane, unit, display_unit, points)
}
