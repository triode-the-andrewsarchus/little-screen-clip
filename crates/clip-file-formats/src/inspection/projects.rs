//! Read-only project structure. Device state and media references remain passive.
mod ableton;
mod bitwig;
mod exchange;
mod reaper;
#[cfg(test)]
mod tests;
mod timeline;

use super::{Report, Visual, bytes};
use flate2::read::GzDecoder;
use roxmltree::Node;
use std::{
    fs::File,
    io::Read,
    sync::atomic::{AtomicBool, Ordering},
};

const PROJECT_BYTES: u64 = 32 << 20;
type Xml<'a, 'input> = Node<'a, 'input>;

#[derive(Default)]
pub struct Inventory {
    pub bpm: Option<f64>,
    pub tracks: Option<usize>,
    pub clips: Option<usize>,
    pub title: String,
    pub creator: String,
    pub application: String,
    pub signature: Option<String>,
    pub rate: Option<u32>,
    pub record_bits: Option<u8>,
    pub arrangement: Option<Counts>,
    /// Only checked against a project's own archive index.
    pub absent_members: Option<usize>,
}

#[derive(Default)]
pub struct Counts {
    pub references: usize,
    pub plugins: usize,
    pub markers: usize,
    pub automation: usize,
}

fn signature(numerator: Option<&str>, denominator: Option<&str>) -> Option<String> {
    let n = numerator?.parse::<std::num::NonZeroU16>().ok()?;
    let d = denominator?.parse::<std::num::NonZeroU16>().ok()?;
    Some(format!("{n}/{d}"))
}

const INDEX_LIMIT: u64 = 8 << 20;

/// Only inspect the arrangement index. No device, media or effect is opened.
pub fn inventory(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Inventory, String> {
    check(cancel)?;
    match ext {
        "rpp" => reaper::inventory(&bytes(file, INDEX_LIMIT)?, cancel),
        "dawproject" => exchange::inventory(file, cancel),
        "als" => ableton::inventory(&live_set(file, INDEX_LIMIT, cancel)?),
        "bwproject" => bitwig::inventory(file, cancel),
        "aup" | "aup3" | "aup4" | "lscdaw" => timeline::inventory(file, ext, cancel),
        _ => Err("Unknown project format".into()),
    }
}

fn live_set(file: &mut File, limit: u64, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
    let input = bytes(file, limit)?;
    let mut xml = Vec::new();
    GzDecoder::new(input.as_slice())
        .take(limit + 1)
        .read_to_end(&mut xml)
        .map_err(|e| format!("Invalid compressed Ableton Live set: {e}"))?;
    if xml.len() as u64 > limit {
        return Err("Expanded Ableton Live set exceeds the preview limit".into());
    }
    check(cancel)?;
    Ok(xml)
}

pub(super) fn read(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Report, String> {
    check(cancel)?;
    let mut report = match ext {
        "rpp" => reaper::read(&bytes(file, PROJECT_BYTES)?, cancel),
        "dawproject" => exchange::read(file, cancel),
        "als" => ableton::read(&live_set(file, PROJECT_BYTES, cancel)?, cancel),
        "bwproject" => bitwig::read(file, cancel),
        "aup" | "aup3" | "aup4" | "lscdaw" => timeline::read(file, ext, cancel),
        _ => Err("Unknown project format".into()),
    }?;
    separate_overlaps(&mut report);
    Ok(report)
}

// Sweep each source track in time order. Reuse an available lane, or
// allocate a parallel one for overlapping clips and automation.
fn separate_overlaps(report: &mut Report) {
    use std::{cmp::Reverse, collections::BinaryHeap};
    let mut spans: Vec<_> = report
        .rows
        .iter_mut()
        .filter_map(|row| row.span.as_mut())
        .collect();
    spans.sort_by(|a, b| {
        a.lane
            .cmp(&b.lane)
            .then_with(|| a.start.total_cmp(&b.start))
    });
    let mut next = spans.last().map_or(0, |s| s.lane + 1);
    let mut lanes = BinaryHeap::new();
    let mut track = None;
    for span in spans {
        let source = span.lane;
        // Validated times are non-negative and finite, so bit order is time order.
        if track != Some(source) {
            track = Some(source);
            lanes.clear();
        } else if let Some(&Reverse((end, lane))) = lanes.peek()
            && end <= span.start.to_bits()
        {
            lanes.pop();
            span.lane = lane;
        } else {
            if let Some(&color) = report.lane_colors.get(&source) {
                report.lane_colors.insert(next, color);
            }
            span.lane = next;
            next += 1;
        }
        lanes.push(Reverse((span.end.to_bits(), span.lane)));
    }
}

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Project inspection cancelled".into())
    } else {
        Ok(())
    }
}

fn item<'a, 'input>(node: Xml<'a, 'input>, name: &str) -> Option<Xml<'a, 'input>> {
    node.children().find(|child| child.has_tag_name(name))
}

fn value<'a>(node: Xml<'a, '_>, name: &str) -> Option<&'a str> {
    item(node, name)?.attribute("Value")
}

fn number(text: Option<&str>) -> Option<f64> {
    text?.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn meter(report: &mut Report, numerator: Option<&str>, denominator: Option<&str>) {
    if let Some(signature) = signature(numerator, denominator) {
        report.row("Time signature", signature, "Saved meter");
    }
}

fn automation_points<'a>(
    report: &mut Report,
    track: &str,
    target: &str,
    lane: usize,
    unit: &str,
    display_unit: &str,
    points: impl Iterator<Item = (f64, Option<&'a str>)>,
) -> bool {
    use std::fmt::Write;
    let mut detail = format!("Track: {track}\nTarget: {target}");
    let mut count = 0;
    let mut first = f64::INFINITY;
    let mut last = f64::NEG_INFINITY;
    for (time, value) in points {
        first = first.min(time);
        last = last.max(time);
        count += 1;
        if count <= 32 {
            let _ = write!(detail, "\n{time} {unit}: {}", value.unwrap_or("?"));
        }
    }
    count == 0
        || timed(
            report,
            "Automation",
            &format!("{count} points"),
            detail,
            lane,
            (unit == display_unit).then_some((first, last)),
        )
}

fn timed(
    report: &mut Report,
    label: &str,
    kind: &str,
    detail: String,
    lane: usize,
    span: Option<(f64, f64)>,
) -> bool {
    if !report.row(label, kind, detail) {
        return false;
    }
    if let Some((start, end)) = span
        && end >= 0.0
    {
        report.span(lane, start.max(0.0), end);
    }
    true
}

fn arrangement_report(title: &str, unit: &'static str) -> Report {
    let mut report = Report::new(title);
    report.visual = Visual::Timeline { unit };
    report
}
