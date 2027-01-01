use super::*;
use little_clip_core::zip_content::{archive_file, entry};
pub(super) fn read(
    file: &File,
    ext: &str,
    image: &mut Option<ImageThumbnail>,
) -> Result<Report, String> {
    let xml = document(file, ext, Some(image))?;
    let doc = crate::xml(&xml)?;
    let node = doc.root_element();
    if ext == "fcstd" {
        if !node.has_tag_name("Document") {
            return Err("Invalid document root".into());
        }
        let mut report = freecad(node)?;
        if image.is_some() {
            report.summary += " · saved preview";
        }
        Ok(report)
    } else if node.has_tag_name("museScore") {
        score(node)
    } else {
        Err("Invalid document root".into())
    }
}

pub(super) fn document(
    file: &File,
    ext: &str,
    image: Option<&mut Option<ImageThumbnail>>,
) -> Result<Vec<u8>, String> {
    let mut zip = archive_file(file.try_clone().map_err(|e| e.to_string())?, 1 << 30)?;
    if let Some(image) = image {
        *image = entry(&mut zip, "thumbnails/Thumbnail.png", 4 << 20)
            .ok()
            .and_then(|data| ImageThumbnail::generate(&data, 768, 768));
    }
    let name = if ext == "fcstd" {
        "Document.xml".to_owned()
    } else {
        if zip
            .file_names()
            .flatten()
            .any(|name| name == "META-INF/container.xml")
        {
            let manifest = entry(&mut zip, "META-INF/container.xml", 1 << 20)?;
            score_root(&manifest)?
        } else {
            // Legacy packages may omit the manifest. Prefer the top level to excerpts.
            zip.file_names()
                .flatten()
                .filter(|name| name.ends_with(".mscx"))
                .min_by_key(|name| name.matches('/').count())
                .ok_or("No MuseScore score in package")?
                .into_owned()
        }
    };
    entry(&mut zip, &name, 16 << 20)
}
fn score_root(manifest: &[u8]) -> Result<String, String> {
    crate::xml(manifest)?
        .descendants()
        .filter(|n| n.has_tag_name("rootfile"))
        .filter_map(|n| n.attribute("full-path"))
        .find(|name| name.ends_with(".mscx"))
        .map(str::to_owned)
        .ok_or_else(|| "Missing MuseScore root document in container.xml".into())
}

pub(super) mod cad;
fn types<'a>(root: roxmltree::Node<'a, '_>) -> std::collections::HashMap<&'a str, &'a str> {
    root.descendants()
        .filter(|n| n.has_tag_name("Object"))
        .filter_map(|n| Some((n.attribute("name")?, n.attribute("type")?)))
        .collect()
}

fn objects<'a, 'b>(root: roxmltree::Node<'a, 'b>) -> impl Iterator<Item = roxmltree::Node<'a, 'b>> {
    root.descendants().filter(|n| {
        n.has_tag_name("Object") && n.parent().is_some_and(|p| p.has_tag_name("ObjectData"))
    })
}

