//! Single-file schematic readers. Symbols are only resolved within the snapshot.
mod eagle;
mod exchange;
#[cfg(test)]
mod tests;
use super::{check_cancelled, drawing::Drawing};
use std::{path::Path, sync::atomic::AtomicBool};

type Point = [f64; 2];
const QUCS: &str = "Qucs / Qucs-S";
const GEDA: &str = "gEDA / Lepton";
const LEGACY: &str = "Legacy KiCad schematic";

fn geda_version(text: &str) -> bool {
    text.starts_with("v ")
        && text
            .split_whitespace()
            .nth(1)
            .is_some_and(|v| v.len() == 8 && v.bytes().all(|c| c.is_ascii_digit()))
}

pub(super) fn detect(path: &Path, prefix: &[u8]) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let text = String::from_utf8_lossy(prefix);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    match ext.as_str() {
        "json" if matches!(super::foreign::easyeda_kind(prefix), Some(1 | 5)) => {
            Some("EasyEDA schematic")
        }
        "csa" if text.starts_with("(CADSTARSCM") => Some("CADSTAR schematic"),
        "sch" | "lbr"
            if (text.starts_with("<?xml") || text.starts_with("<eagle "))
                && text.contains("<eagle ") =>
        {
            Some(if ext == "lbr" {
                "EAGLE library"
            } else {
                "EAGLE schematic"
            })
        }
        "sch"
            if text.starts_with("<Qucs Schematic ")
                || text.starts_with("<QucsStudio Schematic ") =>
        {
            Some(QUCS)
        }
        "sch" if text.starts_with("EESchema Schematic File Version ") => Some(LEGACY),
        "sch" | "sym" if geda_version(text) => Some(GEDA),
        _ => None,
    }
}

pub(super) fn read(path: &Path, bytes: &[u8], cancel: &AtomicBool) -> Result<Drawing, String> {
    let name = detect(path, &bytes[..bytes.len().min(8192)]).ok_or("Unknown schematic")?;
    let text = String::from_utf8_lossy(bytes);
    let title = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    if name == "EasyEDA schematic" {
        return exchange::easy(title, &text, cancel);
    }
    if name == "CADSTAR schematic" {
        return exchange::cadstar(title, &text, cancel);
    }
    if matches!(name, "EAGLE library" | "EAGLE schematic") {
        let mut d = Drawing::new(
            name,
            title,
            if name == "EAGLE library" {
                "cells"
            } else {
                "mm"
            },
        );
        eagle::read(&mut d, &text, cancel)?;
        return Ok(d);
    }
    let mut drawing = Drawing::new(
        name,
        title,
        if name == QUCS { "sheet units" } else { "mil" },
    );
    let mut lines = text.lines().peekable();
    let mut section = "";
    let mut part = String::new();
    while let Some(line) = lines.next() {
        check_cancelled(cancel, "Sheet import cancelled")?;
        let line = line.trim();
        if name == QUCS
            && matches!(
                line,
                "<Components>" | "<Wires>" | "</Components>" | "</Wires>"
            )
        {
            section = line;
            continue;
        }
        let fields: Vec<_> = line
            .trim_matches(['<', '>'])
            .split_whitespace()
            .take(16)
            .collect();
        match name {
            QUCS => qucs(&mut drawing, section, &fields, line),
            GEDA => geda(&mut drawing, &fields),
            LEGACY => legacy(&mut drawing, &fields, &mut lines, &mut part),
            _ => unreachable!(),
        };
    }
    drawing.notes.push("Wires and symbol positions · component outlines are markers. External libraries and scripts stay unopened.".into());
    Ok(drawing)
}

fn point(row: &[&str], i: usize, down: bool) -> Option<Point> {
    Some([
        row.get(i)?.parse().ok()?,
        row.get(i + 1)?.parse::<f64>().ok()? * if down { -1. } else { 1. },
    ])
}
fn segment(d: &mut Drawing, layer: &str, row: &[&str], i: usize, down: bool) -> Option<()> {
    d.line(layer, point(row, i, down)?, point(row, i + 2, down)?, 0.);
    Some(())
}

fn mark(d: &mut Drawing, p: Point, r: f64, id: &str, kind: &str) {
    let [x, y] = p;
    d.rect("Parts", [x - r, y - r * 0.55], [x + r, y + r * 0.55]);
    d.label("References", p, id);
    if d.details.len() < 4096 {
        d.details.push((
            id.chars().take(96).collect(),
            format!(
                "{} · ({x}, {y})",
                kind.chars().take(160).collect::<String>()
            ),
        ));
    }
}

fn qucs(d: &mut Drawing, section: &str, f: &[&str], line: &str) -> Option<()> {
    match section {
        "<Wires>" => segment(d, "Wires", f, 0, true)?,
        "<Components>" => {
            let kind = *f.first()?;
            let id = *f.get(1)?;
            if kind.starts_with('.') || kind == "Eqn" {
                if d.details.len() < 4096 {
                    d.details
                        .push((id.to_string(), line.chars().take(180).collect()));
                }
            } else {
                let pos = point(f, 3, true)?;
                let value = line.split('"').nth(1).unwrap_or("");
                mark(
                    d,
                    pos,
                    17.,
                    if id == "*" { kind } else { id },
                    &format!("{kind} {}", value.chars().take(80).collect::<String>()),
                );
            }
        }
        _ => (),
    }
    Some(())
}

fn geda(d: &mut Drawing, f: &[&str]) -> Option<()> {
    match *f.first()? {
        "N" | "U" => segment(d, "Nets", f, 1, false)?,
        "L" | "P" => segment(d, "Symbols", f, 1, false)?,
        "V" => d.circle(
            "Symbols",
            point(f, 1, false)?,
            f.get(3)?.parse().ok()?,
            false,
        ),
        "B" => {
            let [x, y] = point(f, 1, false)?;
            let [w, h] = point(f, 3, false)?;
            d.rect("Symbols", [x, y], [x + w, y + h]);
        }
        "C" => {
            let name = f.get(6)?.trim_end_matches(".sym");
            mark(d, point(f, 1, false)?, 100., name, name);
        }
        token => {
            if let Some((key @ ("refdes" | "value"), value)) = token.split_once('=')
                && d.details.len() < 4096
            {
                d.details
                    .push((key.into(), value.chars().take(128).collect()));
            }
        }
    }
    Some(())
}

fn legacy<'a>(
    d: &mut Drawing,
    f: &[&str],
    lines: &mut impl Iterator<Item = &'a str>,
    part: &mut String,
) -> Option<()> {
    match *f.first()? {
        "L" => *part = f.get(1..3)?.join(" "),
        "P" => {
            let (name, id) = part.split_once(' ')?;
            mark(d, point(f, 1, true)?, 90., id, name);
        }
        "Wire" | "Entry" => {
            let next = lines.next()?.split_whitespace().take(4).collect::<Vec<_>>();
            segment(
                d,
                if f.get(1) == Some(&"Bus") {
                    "Buses"
                } else {
                    "Wires"
                },
                &next,
                0,
                true,
            )?;
        }
        "Text" => d.label("Labels", point(f, 2, true)?, lines.next()?),
        "Connection" => d.circle("Junctions", point(f, 2, true)?, 20., true),
        _ => (),
    }
    Some(())
}
