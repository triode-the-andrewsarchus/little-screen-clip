use super::{Cue, MAX_CUES};
use roxmltree::Node;
use std::sync::atomic::{AtomicBool, Ordering};

const TT: &str = "http://www.w3.org/ns/ttml";
const PARAM: &str = "http://www.w3.org/ns/ttml#parameter";
const INVALID: &str = "Invalid or unsupported TTML media timing";
struct Clock {
    frames: f64,
    ticks: f64,
    sub: f64,
}

fn number(s: &str) -> Result<f64, String> {
    s.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v >= 0.)
        .ok_or_else(|| INVALID.into())
}

impl Clock {
    fn new(root: Node<'_, '_>) -> Result<Self, String> {
        if root
            .attribute((PARAM, "timeBase"))
            .is_some_and(|s| s != "media")
        {
            return Err(INVALID.into());
        }
        let rate = root.attribute((PARAM, "frameRate"));
        let frames = number(rate.unwrap_or("30"))?;
        let (n, d) = root
            .attribute((PARAM, "frameRateMultiplier"))
            .unwrap_or("1 1")
            .split_once(' ')
            .ok_or(INVALID)?;
        let frames = frames * number(n)? / number(d)?;
        let sub = number(root.attribute((PARAM, "subFrameRate")).unwrap_or("1"))?;
        let ticks = root
            .attribute((PARAM, "tickRate"))
            .map(number)
            .transpose()?
            .unwrap_or(if rate.is_some() { frames * sub } else { 1. });
        if [frames, sub, ticks]
            .iter()
            .any(|v| !v.is_finite() || *v <= 0.)
        {
            return Err(INVALID.into());
        }
        Ok(Self { frames, ticks, sub })
    }
    fn seconds(&self, time: &str) -> Result<f64, String> {
        let time = time.trim();
        for (unit, factor) in [
            ("ms", 0.001),
            ("s", 1.),
            ("m", 60.),
            ("h", 3600.),
            ("f", 1. / self.frames),
            ("t", 1. / self.ticks),
        ] {
            if let Some(amount) = time.strip_suffix(unit) {
                return Ok(number(amount)? * factor);
            }
        }
        let mut parts = time.split(':');
        let mut next = || number(parts.next().ok_or(INVALID)?);
        let (h, m, s) = (next()?, next()?, next()?);
        if m >= 60. || s >= 60. {
            return Err(INVALID.into());
        }
        let fraction = if let Some(t) = parts.next() {
            let (f, sub) = t.split_once('.').unwrap_or((t, "0"));
            (number(f)? + number(sub)? / self.sub) / self.frames
        } else {
            0.
        };
        if parts.next().is_some() {
            return Err(INVALID.into());
        }
        Ok(h * 3600. + m * 60. + s + fraction)
    }

    fn bounds(&self, p: Node<'_, '_>) -> Result<(u64, u64), String> {
        let mut start = 0.;
        let mut end = f64::INFINITY;
        for n in p
            .ancestors()
            .filter(|n| n.is_element())
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            if n.attribute("timeContainer") == Some("seq") {
                return Err(INVALID.into());
            }
            let time = |key| n.attribute(key).map(|v| self.seconds(v)).transpose();
            if let Some(until) = time("end")? {
                end = end.min(start + until);
            }
            start += time("begin")?.unwrap_or_default();
            if let Some(duration) = time("dur")? {
                end = end.min(start + duration);
            }
        }
        if start >= end || end > 1e10 {
            return Err(INVALID.into());
        }
        Ok(((start * 1000.).round() as u64, (end * 1000.).round() as u64))
    }
}
pub(super) fn parse(source: &str, cancel: &AtomicBool) -> Result<Vec<Cue>, String> {
    crate::xml_content::validate(source.as_bytes(), 400_000, 64)?;
    let doc = roxmltree::Document::parse(source).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    if !root.has_tag_name((TT, "tt")) {
        return Err("Expected a TTML document".into());
    }
    let clock = Clock::new(root)?;
    let mut cues = Vec::new();
    let mut line = 1;
    let mut at = 0;
    for p in root.descendants().filter(|n| {
        n.has_tag_name((TT, "p")) && n.ancestors().any(|a| a.has_tag_name((TT, "body")))
    }) {
        if cancel.load(Ordering::Relaxed) || cues.len() >= MAX_CUES {
            return Err("TTML cancelled or too many cues".into());
        }
        let (start_ms, end_ms) = clock.bounds(p)?;
        let text = paragraph_text(p)?;
        let pos = p.range().start;
        line += source.as_bytes()[at..pos]
            .iter()
            .filter(|b| **b == b'\n')
            .count();
        at = pos;
        let identifier = p.attribute((roxmltree::NS_XML_URI, "id")).unwrap_or("");
        if identifier.len() > 4096 {
            return Err("TTML identifier too long".into());
        }
        cues.push(Cue {
            identifier: identifier.to_owned(),
            start_ms,
            end_ms,
            text: text.trim().into(),
            settings: p.attribute("style").unwrap_or_default().into(),
            source_line: line,
        });
    }
    if cues.is_empty() {
        return Err("No timed TTML paragraphs".into());
    }
    Ok(cues)
}

fn paragraph_text(p: Node<'_, '_>) -> Result<String, String> {
    let mut text = String::new();
    for n in p.descendants().skip(1) {
        if n.has_tag_name((TT, "p")) {
            return Err("Nested TTML paragraph".into());
        }
        if n.has_tag_name((TT, "br")) {
            text.push('\n')
        }
        if n.is_text() {
            text.push_str(n.text().unwrap_or(""))
        }
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subtitles::{Document, Format};
    #[test]
    fn media_relative_frames_and_ancestor_clipping() {
        let s = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttp="http://www.w3.org/ns/ttml#parameter" ttp:frameRate="25"><body begin="1s" dur="2s"><div>
<p begin="00:00:00:10" xml:id="intro" dur="90f">One<br/><span>Two</span></p></div></body></tt>"#;
        let doc = Document::parse(s, Format::Ttml, &AtomicBool::new(false)).unwrap();
        let c = &doc.cues[0];
        assert_eq!((c.start_ms, c.end_ms, c.source_line), (1400, 3000, 2));
        assert_eq!(c.identifier, "intro");
        assert_eq!(c.text, "One\nTwo");
        assert!(parse(&s.replace("90f", "NaNs"), &AtomicBool::new(false)).is_err());
        assert!(parse(s, &AtomicBool::new(true)).is_err());
    }
}
