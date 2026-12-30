use super::Element;
use quick_xml::escape::escape;
use std::{collections::BTreeMap, fmt::Write};

#[derive(Default)]
struct Panel<'a> {
    lines: Vec<&'a str>,
    settings: BTreeMap<&'a str, &'a str>,
}

impl<'a> Panel<'a> {
    fn parse(text: &'a str, keys: &[&str]) -> Option<Self> {
        let mut panel = Self::default();
        for line in text.lines() {
            if let Some((key, value)) = line.split_once('=') {
                if !keys.contains(&key) || panel.settings.insert(key, value).is_some() {
                    return None;
                }
            } else {
                panel.lines.push(line);
            }
        }
        Some(panel)
    }

    fn color(&self, key: &str, default: &'static str) -> Option<&str> {
        let Some(&value) = self.settings.get(key) else {
            return Some(default);
        };
        match value {
            "white" | "yellow" | "black" | "red" | "blue" => Some(value),
            _ => {
                let digits = value.strip_prefix('#')?;
                (digits.len() == 6 && digits.bytes().all(|c| c.is_ascii_hexdigit()))
                    .then_some(value)
            }
        }
    }
}

fn label(out: &mut String, x: f32, y: f32, anchor: &str, text: &str) -> Option<()> {
    // UMLet has a rich text language. Do not misrepresent its styling or
    // control syntax as part of a declaration.
    if text.len() > 256 || text.contains(['\t', '\\', '{', '}']) || text.contains("//") {
        return None;
    }
    if text.len() > 1
        && ['*', '_', '/', '~']
            .iter()
            .any(|&ch| text.starts_with(ch) && text.ends_with(ch))
    {
        return None;
    }
    write!(out, r#"<text stroke="none" fill="currentColor" text-anchor="{anchor}" x="{x}" y="{y}">{}</text>"#, escape(text)).ok()
}

pub(super) fn element(out: &mut String, e: &Element<'_>) -> Option<()> {
    if e.kind == "Relation" {
        return relation(out, e);
    }
    if !e.points.trim().is_empty() || e.w < 24 || e.h < 20 {
        return None;
    }
    let panel = Panel::parse(e.panel, &["bg", "fg"])?;
    let fill = panel.color("bg", "none")?;
    let ink = panel.color("fg", "black")?;
    let (w, h) = (e.w as f32, e.h as f32);
    write!(
        out,
        r#"<g stroke="{ink}" color="{ink}"><g fill="{fill}" fill-opacity="0.49">"#
    )
    .ok()?;
    match e.kind {
        "UMLClass" => write!(
            out,
            r#"<rect x="0.5" y="0.5" width="{}" height="{}"/>"#,
            w - 1.5,
            h - 1.5
        )
        .ok()?,
        "UMLNote" => {
            let (fold, end, bottom) = (w - 11.5, w - 1., h - 1.);
            write!(out, r#"<path d="M.5 .5H{fold}L{end} 12.5V{bottom}H.5Z"/><path fill="none" d="M{fold} .5V12.5H{end}"/>"#).ok()?;
        }
        "UMLUseCase" => write!(
            out,
            r#"<ellipse cx="{}" cy="{}" rx="{}" ry="{}"/>"#,
            w / 2. - 0.25,
            h / 2. - 0.25,
            w / 2. - 0.75,
            h / 2. - 0.75
        )
        .ok()?,
        "UMLActor" if w >= 44. && h >= 71. => {
            write!(out, r#"<g transform="translate({} .5)"><circle cy="7" r="7"/><path fill="none" d="M0 14V42L-14 70M0 42L14 70M-21 21H21"/></g>"#, w/2.+0.5).ok()?;
        }
        _ => return None,
    }
    out.push_str("</g>");
    captions(out, &panel.lines, w, h, e.kind)?;
    out.push_str("</g>");
    Some(())
}

fn captions(out: &mut String, lines: &[&str], w: f32, h: f32, kind: &str) -> Option<()> {
    const STEP: f32 = 16.36;
    let mut y = match kind {
        "UMLActor" if lines.len() <= 1 => 93.36,
        "UMLActor" => return None,
        "UMLUseCase" => h / 2. + 5.18 - (lines.len() as f32 - 1.) * STEP / 2.,
        _ => 18.36,
    };
    let mut centered = kind != "UMLNote";
    for line in lines {
        if y > h || line.chars().count() as f32 * 6. > w {
            return None;
        }
        if *line == "--" {
            if kind != "UMLClass" {
                return None;
            }
            centered = false;
            write!(out, r#"<path d="M1 {}H{}"/>"#, y - 10.36, w - 1.).ok()?;
            y += 5.;
        } else {
            let (x, anchor) = if centered {
                (w / 2., "middle")
            } else {
                (5., "start")
            };
            label(out, x, y, anchor, line)?;
            y += STEP;
        }
    }
    Some(())
}

type Point = (f32, f32);

fn points(e: &Element<'_>) -> Option<Vec<Point>> {
    let mut tokens = e.points.trim_end_matches(';').split(';');
    let mut result = Vec::new();
    let coordinate = |text: &str, max| {
        text.trim()
            .parse::<f32>()
            .ok()
            .filter(|n| (0.0..=max).contains(n))
    };
    while let Some(x) = tokens.next() {
        let point = (
            coordinate(x, e.w as f32)?,
            coordinate(tokens.next()?, e.h as f32)?,
        );
        if result.len() >= 128 || result.last() == Some(&point) {
            return None;
        }
        result.push(point);
    }
    (result.len() >= 2).then_some(result)
}

fn arrow(out: &mut String, (x, y): Point, other: Point) -> Option<()> {
    let angle = (y - other.1).atan2(x - other.0).to_degrees();
    write!(
        out,
        r#"<path transform="translate({x} {y}) rotate({angle})" d="M-11.26 6.5L0 0L-11.26 -6.5"/>"#
    )
    .ok()
}

fn relation(out: &mut String, e: &Element<'_>) -> Option<()> {
    let panel = Panel::parse(e.panel, &["lt", "m1", "m2", "fg"])?;
    let style = *panel.settings.get("lt")?;
    if !matches!(style, "-" | "->" | "<-" | "<->" | "." | ".>" | "<." | "<.>") {
        return None;
    }
    let points = points(e)?;
    let n = points.len();
    let (start, end) = (points[0], points[n - 1]);
    let color = panel.color("fg", "black")?;
    let dash = if style.contains('.') { "6 4" } else { "none" };
    write!(out, r#"<g fill="none" stroke="{color}" color="{color}"><polyline stroke-dasharray="{dash}" points=""#).ok()?;
    for (x, y) in &points {
        write!(out, "{x},{y} ").ok()?;
    }
    out.push_str("\"/>");
    if style.starts_with('<') {
        arrow(out, start, points[1])?;
    }
    if style.ends_with('>') {
        arrow(out, end, points[n - 2])?;
    }
    relation_labels(out, &panel, &points)?;
    out.push_str("</g>");
    Some(())
}

fn relation_labels(out: &mut String, panel: &Panel<'_>, points: &[Point]) -> Option<()> {
    if panel.lines.is_empty()
        && !panel.settings.contains_key("m1")
        && !panel.settings.contains_key("m2")
    {
        return Some(());
    }
    // Non-horizontal and bent edges need UMLet's auto-placement rules.
    let &[(x, y), (end, last_y)] = points else {
        return None;
    };
    if x >= end || y != last_y || panel.lines.len() > 1 {
        return None;
    }
    if let Some(line) = panel.lines.first() {
        label(out, (x + end) / 2., y - 4., "middle", line)?;
    }
    for (key, pos) in [("m1", x + 23.), ("m2", end - 23.)] {
        if let Some(value) = panel.settings.get(key) {
            label(out, pos, y + 14.36, "middle", value)?;
        }
    }
    Some(())
}
