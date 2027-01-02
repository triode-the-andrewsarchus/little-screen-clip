//! Scala tuning files. The spelling of an interval matters: a decimal point
//! denotes cents, while a bare integer is a ratio with denominator one.
use super::{AtomicBool, Report, Result, check};
use std::borrow::Cow;

pub struct Scale {
    /// In file order, including the implicit unison at index zero.
    pub cents: Vec<f64>,
}

fn text(data: &[u8]) -> Cow<'_, str> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    std::str::from_utf8(data)
        .map(Cow::Borrowed)
        .unwrap_or_else(|_| Cow::Owned(data.iter().map(|&byte| char::from(byte)).collect()))
}

fn records(s: &str) -> impl Iterator<Item = &str> {
    s.lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('!'))
}

fn interval(raw: &str) -> Option<f64> {
    let value = raw.split_whitespace().next()?;
    let cents = if value.contains('.') {
        value.parse::<f64>().ok()?
    } else {
        let (a, b) = value.split_once('/').unwrap_or((value, "1"));
        let (n, d) = (a.parse::<u64>().ok()?, b.parse::<u64>().ok()?);
        if n == 0 || d == 0 {
            return None;
        }
        1200. * (n as f64 / d as f64).log2()
    };
    (cents.is_finite() && cents.abs() <= 1_000_000.).then_some(cents)
}

/// Leave Scala source code and other .scl files in their own viewers.
pub fn recognizes_scale(prefix: &[u8]) -> bool {
    if prefix.contains(&0) {
        return false;
    }
    let source = text(prefix);
    let mut lines = records(&source);
    let Some(description) = lines.next() else {
        return false;
    };
    match lines.next().and_then(|s| s.parse::<usize>().ok()) {
        Some(0) => lines.all(str::is_empty) && !description.is_empty(),
        Some(count @ 1..=4096) => {
            for index in 0..count {
                if lines.next().and_then(interval).is_none() {
                    // A 64 KiB probe may stop midway through a pitch.
                    return prefix.len() >= 65536 && index > 0 && lines.next().is_none();
                }
            }
            lines.all(str::is_empty)
        }
        _ => false,
    }
}

pub(super) fn read(data: &[u8], doc: &mut Report, token: &AtomicBool) -> Result<Scale> {
    let (title, scale) = parse_scale(data, Some(doc), token)?;
    let count = scale.cents.len() - 1;
    doc.title = "Scala tuning".into();
    doc.summary = format!(
        "{title} · {count} degrees · {:.4} cents",
        scale.cents[count]
    );
    Ok(scale)
}

/// Parse the same bounded Scala intervals used by the file strip, without
/// constructing a report. The caller is responsible for validating its
/// instrument's allowable period and frequency range.
pub fn intervals(data: &[u8], token: &AtomicBool) -> Result<(String, Scale)> {
    parse_scale(data, None, token)
}

pub(crate) fn parse_scale(
    data: &[u8],
    mut report: Option<&mut Report>,
    token: &AtomicBool,
) -> Result<(String, Scale)> {
    let source = text(data);
    let mut lines = records(&source);
    let description = lines.next().ok_or("Missing scale description")?;
    let count = lines
        .next()
        .and_then(|s| s.parse::<usize>().ok())
        .ok_or("Missing scale degree count")?;
    if count > 4096 {
        return Err("Scala preview supports up to 4096 degrees".into());
    }
    let mut cents = Vec::with_capacity(count + 1);
    cents.push(0.);
    if let Some(doc) = report.as_deref_mut() {
        doc.row("Degree 0", "1/1 · 0 cents", "Implicit unison");
    }
    for degree in 1..=count {
        check(token)?;
        let raw = lines.next().ok_or("Incomplete scale")?;
        let value = interval(raw).ok_or_else(|| format!("Invalid pitch at degree {degree}"))?;
        cents.push(value);
        if let Some(doc) = report.as_deref_mut() {
            let step = value - cents[degree - 1];
            doc.row(
                format!("Degree {degree}"),
                format!("{value:.4} cents"),
                format!("{raw}\nStep from previous degree {step:+.4} cents"),
            );
        }
    }
    if lines.any(|l| !l.is_empty()) {
        return Err("More pitch entries than declared".into());
    }
    let title = &description[..description.floor_char_boundary(200)];
    Ok((title.to_owned(), Scale { cents }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scale_retains_implicit_unison_ratios_negative_cents_and_labels() {
        let data = b"! scale.scl\r\nCaf\xe9\r\n4\r\n-5.0\r\n100. cents\r\n3/2 fifth\r\n2\r\n";
        assert!(recognizes_scale(data));
        let mut doc = Report::default();
        let scale = read(data, &mut doc, &AtomicBool::new(false)).unwrap();
        assert_eq!(&scale.cents[..3], &[0., -5., 100.]);
        assert!((scale.cents[3] - 701.955).abs() < 0.001);
        assert_eq!(scale.cents[4], 1200.);
        assert!(doc.summary.contains("Café"));
        assert!(doc.rows[3].detail.contains("fifth"));
    }
    #[test]
    fn ignores_scala_code_and_rejects_truncated_or_invalid_tunings() {
        assert!(!recognizes_scale(
            b"object Hello extends App {\n println(42)\n}"
        ));
        for scale in [
            "Example\n2\n2",
            "Example\n1\n3/0",
            "Example\n1\n-4/3",
            "Example\n1\n2\n3",
        ] {
            assert!(
                read(
                    scale.as_bytes(),
                    &mut Report::default(),
                    &AtomicBool::new(false)
                )
                .is_err()
            );
        }
    }
}
