use super::{Report, Xml, arrangement_report, check, item, number, timed, value};
use std::sync::atomic::AtomicBool;

fn live_set<'a, 'b>(root: Xml<'a, 'b>) -> Result<Xml<'a, 'b>, String> {
    if !root.has_tag_name("Ableton") {
        return Err("Invalid Ableton Live project root".into());
    }
    item(root, "LiveSet").ok_or_else(|| "Missing Ableton Live set".into())
}

pub(super) fn inventory(bytes: &[u8]) -> Result<super::Inventory, String> {
    let xml = crate::xml(bytes)?;
    let root = xml.root_element();
    let set = live_set(root)?;
    let main = item(set, "MainTrack").or_else(|| item(set, "MasterTrack"));
    let tracks = item(set, "Tracks");
    let bpm = main.and_then(tempo);
    Ok(super::Inventory {
        bpm: number(bpm),
        tracks: tracks.map(|rows| rows.children().filter(Xml::is_element).count()),
        clips: tracks.map(|rows| {
            rows.descendants()
                .filter(|node| is_arrangement_clip(*node))
                .count()
        }),
        application: root.attribute("Creator").unwrap_or("Ableton Live").into(),
        signature: main
            .and_then(meter)
            .and_then(|n| super::signature(value(n, "Numerator"), value(n, "Denominator"))),
        arrangement: Some(counts(set)),
        ..Default::default()
    })
}

fn counts(set: Xml<'_, '_>) -> super::Counts {
    let mut counts = super::Counts::default();
    for node in set.descendants().filter(Xml::is_element) {
        match node.tag_name().name() {
            "SampleRef" if item(node, "FileRef").is_some() => counts.references += 1,
            "AutomationEnvelope" => counts.automation += 1,
            "Locator" => counts.markers += 1,
            "PluginDevice" | "AuPluginDevice" => counts.plugins += 1,
            _ => {}
        }
    }
    counts
}

fn meter<'a, 'b>(main: Xml<'a, 'b>) -> Option<Xml<'a, 'b>> {
    main.descendants()
        .find(|node| node.has_tag_name("RemoteableTimeSignature"))
}

pub(super) fn read(bytes: &[u8], cancel: &AtomicBool) -> Result<Report, String> {
    let xml = crate::xml(bytes)?;
    let root = xml.root_element();
    let set = live_set(root)?;
    let mut report = arrangement_report("Ableton Live set", "beats");
    if let Some(version) = root.attribute("Creator") {
        report.row(
            "Saved by",
            version,
            root.attribute("MinorVersion").unwrap_or(""),
        );
    }
    if let Some(main) = item(set, "MainTrack").or_else(|| item(set, "MasterTrack")) {
        transport(&mut report, main);
        automation(&mut report, main, 0, "Main");
    }
    let mut tracks = 0;
    let mut clips = 0;
    if let Some(rows) = item(set, "Tracks") {
        for track in rows.children().filter(|row| row.is_element()) {
            check(cancel)?;
            tracks += 1;
            clips += render_track(&mut report, track, tracks);
            if report.limited {
                break;
            }
        }
    }
    report.summary = format!("{tracks} tracks · {clips} arrangement clips");
    Ok(report)
}

fn tempo<'a>(main: Xml<'a, '_>) -> Option<&'a str> {
    value(
        main.descendants().find(|node| node.has_tag_name("Tempo"))?,
        "Manual",
    )
}

fn transport(report: &mut Report, main: Xml<'_, '_>) {
    if let Some(bpm) = tempo(main) {
        report.row("Tempo", format!("{bpm} BPM"), "Saved manual tempo");
    }
    if let Some(signature) = meter(main) {
        super::meter(
            report,
            value(signature, "Numerator"),
            value(signature, "Denominator"),
        );
    }
}

fn render_track(report: &mut Report, track: Xml<'_, '_>, lane: usize) -> usize {
    let kind = track.tag_name().name();
    let name = item(track, "Name")
        .and_then(|node| value(node, "EffectiveName").or_else(|| value(node, "UserName")))
        .filter(|name| !name.is_empty())
        .unwrap_or(kind);
    let color = value(track, "Color")
        .or_else(|| value(track, "ColorIndex"))
        .unwrap_or("Default");
    if !report.row(
        name,
        kind,
        format!(
            "Palette index: {color}\nTrack ID: {}",
            track.attribute("Id").unwrap_or("")
        ),
    ) {
        return 0;
    }
    if let Ok(index) = color.parse::<usize>()
        && let Some(rgb) = palette_color(index)
    {
        report.lane_colors.insert(lane, rgb);
    }
    let mut count = 0;
    for clip in track
        .descendants()
        .filter(|node| is_arrangement_clip(*node))
    {
        if !arrangement_clip(report, clip, lane, name) {
            return count;
        }
        count += 1;
    }
    devices(report, track, name);
    automation(report, track, lane, name);
    count
}

