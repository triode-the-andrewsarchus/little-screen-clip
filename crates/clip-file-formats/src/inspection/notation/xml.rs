use super::*;
use roxmltree::Node;

type Element<'a> = Node<'a, 'a>;
fn child<'a>(node: Element<'a>, name: &str) -> Option<&'a str> {
    node.children()
        .find(|n| n.has_tag_name(name))?
        .text()
        .map(str::trim)
}

fn pitched(note: Element<'_>) -> Option<u8> {
    let pitch = note.children().find(|n| n.has_tag_name("pitch"))?;
    if let Some(key) = pitch.text().and_then(|s| s.trim().parse::<u8>().ok()) {
        return (key <= 127).then_some(key);
    }
    let step = match child(pitch, "step")? {
        "C" => 0,
        "D" => 2,
        "E" => 4,
        "F" => 5,
        "G" => 7,
        "A" => 9,
        "B" => 11,
        _ => return None,
    };
    let octave = child(pitch, "octave")?.parse::<i8>().ok()?;
    let alter = child(pitch, "alter").unwrap_or("0").parse::<i8>().ok()?;
    let key = 12 * (i16::from(octave) + 1) + step + i16::from(alter);
    (0..=127).contains(&key).then_some(key as u8)
}

fn music_fields(node: Element<'_>, summary: &mut Inventory) {
    match node.tag_name().name() {
        "key" | "KeySig" if summary.key.is_empty() => {
            if let Some(fifths) = ["fifths", "accidental", "concertKey"]
                .iter()
                .find_map(|name| child(node, name)?.parse().ok())
            {
                summary.signature(fifths, child(node, "mode"))
            }
        }
        "time" | "TimeSig" if summary.meter.is_empty() => {
            let n = child(node, "beats").or_else(|| child(node, "sigN"));
            let d = child(node, "beat-type").or_else(|| child(node, "sigD"));
            if let (Some(n), Some(d)) = (n, d) {
                summary.meter = format!("{n}/{d}")
            }
        }
        "sound" if summary.tempo.is_none() => {
            summary.tempo = node
                .attribute("tempo")
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v > 0.);
        }
        _ => {}
    }
}

fn metadata(node: Element<'_>, summary: &mut Inventory) {
    let value = node.text().unwrap_or_default().trim();
    let name = match node.tag_name().name() {
        "metaTag" => node.attribute("name").unwrap_or_default(),
        "creator" => node.attribute("type").unwrap_or_default(),
        other => other,
    };
    match name {
        "work-title" | "workTitle" if !value.is_empty() => summary.title = value.to_owned(),
        "movement-title" | "movementTitle" if summary.title.is_empty() => {
            summary.title = value.to_owned()
        }
        "composer" if summary.composer.is_empty() => summary.composer = value.to_owned(),
        _ => music_fields(node, summary),
    }
}

pub(super) fn read(data: &[u8]) -> Result<Inventory, String> {
    let doc = crate::xml(data)?;
    let root = doc.root_element();
    let score = match root.tag_name().name() {
        "score-timewise" | "score-partwise" => root,
        "museScore" => root
            .children()
            .find(|n| n.has_tag_name("Score"))
            .ok_or("Missing MuseScore master score")?,
        _ => return Err("Unsupported score root".into()),
    };
    let mut result = Inventory::default();
    let mut parts = 0;
    let mut notes = 0;
    let mut measures = 0;
    let mut staff_count = 0;
    for node in score.children().filter(|n| n.is_element()) {
        match node.tag_name().name() {
            "Part" | "part" => parts += 1,
            "Staff" => staff_count += 1,
            "measure" => measures += 1,
            _ => {}
        }
    }
    if score.has_tag_name("score-timewise") {
        parts = score
            .children()
            .find(|n| n.has_tag_name("measure"))
            .map_or(0, |m| {
                m.children().filter(|p| p.has_tag_name("part")).count()
            });
    } else {
        measures = score
            .children()
            .filter(|n| n.has_tag_name("Staff") || n.has_tag_name("part"))
            .map(|p| {
                p.children()
                    .filter(|n| n.has_tag_name("Measure") || n.has_tag_name("measure"))
                    .count()
            })
            .max()
            .unwrap_or(0);
    }
    for n in score.descendants().filter(|n| n.is_element()) {
        if n.has_tag_name("Note") || n.has_tag_name("note") {
            if !n.children().any(|e| e.has_tag_name("rest")) {
                notes += 1;
                if let Some(key) = pitched(n) {
                    result.pitch(key)
                }
            }
        } else {
            metadata(n, &mut result);
        }
    }
    result.parts = Some(if parts > 0 { parts } else { staff_count }).filter(|&n| n > 0);
    result.measures = Some(measures);
    result.notes = Some(notes);
    Ok(result)
}

#[test]
fn partwise_totals_do_not_duplicate_bars_or_include_rests() {
    let data=br#"<score-partwise><work><work-title>Study</work-title></work><identification><creator type="composer">Test</creator></identification>
        <part><measure><attributes><key><fifths>2</fifths></key><time><beats>6</beats><beat-type>8</beat-type></time></attributes>
        <note><pitch><step>A</step><octave>4</octave></pitch></note></measure></part>
        <part><measure><note><rest/></note><note><pitch><step>B</step><alter>-1</alter><octave>3</octave></pitch></note></measure></part></score-partwise>"#;
    let s = read(data).unwrap();
    assert_eq!(s.title, "Study");
    assert_eq!(s.composer, "Test");
    assert_eq!(s.key, "2 sharps");
    assert_eq!(s.meter, "6/8");
    assert_eq!(
        (s.range, s.notes, s.measures, s.parts),
        (Some((58, 69)), Some(2), Some(1), Some(2))
    );
}
