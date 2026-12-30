//! Passive desktop launchers, D-Bus activation, systemd units and udev rules.
//! Names, commands and paths always refer to the saved text. No drop-ins,
//! environment files, icons, devices or other referenced resources are opened.
mod entries;
mod rules;
#[cfg(test)]
mod tests;

use super::{AtomicBool, File, Inspection, MAX_ROWS, Ordering, Report, bytes, graph::Diagram};

const MAX_BYTES: usize = 4 << 20;
const LINE_LIMIT: usize = 64 << 10;
type Result<T> = std::result::Result<T, String>;

/// Configuration extensions checked against the file contents.
pub const EXTENSIONS: &[&str] = &[
    "desktop", "service", "timer", "mount", "target", "path", "socket", "rules",
];

/// Returns whether this lowercase extension warrants a content probe.
pub fn candidate(ext: &str) -> bool {
    EXTENSIONS.contains(&ext)
}

/// Checks the retained prefix before claiming ambiguous file extensions.
pub fn recognizes(ext: &str, prefix: &[u8]) -> bool {
    if !candidate(ext) {
        return false;
    }
    let bytes = &prefix[..prefix.len().min(LINE_LIMIT)];
    let text = match std::str::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) if e.error_len().is_none() => {
            std::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap_or_default()
        }
        Err(_) => return false,
    };
    identify(ext, text).is_some()
}

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Desktop,
    Bus,
    Unit,
    Rules,
}

fn identify(ext: &str, text: &str) -> Option<Format> {
    if text
        .bytes()
        .any(|b| b.is_ascii_control() && !b.is_ascii_whitespace())
    {
        return None;
    }
    let text = text.trim_start_matches('\u{feff}');
    if ext == "rules" {
        rules::recognizes(text).then_some(Format::Rules)
    } else {
        entries::identify(ext, text)
    }
}

pub(super) fn read(file: &mut File, ext: &str, token: &AtomicBool) -> Result<Inspection> {
    check(token)?;
    let input = bytes(file, MAX_BYTES as u64)?;
    let text = std::str::from_utf8(&input).map_err(|_| "Invalid UTF-8 configuration")?;
    Ok(Inspection {
        report: parse(text, ext, token)?,
        image: None,
    })
}

fn check(token: &AtomicBool) -> Result<()> {
    if token.load(Ordering::Relaxed) {
        Err("Configuration inspection cancelled".into())
    } else {
        Ok(())
    }
}

#[derive(Default)]
struct Source {
    statements: Vec<String>,
    comments: Vec<String>,
    unknown: Vec<String>,
    partial: bool,
}

impl Source {
    fn load(text: &str, format: Format, token: &AtomicBool) -> Result<Self> {
        let mut source = Self::default();
        let mut current = String::new();
        for raw in text.trim_start_matches('\u{feff}').lines() {
            check(token)?;
            if source.statements.len() + source.comments.len() >= MAX_ROWS {
                source.partial = true;
                break;
            }
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('#') || (format == Format::Unit && line.starts_with(';')) {
                source.comments.push(line.to_owned());
                continue;
            }
            if current.len() + raw.len() > LINE_LIMIT {
                return Err("Configuration statement exceeds 64 KiB".into());
            }
            if matches!(format, Format::Unit | Format::Rules)
                && let Some(start) = raw.strip_suffix('\\')
            {
                current.push_str(start);
                if format == Format::Unit {
                    current.push(' ');
                }
                continue;
            }
            current.push_str(raw);
            source.statements.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            source.unknown.push(current);
        }
        Ok(source)
    }
}

fn parse(text: &str, ext: &str, token: &AtomicBool) -> Result<Report> {
    let mode = identify(ext, text).ok_or("Unrecognized Linux configuration")?;
    let mut source = Source::load(text, mode, token)?;
    let (mut diagram, summary) = if mode == Format::Rules {
        rules::render(&mut source, token)?
    } else {
        entries::render(&mut source, mode, ext, token)?
    };
    let partial = source.partial || !source.unknown.is_empty();
    for (name, lines) in [("Unparsed", source.unknown), ("Comments", source.comments)] {
        if lines.is_empty() {
            continue;
        }
        check(token)?;
        diagram.sheet(name)?;
        for (i, chunk) in lines.chunks(16).enumerate() {
            let text = chunk.join("\n");
            diagram.node(
                &format!("{name} · {}", i + 1),
                chunk[0].as_str(),
                &text,
                None,
                None,
            )?;
        }
    }
    let mut report = diagram.finish()?;
    report.summary = summary;
    report.limited |= partial;
    Ok(report)
}

/// Keeps one comparison row per saved assignment or rule, in file order.
/// The overview and links are projections of those same source records.
pub fn comparison_rows(report: &mut Report) {
    let super::Visual::Graph(graph) = &report.visual else {
        return;
    };
    let rules = report.title == "udev rules";
    let mut nodes = graph.nodes.iter();
    report.rows.retain_mut(|row| {
        let Some(node) = nodes.next() else {
            return false;
        };
        if node.parent.is_none() {
            return graph
                .sheets
                .get(node.sheet)
                .is_some_and(|s| s == "Unparsed");
        }
        if rules {
            row.name = "Rule".into();
            row.value = std::mem::take(&mut row.detail);
            return true;
        }
        if node.sheet == 0 {
            return false;
        }
        // Section sheets retain the full value even when the row is abbreviated.
        let Some((group, assignment)) = row.detail.split_once('\n') else {
            return false;
        };
        let Some((key, value)) = assignment.split_once('=') else {
            return false;
        };
        row.name = format!("{group} {key}");
        row.value = value.into();
        row.detail.clear();
        true
    });
    report.visual = super::Visual::List;
}