// Live saves an index rather than RGB. Approximate its five rows of
// fourteen swatches and retain the exact saved index in track details.
fn palette_color(index: usize) -> Option<[u8; 3]> {
    const HUES: [[u8; 3]; 14] = [
        [255, 65, 65],
        [255, 111, 24],
        [255, 201, 34],
        [251, 255, 72],
        [172, 239, 50],
        [58, 198, 64],
        [35, 209, 173],
        [34, 194, 244],
        [48, 132, 255],
        [51, 75, 216],
        [139, 68, 249],
        [208, 68, 228],
        [255, 68, 161],
        [205, 205, 205],
    ];
    let (gain, white) = *[(55, 45), (80, 20), (100, 0), (75, 0), (48, 0)].get(index / 14)?;
    Some(HUES[index % 14].map(|v| ((i32::from(v) * gain + 255 * white) / 100) as u8))
}

fn is_arrangement_clip(node: Xml<'_, '_>) -> bool {
    (node.has_tag_name("AudioClip") || node.has_tag_name("MidiClip"))
        && node
            .ancestors()
            .any(|parent| parent.has_tag_name("ArrangerAutomation"))
}

fn arrangement_clip(report: &mut Report, clip: Xml<'_, '_>, lane: usize, track: &str) -> bool {
    let name = value(clip, "Name").unwrap_or("Arrangement clip");
    let start = value(clip, "CurrentStart").or_else(|| clip.attribute("Time"));
    let end = value(clip, "CurrentEnd");
    let span = number(start).zip(number(end));
    let mut detail = format!(
        "Track: {track}\nStart: {} beats\nEnd: {} beats",
        start.unwrap_or("?"),
        end.unwrap_or("?")
    );
    if let Some(file) = item(clip, "SampleRef").and_then(|sample| item(sample, "FileRef"))
        && let Some(path) = value(file, "RelativePath")
            .filter(|s| !s.is_empty())
            .or_else(|| value(file, "Path"))
    {
        detail.push_str("\nMedia reference: ");
        report.media_reference(path);
        detail.push_str(path);
    }
    timed(report, name, clip.tag_name().name(), detail, lane, span)
}

fn devices(report: &mut Report, track: Xml<'_, '_>, name: &str) {
    for device in track
        .descendants()
        .filter(|node| node.has_tag_name("Devices"))
        .flat_map(|node| node.children().filter(|child| child.is_element()))
    {
        let kind = device.tag_name().name();
        let plugin = item(device, "PluginDesc").and_then(|desc| {
            desc.descendants().find_map(|child| {
                matches!(child.tag_name().name(), "PlugName" | "PluginName" | "Name")
                    .then(|| child.attribute("Value"))
                    .flatten()
            })
        });
        if !report.row(
            plugin.unwrap_or(kind),
            kind,
            format!(
                "Track: {name}\nDevice ID: {}",
                device.attribute("Id").unwrap_or("")
            ),
        ) {
            break;
        }
    }
}

fn automation(report: &mut Report, track: Xml<'_, '_>, lane: usize, name: &str) {
    for envelope in track
        .descendants()
        .filter(|node| node.has_tag_name("AutomationEnvelope"))
    {
        let pointee = envelope
            .descendants()
            .find(|node| node.has_tag_name("PointeeId"))
            .and_then(|node| node.attribute("Value"))
            .unwrap_or("Unknown");
        let points = envelope
            .descendants()
            .filter(|node| {
                matches!(
                    node.tag_name().name(),
                    "FloatEvent" | "BoolEvent" | "EnumEvent"
                )
            })
            .filter_map(|event| {
                let time = number(event.attribute("Time")).filter(|time| *time >= 0.0)?;
                Some((time, event.attribute("Value")))
            });
        if !super::automation_points(report, name, pointee, lane, "beats", "beats", points) {
            break;
        }
    }
}
