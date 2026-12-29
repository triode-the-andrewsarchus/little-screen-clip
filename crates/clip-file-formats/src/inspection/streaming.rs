//! Passive adaptive streaming inspection. Locations are always labels, never
//! input to a network client, player or external resource resolver.
mod fragment;
use super::{AtomicBool, File, Inspection, Ordering, Report, Visual, bytes};
use roxmltree::Node;

pub(super) fn read(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
    let report = match ext {
        "mpd" => dash(&bytes(file, 8 << 20)?, cancel)?,
        "m3u8" | "m3u" => {
            let data = bytes(file, 4 << 20)?;
            let text = std::str::from_utf8(&data).map_err(|_| "Expected UTF-8 playlist")?;
            hls(text.trim_start_matches('\u{feff}'))?.ok_or("Expected HLS playlist")?
        }
        _ => fragment::read(file, cancel, ext == "insv")?,
    };
    Ok(Inspection {
        report,
        image: None,
    })
}

fn counted(n: u64, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

fn timeline(report: &mut Report, unit: &'static str) {
    if report.rows.iter().any(|r| r.span.is_some()) {
        report.visual = Visual::Timeline { unit };
    }
}

fn rate(report: &mut Report, lane: usize, value: &str) {
    if let Ok(bps) = value.parse::<u64>()
        && bps > 0
        && lane < 64
    {
        report.span(lane, 0., bps as f64 / 1e6);
    }
}

// Quoted HLS attributes such as CODECS commonly contain commas.
fn attr<'a>(mut list: &'a str, key: &str) -> Option<&'a str> {
    while let Some((name, tail)) = list.split_once('=') {
        let (value, rest) = if let Some(quoted) = tail.strip_prefix('"') {
            quoted.split_once('"')?
        } else {
            tail.split_once(',').unwrap_or((tail, ""))
        };
        if name.trim() == key {
            return Some(value.trim());
        }
        list = rest.trim_start_matches(',');
    }
    None
}

#[derive(Default)]
struct Playlist<'a> {
    time: f64,
    parts: f64,
    sequence: u64,
    segments: usize,
    variants: usize,
    next: Option<&'a str>,
    duration: Option<f64>,
    discontinuities: usize,
    end: bool,
    range: Option<&'a str>,
}

fn seconds(raw: &str) -> Result<f64, String> {
    raw.parse::<f64>()
        .ok()
        .filter(|v| (0.0..=u32::MAX as f64).contains(v))
        .ok_or_else(|| "Invalid HLS duration".into())
}

impl<'a> Playlist<'a> {
    fn tag(&mut self, report: &mut Report, line: &'a str) -> Result<(), String> {
        let (tag, body) = line.split_once(':').unwrap_or((line, ""));
        match tag {
            "#EXT-X-STREAM-INF" => self.next = Some(body),
            "#EXT-X-I-FRAME-STREAM-INF" => {
                self.variant(report, body, attr(body, "URI").unwrap_or(""))
            }
            "#EXT-X-BYTERANGE" => self.range = Some(body),
            "#EXT-X-MEDIA-SEQUENCE" => {
                self.sequence = body.parse().map_err(|_| "Invalid HLS media sequence")?
            }
            "#EXT-X-ENDLIST" => self.end = true,
            "#EXT-X-DISCONTINUITY" => {
                self.discontinuities += 1;
                report.row(
                    "Discontinuity",
                    format!("{:.3} s", self.time),
                    "New media sequence boundary",
                );
            }
            "#EXTINF" => self.duration = Some(seconds(body.split(',').next().unwrap_or(""))?),
            "#EXT-X-PART" => {
                let duration = seconds(attr(body, "DURATION").unwrap_or(""))?;
                let at = self.time + self.parts;
                self.parts += duration;
                if report.row("Partial segment", attr(body, "URI").unwrap_or(""), body) {
                    report.span(1, at, self.time + self.parts);
                }
            }
            "#EXT-X-KEY" | "#EXT-X-SESSION-KEY" => {
                report.row(
                    "Encryption",
                    attr(body, "METHOD").unwrap_or("Unspecified"),
                    "Key material is never requested",
                );
            }
            _ if tag.starts_with("#EXT-X-") => {
                report.row(&tag[7..], body, body);
            }
            _ => {}
        }
        Ok(())
    }