fn freecad(root: roxmltree::Node<'_, '_>) -> Result<Report, String> {
    let mut report = Report::new("FreeCAD · model features");
    let types = types(root);
    let mut by_name = std::collections::HashMap::new();
    let mut groups = Vec::new();
    for obj in objects(root) {
        let name = obj.attribute("name").unwrap_or_default();
        let mut children = Vec::new();
        let mut detail = String::new();
        let mut label = name;
        for value in obj.descendants().filter(|n| n.attribute("value").is_some()) {
            let key = value
                .ancestors()
                .find(|a| a.has_tag_name("Property"))
                .and_then(|n| n.attribute("name"))
                .unwrap_or_default();
            let v = value.attribute("value").unwrap_or_default();
            if key == "Label" {
                label = v;
            }
            if key == "Group" && value.has_tag_name("Link") {
                children.push(v);
            }
            if detail.len() < 8192 {
                detail += &format!("{key} · {v}\n");
            }
        }
        if !report.row(
            label,
            types.get(name).copied().unwrap_or(name),
            format!("{name}\n{detail}"),
        ) {
            break;
        }
        by_name.insert(name, groups.len());
        groups.push(children);
    }
    if report.rows.is_empty() {
        for (name, kind) in types {
            if !report.row(name, kind, "") {
                break;
            }
        }
    }
    if groups.iter().any(|g| !g.is_empty()) {
        group_components(&mut report, &by_name, &groups);
    }
    report.summary = format!("{} components · model properties", report.rows.len());
    Ok(report)
}
// A component may be shared by several groups. Visit each object once and
// retain disconnected or cyclic groups even when there is no root object.
fn group_components(
    report: &mut Report,
    ids: &std::collections::HashMap<&str, usize>,
    groups: &[Vec<&str>],
) {
    let mut roots = vec![true; groups.len()];
    for id in groups.iter().flatten().filter_map(|name| ids.get(name)) {
        roots[*id] = false;
    }
    let mut objects: Vec<_> = std::mem::take(&mut report.rows)
        .into_iter()
        .map(Some)
        .collect();
    let all = 0..objects.len();
    let mut stack = Vec::new();
    for i in all.clone().filter(|i| roots[*i]).chain(all) {
        stack.push((i, 0));
        while let Some((index, depth)) = stack.pop() {
            let Some(mut row) = objects[index].take() else {
                continue;
            };
            if depth > 0 {
                row.name = format!("{}└ {}", "  ".repeat((depth - 1).min(16)), row.name);
            }
            report.rows.push(row);
            stack.extend(
                groups[index]
                    .iter()
                    .rev()
                    .filter_map(|name| ids.get(name).map(|i| (*i, depth + 1))),
            );
        }
    }
    report.text_bytes = report
        .rows
        .iter()
        .map(|r| r.name.capacity() + r.detail.capacity() + r.value.capacity())
        .sum();
}
fn excerpt(measure: roxmltree::Node<'_, '_>) -> Vec<crate::reference::score::Mark> {
    use crate::reference::score::Mark;
    let mut notes = Vec::new();
    for event in measure
        .descendants()
        .filter(|n| n.has_tag_name("Chord") || n.has_tag_name("Rest"))
    {
        if event.has_tag_name("Rest") {
            notes.push(Mark::Rest);
            continue;
        }
        let denom = match event
            .children()
            .find(|n| n.has_tag_name("durationType"))
            .and_then(|n| n.text())
        {
            Some("whole") => 1,
            Some("half") => 2,
            Some("eighth") => 8,
            Some("16th") => 16,
            Some("32nd") => 32,
            _ => 4,
        };
        for (i, pitch) in event
            .children()
            .filter(|n| n.has_tag_name("Note"))
            .filter_map(|n| {
                n.children()
                    .find(|n| n.has_tag_name("pitch"))?
                    .text()?
                    .parse::<u8>()
                    .ok()
            })
            .enumerate()
        {
            let (step, alter) = [
                (0, 0),
                (0, 1),
                (1, 0),
                (1, 1),
                (2, 0),
                (3, 0),
                (3, 1),
                (4, 0),
                (4, 1),
                (5, 0),
                (5, 1),
                (6, 0),
            ][usize::from(pitch % 12)];
            notes.push(Mark::Note {
                step: step + 7 * (i16::from(pitch / 12) - 5),
                alter,
                denom,
                chord: i != 0,
            });
        }
    }
    notes
}
fn score(root: roxmltree::Node<'_, '_>) -> Result<Report, String> {
    let mut report = Report::new("MuseScore");
    let mut measures = Vec::new();
    for staff in root.descendants().filter(|n| n.has_tag_name("Staff")) {
        let part = staff.attribute("id").unwrap_or("1");
        for (i, measure) in staff
            .children()
            .filter(|n| n.has_tag_name("Measure"))
            .enumerate()
        {
            let notes = excerpt(measure);
            if !report.row(
                format!("Staff {part} · measure {}", i + 1),
                format!("{} marks", notes.len()),
                "Pitch and duration excerpt · source voicing and layout may differ",
            ) {
                break;
            }
            measures.push(notes);
        }
    }
    if !measures.is_empty() {
        report.visual = Visual::Score(measures);
    }
    for n in root.descendants().filter(|n| n.is_element()) {
        let key = match n.tag_name().name() {
            "metaTag" => n.attribute("name").unwrap_or("Metadata"),
            "trackName" => "Track",
            "longName" => "Instrument",
            "programVersion" => "MuseScore",
            _ => continue,
        };
        if let Some(value) = n.text().filter(|s| !s.trim().is_empty())
            && !report.row(key, value, "")
        {
            break;
        }
    }
    let count = |name: &str| root.descendants().filter(|n| n.has_tag_name(name)).count();
    report.summary = format!(
        "{} parts · {} staff measures · {} notes",
        count("Part"),
        count("Measure"),
        count("Note")
    );
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_links_group_children_once_even_with_cycles() {
        let xml = crate::xml(
            br#"<Document><ObjectData>
        <Object name="Pad"><Property name="Group"><Link value="Pad"/></Property></Object>
        <Object name="Body"><Property name="Group"><Link value="Pad"/></Property></Object>
        </ObjectData></Document>"#,
        )
        .unwrap();
        let report = freecad(xml.root_element()).unwrap();
        assert_eq!(report.rows.len(), 2);
        assert!(!report.summary.contains("saved preview"));
        assert_eq!(report.rows[0].name, "Body");
        assert_eq!(report.rows[1].name, "└ Pad");
    }

    #[test]
    fn score_root_uses_the_container_declaration() {
        let xml=br#"<container><rootfiles><rootfile full-path="Complete.mscx"/><rootfile full-path="Excerpts/Flute.mscx"/></rootfiles></container>"#;
        assert_eq!(score_root(xml).unwrap(), "Complete.mscx");
        assert!(score_root(b"<container/>").is_err());
    }

    #[test]
    fn score_links_measure_excerpt_and_instrument() {
        let xml=crate::xml(br#"<museScore><Score><Part><Instrument><longName>Flute</longName></Instrument></Part>
        <Staff><Measure><voice><Rest/><Chord><Note><pitch>67</pitch></Note></Chord></voice></Measure></Staff></Score></museScore>"#).unwrap();
        let report = score(xml.root_element()).unwrap();
        assert!(
            matches!(report.visual,Visual::Score(ref bars) if bars.len()==1 && bars[0].len()==2)
        );
        assert!(report.rows.iter().any(|r| r.value == "Flute"));
    }
}
