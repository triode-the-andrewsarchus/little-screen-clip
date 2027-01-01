mod layout;
use super::*;
use crate::{email::Document, html_preview::Block};
use serde::Deserialize;

pub(super) fn read(input: &[u8], ext: &str, cancel: &AtomicBool) -> Result<Report, String> {
    if ext == "har" {
        return waterfall(input);
    }
    let mut report = Report::new(if ext == "mbox" {
        "Mailbox"
    } else {
        "Archived web page"
    });
    let mut rest = input;
    if ext == "mbox" && !rest.starts_with(b"From ") {
        return Err("Missing mbox envelope".into());
    }
    while !rest.is_empty() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Mail cancelled".into());
        }
        let message = if ext == "mbox" {
            let start = rest
                .iter()
                .position(|b| *b == b'\n')
                .ok_or("Invalid mbox envelope")?
                + 1;
            let end = rest[start..]
                .windows(6)
                .position(|w| w == b"\nFrom ")
                .map_or(rest.len(), |n| start + n + 1);
            let part = &rest[start..end];
            rest = &rest[end..];
            part
        } else {
            std::mem::take(&mut rest)
        };
        let doc = Document::parse(message)?;
        if !append_message(&mut report, doc) {
            break;
        }
        if report.rows.len() >= 1024 && !rest.is_empty() {
            report.limited = true;
            break;
        }
    }
    report.summary = format!(
        "{} messages · offline text and attachment metadata",
        report.rows.len()
    );
    if ext != "mbox" {
        report.offline = layout::reconstruct(input);
        report.summary = if report.offline.is_some() {
            "Saved HTML · offline text and embedded resources"
        } else {
            "Offline text · no HTML layout within the preview limit"
        }
        .into();
    }
    Ok(report)
}