    fn variant(&mut self, report: &mut Report, info: &str, uri: &str) {
        let bps = attr(info, "BANDWIDTH").unwrap_or("?");
        let size = attr(info, "RESOLUTION").unwrap_or("Rendition");
        let codecs = attr(info, "CODECS").unwrap_or("");
        if report.row(
            format!("Variant {} · {size}", self.variants + 1),
            format!("{bps} bit/s · {codecs}"),
            format!("{uri}\n{info}"),
        ) {
            rate(report, self.variants, bps);
        }
        self.variants += 1;
    }

    fn media(&mut self, report: &mut Report, uri: &str) -> Result<(), String> {
        if let Some(info) = self.next.take() {
            self.variant(report, info, uri);
            return Ok(());
        }
        let duration = self.duration.take().ok_or("HLS segment missing EXTINF")?;
        let end = self.time + duration;
        let range = self
            .range
            .take()
            .map(|v| format!("\nByte range {v}"))
            .unwrap_or_default();
        let index = self.sequence.saturating_add(self.segments as u64);
        if report.row(
            format!("Segment {index}"),
            format!("{duration:.3} s · {uri}"),
            format!("{uri}{range}\n{:.3}–{end:.3} s", self.time),
        ) {
            report.span(0, self.time, end);
        }
        self.parts = 0.;
        self.time = end;
        self.segments += 1;
        Ok(())
    }
}

pub(crate) fn hls(text: &str) -> Result<Option<Report>, String> {
    if !text.lines().any(|s| s.trim().starts_with("#EXT-X-")) {
        return Ok(None);
    }
    let mut lines = text.lines().map(str::trim).filter(|s| !s.is_empty());
    if lines.next() != Some("#EXTM3U") {
        return Err("Expected HLS playlist header".into());
    }
    let mut state = Playlist::default();
    let mut report = Report::new("HLS");
    for line in lines {
        if line.len() > 16384 {
            return Err("HLS line exceeds preview limit".into());
        }
        if line.starts_with('#') {
            state.tag(&mut report, line)?;
        } else {
            state.media(&mut report, line)?;
        }
        if report.rows.len() >= super::MAX_ROWS {
            report.limited = true;
            break;
        }
    }
    finish_playlist(state, report).map(Some)
}

fn finish_playlist(state: Playlist<'_>, mut report: Report) -> Result<Report, String> {
    if state.variants > 0 && (state.segments > 0 || state.parts > 0.) {
        return Err("Mixed HLS master and media playlists".into());
    }
    if state.variants > 0 {
        report.title = format!("HLS · {}", counted(state.variants as u64, "variant"));
        report.summary = "Multivariant playlist · peak bandwidth by rendition · offline".into();
        timeline(&mut report, "Mb/s");
    } else {
        report.title = format!(
            "HLS · {} · {:.2} s",
            counted(state.segments as u64, "segment"),
            state.time + state.parts
        );
        let status = if state.end {
            "Final playlist"
        } else {
            "Open playlist"
        };
        report.summary = format!(
            "{status} · Discontinuities {} · offline",
            state.discontinuities
        );
        timeline(&mut report, "s");
    }
    if state.next.is_some() || state.duration.is_some() {
        report.limited = true;
    }
    Ok(report)
}

