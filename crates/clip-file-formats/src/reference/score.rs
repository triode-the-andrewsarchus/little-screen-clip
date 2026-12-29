//! Short, passive staff excerpts. Never invoke a typesetter or evaluate
//! LilyPond Scheme, markup, includes or external entities.
use super::{Content, Preview};
use regex::Regex;
use std::sync::LazyLock;

pub enum Mark {
    Bar,
    Rest,
    Note {
        step: i16,
        alter: i8,
        denom: u16,
        chord: bool,
    },
}
pub(super) fn read(ext: &str, text: &str) -> Result<Preview, String> {
    let (name, marks) = match ext {
        "abc" => ("ABC", abc(text)),
        "ly" | "ily" => ("LilyPond", lily(text)),
        _ => ("MusicXML", xml(text)?),
    };
    if !marks.iter().any(|m| matches!(m, Mark::Note { .. })) {
        return Err("No supported notes found".into());
    }
    Ok(Preview::new(
        format!("{name} · staff excerpt"),
        Content::Score(marks),
    ))
}
fn pitch(s: &str) -> Option<i16> {
    let b = s.bytes().next()?;
    Some(i16::from((b.to_ascii_uppercase() - b'A' + 5) % 7))
}
fn octave(s: &str) -> i16 {
    s.bytes()
        .take(8)
        .map(|b| if b == b'\'' { 7 } else { -7 })
        .sum()
}
fn accidental(s: &str) -> i8 {
    match s {
        "is" | "^" | "1" => 1,
        "es" | "_" | "-1" => -1,
        _ => 0,
    }
}
fn abc(text: &str) -> Vec<Mark> {
    static NOTES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#""[^"]*"|![^!]*!|\||([_=^]?)([a-gA-GzZ])([,']*)(\d*)(/*)(\d*)"#).unwrap()
    });
    let mut marks = vec![];
    let mut unit = 8;
    for line in text.lines().map(str::trim) {
        if let Some(len) = line.strip_prefix("L:1/") {
            unit = len.trim().parse::<u16>().unwrap_or(8)
        }
        if line.as_bytes().get(1) == Some(&b':') {
            continue;
        }
        for c in NOTES.captures_iter(line.split('%').next().unwrap_or("")) {
            if marks.len() == 512 {
                return marks;
            }
            if &c[0] == "|" {
                marks.push(Mark::Bar);
                continue;
            }
            let Some(note) = c.get(2).map(|s| s.as_str()) else {
                continue;
            };
            if note.eq_ignore_ascii_case("z") {
                marks.push(Mark::Rest);
                continue;
            }
            let base = if note.as_bytes()[0].is_ascii_lowercase() {
                7
            } else {
                0
            };
            let multiple = c[4].parse::<u16>().unwrap_or(1).max(1);
            let div = c[6].parse::<u16>().unwrap_or(1 << c[5].len().min(6));
            marks.push(Mark::Note {
                step: base + pitch(note).unwrap_or_default() + octave(&c[3]),
                alter: accidental(&c[1]),
                denom: unit.saturating_mul(div) / multiple,
                chord: false,
            });
        }
    }
    marks
}
fn lily(text: &str) -> Vec<Mark> {
    static NOTES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"\\[a-zA-Z]+|"[^"]*"|\||\b([a-gr])(is|es)?([,']*)(\d*)\.*"#).unwrap()
    });
    let relative = text.contains("\\relative");
    let body = text.split_once('{').map_or(text, |(_, body)| body);
    let mut step = 0;
    let mut denom = 4;
    let mut marks = vec![];
    for line in body.lines() {
        for c in NOTES.captures_iter(line.split('%').next().unwrap_or("")) {
            if marks.len() == 512 {
                return marks;
            }
            if &c[0] == "|" {
                marks.push(Mark::Bar);
                continue;
            }
            let Some(note) = c.get(1).map(|s| s.as_str()) else {
                continue;
            };
            denom = c[4].parse().unwrap_or(denom);
            if note == "r" {
                marks.push(Mark::Rest);
                continue;
            }
            let degree = pitch(note).unwrap_or_default();
            let base = if relative {
                step + ((degree - step + 3).rem_euclid(7) - 3)
            } else {
                degree - 7
            };
            step = (base + octave(&c[3])).clamp(-70, 70);
            marks.push(Mark::Note {
                step,
                alter: accidental(c.get(2).map_or("", |v| v.as_str())),
                denom,
                chord: false,
            });
        }
    }
    marks
}
fn xml(text: &str) -> Result<Vec<Mark>, String> {
    let xml = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            nodes_limit: 100000,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    let part = xml
        .descendants()
        .find(|n| n.has_tag_name("part"))
        .ok_or("No MusicXML part")?;
    let mut marks = vec![];
    for measure in part
        .children()
        .filter(|n| n.has_tag_name("measure"))
        .take(128)
    {
        for note in measure.children().filter(|n| n.has_tag_name("note")) {
            if marks.len() >= 512 {
                return Ok(marks);
            }
            if let Some(mark) = xml_note(note) {
                marks.push(mark)
            }
        }
        marks.push(Mark::Bar);
    }
    Ok(marks)
}
fn xml_note(note: roxmltree::Node<'_, '_>) -> Option<Mark> {
    if note.children().any(|n| n.has_tag_name("rest")) {
        return Some(Mark::Rest);
    }
    let get = |key: &str| {
        note.descendants()
            .find(|n| n.has_tag_name(key))
            .and_then(|n| n.text())
    };
    let denom = match get("type")? {
        "whole" => 1,
        "half" => 2,
        "eighth" => 8,
        "16th" => 16,
        "32nd" => 32,
        _ => 4,
    };
    let letter = get("step")?;
    if !matches!(letter, "A" | "B" | "C" | "D" | "E" | "F" | "G") {
        return None;
    }
    let step = (get("octave")?.parse::<i16>().ok()?.clamp(0, 9) - 4) * 7 + pitch(letter)?;
    Some(Mark::Note {
        step,
        alter: accidental(get("alter").unwrap_or("")),
        denom,
        chord: note.children().any(|n| n.has_tag_name("chord")),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn three_sources_observe_middle_c() {
        let score = "<score-partwise><part><measure><note><pitch><step>C</step><octave>4</octave></pitch><type>quarter</type></note></measure></part></score-partwise>";
        for music in [
            abc("X:1\nL:1/4\nK:C\nC"),
            lily("{ c'4 }"),
            xml(score).unwrap(),
        ] {
            assert!(matches!(
                music.first(),
                Some(Mark::Note {
                    step: 0,
                    denom: 4,
                    ..
                })
            ));
        }
    }
}
