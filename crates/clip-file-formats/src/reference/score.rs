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
pub(crate) const EXCERPT_LIMIT: usize = 512;
pub(crate) fn marks(ext: &str, text: &str) -> Result<Vec<Mark>, String> {
    match ext {
        "abc" => Ok(abc(text)),
        "ly" | "ily" => Ok(lily(text)),
        _ => xml(text),
    }
}

pub(super) fn read(ext: &str, text: &str) -> Result<Preview, String> {
    let name = match ext {
        "abc" => "ABC",
        "ly" | "ily" => "LilyPond",
        _ => "MusicXML",
    };
    let marks = marks(ext, text)?;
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
// Both notations use percent comments and bar lines. Feed their distinct
// pitch and duration rules only the tokens left after removing comments.
fn excerpt<'a>(
    lines: impl Iterator<Item = &'a str>,
    pattern: &Regex,
    mut note: impl FnMut(regex::Captures<'_>) -> Option<Mark>,
) -> Vec<Mark> {
    lines
        .flat_map(|line| pattern.captures_iter(line.split('%').next().unwrap_or("")))
        .filter_map(|c| {
            if &c[0] == "|" {
                Some(Mark::Bar)
            } else {
                note(c)
            }
        })
        .take(EXCERPT_LIMIT)
        .collect()
}

fn abc(text: &str) -> Vec<Mark> {
    static NOTES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#""[^"]*"|![^!]*!|\||([_=^]?)([a-gA-GzZ])([,']*)(\d*)(/*)(\d*)"#).unwrap()
    });
    let lines = text.lines().map(str::trim);
    let unit = lines
        .clone()
        .find_map(|s| s.strip_prefix("L:1/")?.trim().parse::<u16>().ok())
        .unwrap_or(8);
    excerpt(
        lines.filter(|s| s.as_bytes().get(1) != Some(&b':')),
        &NOTES,
        |c| {
            let note = c.get(2)?.as_str();
            if note.eq_ignore_ascii_case("z") {
                return Some(Mark::Rest);
            }
            let base = if note.as_bytes()[0].is_ascii_lowercase() {
                7
            } else {
                0
            };
            let multiple = c[4].parse::<u16>().unwrap_or(1).max(1);
            let div = c[6].parse::<u16>().unwrap_or(1 << c[5].len().min(6));
            Some(Mark::Note {
                step: base + pitch(note)? + octave(&c[3]),
                alter: accidental(&c[1]),
                denom: (unit.saturating_mul(div) / multiple).max(1),
                chord: false,
            })
        },
    )
}

fn lily(text: &str) -> Vec<Mark> {
    static NOTES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"\\[a-zA-Z]+|"[^"]*"|\||\b([a-gr])(is|es)?(?:\b|(\d+))([,']*)(\d*)\.*"#)
            .unwrap()
    });
    let relative = text.contains("\\relative");
    let body = text.split_once('{').map_or(text, |(_, body)| body);
    let mut step = 0;
    let mut denom = 4;
    excerpt(body.lines(), &NOTES, |c| {
        let note = c.get(1)?.as_str();
        denom = c
            .get(3)
            .map_or(&c[5], |n| n.as_str())
            .parse::<u16>()
            .unwrap_or(denom)
            .max(1);
        if note == "r" {
            return Some(Mark::Rest);
        }
        let degree = pitch(note)?;
        let base = if relative {
            step + ((degree - step + 3).rem_euclid(7) - 3)
        } else {
            degree - 7
        };
        step = (base + octave(&c[4])).clamp(-70, 70);
        Some(Mark::Note {
            step,
            alter: accidental(c.get(2).map_or("", |v| v.as_str())),
            denom,
            chord: false,
        })
    })
}

pub(super) fn compressed(bytes: &[u8]) -> Result<Preview, String> {
    read(
        "musicxml",
        std::str::from_utf8(&unpack(bytes)?).map_err(|e| e.to_string())?,
    )
}

/// Resolve the declared score with the same entry limits as the passive reader.
pub fn unpack(bytes: &[u8]) -> Result<Vec<u8>, String> {
    use little_clip_core::zip_content::{archive, entry};
    let mut zip = archive(bytes)?;
    let manifest = entry(&mut zip, "META-INF/container.xml", 64 * 1024)?;
    let container = crate::xml(&manifest)?;
    let name = container
        .descendants()
        .find(|n| n.has_tag_name("rootfile"))
        .and_then(|n| n.attribute("full-path"))
        .ok_or("Missing score in MusicXML archive")?;
    entry(&mut zip, name, 4 * 1024 * 1024)
}

fn xml(text: &str) -> Result<Vec<Mark>, String> {
    let xml = crate::xml(text.as_bytes())?;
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
    let denom = match get("type").unwrap_or_default() {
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
    #[test]
    fn archive_uses_declared_part_and_never_expands_custom_entities() {
        use std::io::{Cursor, Write};
        let score = r#"<!DOCTYPE score-partwise PUBLIC "MusicXML" "https://example.invalid/partwise.dtd">
            <score-partwise><part><measure><note><pitch><step>D</step><octave>4</octave></pitch></note></measure></part></score-partwise>"#;
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, body) in [
            (
                "META-INF/container.xml",
                r#"<container><rootfiles><rootfile full-path="music/test.xml"/></rootfiles></container>"#,
            ),
            ("music/test.xml", score),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        let bytes = zip.finish().unwrap().into_inner();
        assert!(
            matches!(compressed(&bytes).unwrap().content, Content::Score(m) if matches!(m[0], Mark::Note {step: 1, ..}))
        );
        assert!(xml(r#"<!DOCTYPE score-partwise [<!ENTITY a "bad">]><score-partwise><part/></score-partwise>"#).is_err());
    }
    #[test]
    fn excerpts_skip_comments_and_keep_duration_and_rest_tokens() {
        for marks in [
            abc("X:1\nL:1/8\nK:C\nD z| % ignore"),
            lily("{ d'8 r | % comment\n}"),
        ] {
            assert!(matches!(
                marks.as_slice(),
                [
                    Mark::Note {
                        step: 1,
                        denom: 8,
                        ..
                    },
                    Mark::Rest,
                    Mark::Bar
                ]
            ));
        }
    }
}