fn append_message(report: &mut Report, doc: Document) -> bool {
    let mut text = doc
        .headers
        .iter()
        .map(|(k, v)| format!("{k} · {v}\n"))
        .collect::<String>();
    for part in doc.body {
        let s = match part {
            Block::Heading(_, s) | Block::Text(s) | Block::Image(_, s) => s,
        };
        text.push('\n');
        text.push_str(&s);
        text.push('\n');
    }
    for a in &doc.attachments {
        text += &format!("\n{} · {} · {} B", a.name, a.content_type, a.bytes);
    }
    for p in doc.problems {
        text += &format!("\n{p}");
    }
    let sender = doc
        .headers
        .iter()
        .find(|(k, _)| k == "From")
        .map(|(_, v)| v.as_str())
        .unwrap_or_default();
    report.row(
        doc.subject,
        format!("{sender}  ·  {} attachments", doc.attachments.len()),
        text,
    )
}
#[derive(Deserialize)]
struct Archive {
    log: Log,
}
#[derive(Deserialize)]
struct Log {
    entries: Vec<Request>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    started_date_time: chrono::DateTime<chrono::FixedOffset>,
    time: f64,
    request: Target,
    response: Response,
    #[serde(default)]
    timings: std::collections::BTreeMap<String, serde_json::Value>,
}
#[derive(Deserialize)]
struct Target {
    method: String,
    url: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Response {
    status: u16,
    body_size: Option<i64>,
}
/// HTTP archive metadata without retaining URLs, page content or credentials.
pub struct HttpStats {
    pub requests: usize,
    pub errors: usize,
    pub response_bytes: Option<u64>,
    pub start: Option<chrono::DateTime<chrono::Utc>>,
    pub end: Option<chrono::DateTime<chrono::Utc>>,
}

/// Returns response body size and the end time only when every entry has those facts.
pub fn http_stats(input: &[u8]) -> Result<HttpStats, String> {
    let entries = serde_json::from_slice::<Archive>(input)
        .map_err(|e| e.to_string())?
        .log
        .entries;
    let mut end = None;
    for e in &entries {
        if !(0.0..i64::MAX as f64 / 1e3).contains(&e.time) {
            end = None;
            break;
        }
        let start = e.started_date_time.to_utc();
        let Some(t) = start.checked_add_signed(chrono::TimeDelta::microseconds(
            (e.time * 1e3).round() as i64,
        )) else {
            end = None;
            break;
        };
        end = Some(end.map_or(t, |prev: chrono::DateTime<chrono::Utc>| prev.max(t)));
    }
    Ok(HttpStats {
        requests: entries.len(),
        errors: entries.iter().filter(|e| e.response.status >= 400).count(),
        response_bytes: entries.iter().try_fold(0u64, |n, e| {
            n.checked_add(u64::try_from(e.response.body_size?).ok()?)
        }),
        start: entries.iter().map(|e| e.started_date_time.to_utc()).min(),
        end,
    })
}

fn waterfall(input: &[u8]) -> Result<Report, String> {
    let mut entries = serde_json::from_slice::<Archive>(input)
        .map_err(|e| e.to_string())?
        .log
        .entries;
    entries.sort_by_key(|e| e.started_date_time);
    let first = entries
        .first()
        .ok_or("Empty HTTP archive")?
        .started_date_time;
    let mut report = Report::new(format!("HTTP waterfall · {} requests", entries.len()));
    report.visual = Visual::Timeline { unit: "ms" };
    report.summary =
        "URLs omit credentials, queries and fragments. Headers and bodies are excluded.".into();
    for (i, e) in entries.into_iter().enumerate() {
        let start = (e.started_date_time - first).as_seconds_f64() * 1000.;
        let target = url::Url::parse(&e.request.url)
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https"))
            .map(|u| format!("{}{}", u.origin().ascii_serialization(), u.path()))
            .unwrap_or_else(|| "Other resource".into());
        let phases = e
            .timings
            .iter()
            .filter_map(|(key, v)| {
                let t = v.as_f64()?;
                (t >= 0.
                    && matches!(
                        key.as_str(),
                        "blocked" | "dns" | "connect" | "send" | "wait" | "receive" | "ssl"
                    ))
                .then(|| format!("{key}  {t:.2} ms"))
            })
            .collect::<Vec<_>>()
            .join("    ");
        let size = e
            .response
            .body_size
            .filter(|s| *s >= 0)
            .map(|s| format!("{s} bytes"))
            .unwrap_or_default();
        if !report.row(
            format!("{}  {}  {target}", e.response.status, e.request.method),
            format!("{:.1} ms   {size}", e.time),
            format!("{}\n{phases}", e.started_date_time),
        ) {
            break;
        }
        report.span(i, start, start + e.time.max(0.));
    }
    Ok(report)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn har_timing_excludes_credentials() {
        let r=waterfall(br#"{"log":{"entries":[{"startedDateTime":"2025-01-01T12:34:00Z","time":45,"request":{"method":"GET","url":"https://test:private@example.org/asset?key=private"},"response":{"status":200},"timings":{"dns":12}}]}}"#).unwrap();
        assert!(!r.rows[0].name.contains("private"));
        assert_eq!(r.rows[0].span.unwrap().end, 45.);
    }
    #[test]
    fn har_offsets_preserve_submillisecond_order() {
        let mut entries = Vec::new();
        for time in ["00.000000", "00.000750"] {
            entries.push(serde_json::json!({"startedDateTime":format!("2025-01-01T12:34:{time}Z"), "time":1, "request":{"method":"GET","url":"https://example.org"}, "response":{"status":200},"timings":{}}));
        }
        let archive = serde_json::json!({"log":{"entries":entries}});
        let report = waterfall(archive.to_string().as_bytes()).unwrap();
        assert!((report.rows[1].span.unwrap().start - 0.75).abs() < 1e-6);
    }

    #[test]
    fn mbox_envelopes_and_offline_mhtml() {
        let token = AtomicBool::new(false);
        let r = read(
            b"From a Sat Jan 1\nSubject: One\n\nFirst\nFrom b Sun Jan 2\nSubject: Two\n\nSecond",
            "mbox",
            &token,
        )
        .unwrap();
        assert_eq!(r.rows.len(), 2);
        let r=read(b"Subject: Archive\r\nContent-Type: text/html\r\n\r\n<p>Page</p><script>hidden()</script>","mhtml",&token).unwrap();
        assert!(r.rows[0].detail.contains("Page") && !r.rows[0].detail.contains("hidden()"));
    }
}