fn child<'a>(node: Node<'a, 'a>, tag: &str) -> Option<Node<'a, 'a>> {
    node.children()
        .take(128)
        .find(|n| n.tag_name().name() == tag)
}
fn properties(node: Node<'_, '_>) -> String {
    node.attributes()
        .take(32)
        .map(|a| {
            format!(
                "{} = {}",
                a.name(),
                a.value().chars().take(512).collect::<String>()
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn dash(data: &[u8], cancel: &AtomicBool) -> Result<Report, String> {
    let xml = std::str::from_utf8(data).map_err(|_| "Expected UTF-8 DASH manifest")?;
    let doc = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            nodes_limit: 150_000,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    let root = doc.root_element();
    if root.tag_name().name() != "MPD" {
        return Err("Expected MPEG-DASH MPD".into());
    }
    let mut report = Report::new("MPEG-DASH");
    let mode = root.attribute("type").unwrap_or("static");
    let length = root
        .attribute("mediaPresentationDuration")
        .unwrap_or("unspecified duration");
    report.row(
        "Presentation",
        format!("{mode} · {length}"),
        properties(root),
    );
    let mut tracks = 0;
    let mut periods = 0;
    let mut sets = 0;
    for node in root.descendants().filter(Node::is_element) {
        if cancel.load(Ordering::Relaxed) {
            return Err("DASH inspection cancelled".into());
        }
        if report.limited || report.rows.len() >= 4096 {
            report.limited = true;
            break;
        }
        let key = node.tag_name().name();
        match key {
            "Period" => periods += 1,
            "AdaptationSet" => sets += 1,
            "Representation" => {
                representation(&mut report, node, tracks);
                tracks += 1;
                continue;
            }
            "BaseURL" => {
                report.row(
                    "Base URL",
                    node.text().unwrap_or_default().trim(),
                    "Reference only",
                );
                continue;
            }
            "SegmentTimeline" => {
                segments(&mut report, node);
                continue;
            }
            "SegmentTemplate" | "ContentProtection" | "SegmentList" | "SegmentURL"
            | "Initialization" => {}
            _ => continue,
        }
        let detail = properties(node);
        report.row(key, detail.lines().next().unwrap_or_default(), &detail);
    }
    report.title = format!("MPEG-DASH · {}", counted(tracks as u64, "representation"));
    report.summary =
        format!("{mode} · {length} · {periods} periods · {sets} adaptation sets · offline");
    timeline(&mut report, "Mb/s");
    Ok(report)
}

fn representation(report: &mut Report, node: Node<'_, '_>, lane: usize) {
    let parent = node.parent_element().unwrap_or(node);
    let get = |k: &str| {
        node.attribute(k)
            .or_else(|| {
                parent
                    .attributes()
                    .take(64)
                    .find(|a| a.name() == k)
                    .map(|a| a.value())
            })
            .map(|s| &s[..s.floor_char_boundary(s.len().min(256))])
            .unwrap_or("")
    };
    let kind = get("mimeType");
    let codecs = get("codecs");
    let rate_text = get("bandwidth");
    let mut detail = properties(node);
    if let Some(t) = child(node, "SegmentTemplate").or_else(|| child(parent, "SegmentTemplate")) {
        detail.push_str("\nSegment template\n");
        detail.push_str(&properties(t));
    }
    let size = match (get("width"), get("height")) {
        ("", "") => get("lang").to_owned(),
        (w, h) => format!("{w}×{h}"),
    };
    if report.row(
        format!("Track {} · {kind}", get("id")),
        format!("{size} · {rate_text} bit/s · {codecs}"),
        detail,
    ) {
        rate(report, lane, rate_text);
    }
}

fn segments(report: &mut Report, timeline: Node<'_, '_>) {
    let scale = timeline
        .parent_element()
        .and_then(|n| n.attribute("timescale"))
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(1);
    let mut start = Some(0u64);
    for node in timeline.children().filter(|n| n.tag_name().name() == "S") {
        if report.rows.len() >= 4096 {
            report.limited = true;
            break;
        }
        let repeat = node.attribute("r").unwrap_or("0").parse::<i64>().ok();
        let d = node.attribute("d").and_then(|s| s.parse::<u64>().ok());
        if let Some(t) = node.attribute("t") {
            start = t.parse().ok()
        }
        let count = repeat
            .and_then(|r| u64::try_from(r).ok())
            .and_then(|r| r.checked_add(1));
        let label = count.map_or_else(|| "open repeat".into(), |n| counted(n, "segment"));
        report.row(
            "Segment run",
            format!(
                "{label} · {} ticks each",
                node.attribute("d").unwrap_or("?")
            ),
            format!(
                "Start {} · timescale {scale}\n{}",
                start.map_or_else(|| "unknown".into(), |v| v.to_string()),
                properties(node)
            ),
        );
        start = count.and_then(|n| d?.checked_mul(n)?.checked_add(start?));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn hls_distinguishes_audio_lists_and_maps_quoted_variants() {
        assert!(
            hls("#EXTM3U\n#EXTINF:25,Title\ntrack.ogg")
                .unwrap()
                .is_none()
        );
        let r=hls("#EXTM3U\n#EXT-X-STREAM-INF:CODECS=\"avc1,mp4a\",BANDWIDTH=2500000,RESOLUTION=1280x720\nremote.m3u8").unwrap().unwrap();
        assert_eq!(r.rows[0].span.unwrap().end, 2.5);
        assert!(r.rows[0].value.contains("avc1,mp4a"));
        assert!(r.rows[0].detail.contains("remote.m3u8"));
        assert!(hls("#EXTM3U\n#EXT-X-VERSION:3\n#EXTINF:NaN,\nbad").is_err());
    }

    #[test]
    fn partial_segments_do_not_double_count_completed_media_or_show_keys() {
        let r=hls("#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:9\n#EXT-X-KEY:METHOD=AES-128,URI=\"private\"\n#EXT-X-PART:DURATION=0.5,URI=\"a\"\n#EXTINF:2,\n#EXT-X-BYTERANGE:200@16\nfile.mp4\n#EXT-X-DISCONTINUITY\n#EXTINF:1.5,\nb\n#EXT-X-ENDLIST").unwrap().unwrap();
        assert!(r.rows.iter().all(|r| !r.detail.contains("private")));
        assert!(r.rows[2].detail.contains("200@16"));
        let row = r.rows.last().unwrap();
        assert_eq!(row.name, "Segment 10");
        assert_eq!(row.span.unwrap().end, 3.5);
    }

    #[test]
    fn dash_inherits_attributes_and_does_not_expand_repeats_or_load_references() {
        let data=br#"<MPD><Period><AdaptationSet mimeType="video/mp4"><SegmentTemplate timescale="90" media="https://invalid.invalid/a"><SegmentTimeline><S t="1" r="999999999" d="90"/><S d="40" r="-1"/></SegmentTimeline></SegmentTemplate><Representation id="v" bandwidth="2000000"/></AdaptationSet></Period></MPD>"#;
        let r = dash(data, &AtomicBool::new(false)).unwrap();
        assert_eq!(r.rows.iter().filter(|r| r.name == "Segment run").count(), 2);
        let track = r.rows.last().unwrap();
        assert!(track.name.contains("video/mp4"));
        assert!(track.detail.contains("invalid.invalid"));
        assert_eq!(track.span.unwrap().end, 2.);
        assert!(dash(data, &AtomicBool::new(true)).is_err());
        assert!(dash(b"<xml/>", &AtomicBool::new(false)).is_err());
    }

    fn inspect(bytes: &[u8], ext: &str) -> Result<Report, String> {
        let mut f = tempfile::tempfile().unwrap();
        f.write_all(bytes).unwrap();
        read(&mut f, ext, &AtomicBool::new(false)).map(|d| d.report)
    }

    fn atom(tag: &[u8; 4], body: &[u8]) -> Vec<u8> {
        [&(body.len() as u32 + 8).to_be_bytes()[..], tag, body].concat()
    }
    #[test]
    fn fragment_reads_default_duration_and_explicit_sizes_and_checks_parent_bounds() {
        let fields = |tag: &[u8; 4], words: &[u32]| {
            atom(
                tag,
                &words
                    .iter()
                    .flat_map(|n| n.to_be_bytes())
                    .collect::<Vec<_>>(),
            )
        };
        let header = fields(b"tfhd", &[8, 3, 60]);
        let time = fields(b"tfdt", &[0, 100]);
        let run = fields(b"trun", &[512, 2, 80, 90]);
        let moof = atom(b"moof", &atom(b"traf", &[header, time, run].concat()));
        let mut segment = [moof, atom(b"mdat", &[0; 170])].concat();
        let r = inspect(&segment, "m4s").unwrap();
        let row = &r.rows.iter().find(|r| r.name == "trun").unwrap().value;
        assert!(
            row.contains("Track 3 · 2 samples · start 100 ticks · duration 120 ticks · 170 bytes")
        );
        segment[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(inspect(&segment, "m4s").is_err());
        assert!(
            inspect(
                &atom(b"moof", &atom(b"traf", &fields(b"trun", &[512, u32::MAX]))),
                "m4s"
            )
            .is_err()
        );
    }
    #[test]
    fn initialization_tracks_and_camera_trailers_are_independent_of_fragments() {
        let mut init = atom(b"moov", &[atom(b"trak", &[]), atom(b"mvex", &[])].concat());
        assert!(
            inspect(&init, "m4s")
                .unwrap()
                .title
                .contains("initialization")
        );
        let mut tail = [0; 72];
        tail[32] = 72;
        tail[36] = 3;
        tail[40..].copy_from_slice(b"8db42d694ccc418790edff439fe026bf");
        init.extend(tail);
        let report = inspect(&init, "insv").unwrap();
        assert!(report.rows.last().unwrap().value.contains("Version 3"));
    }
}
