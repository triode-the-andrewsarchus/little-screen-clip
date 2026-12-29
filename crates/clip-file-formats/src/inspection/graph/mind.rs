use super::*;
use little_clip_core::zip_content::{archive_file, entry};
use serde_json::Value;
type Links = Vec<(String, String)>;

pub(super) fn read(file: &File) -> Result<Report, String> {
    let mut z = archive_file(file.try_clone().map_err(|e| e.to_string())?, 512 << 20)?;
    let mut d = Diagram::new("XMind");
    let mut links = Vec::new();
    if let Ok(data) = entry(&mut z, "content.json", 12 << 20) {
        json(&mut d, &mut links, &data)?;
    } else {
        let data = entry(&mut z, "content.xml", 12 << 20)?;
        xml(&mut d, &mut links, &data)?;
    }
    for (a, b) in links {
        if let (Some(&x), Some(&y)) = (d.ids.get(&a), d.ids.get(&b)) {
            d.edge(x, y)?;
        }
    }
    d.finish()
}
fn json(d: &mut Diagram, links: &mut Links, data: &[u8]) -> Result<(), String> {
    let sheets: Value = serde_json::from_slice(data).map_err(|e| e.to_string())?;
    for s in sheets.as_array().ok_or("Missing workbook sheets")? {
        d.sheet(s["title"].as_str().unwrap_or("Sheet"))?;
        topic(d, &s["rootTopic"], None)?;
        if let Some(edges) = s["relationships"].as_array() {
            for e in edges {
                link(links, e["end1Id"].as_str(), e["end2Id"].as_str())?;
            }
        }
    }
    Ok(())
}
fn link(links: &mut Links, a: Option<&str>, b: Option<&str>) -> Result<(), String> {
    if links.len() > 50000 {
        return Err("Excessive relationships".into());
    }
    if let (Some(x), Some(y)) = (a, b) {
        links.push((x.into(), y.into()));
    }
    Ok(())
}
fn topic(d: &mut Diagram, t: &Value, parent: Option<usize>) -> Result<(), String> {
    let title = t["title"].as_str().unwrap_or("Untitled");
    let notes = t["notes"]["plain"]["content"].as_str().unwrap_or_default();
    let i = d.node(title, "Topic", notes, parent, None)?;
    if let Some(id) = t["id"].as_str() {
        d.ids.insert(id.into(), i);
    }
    if let Some(children) = t["children"].as_object() {
        for item in children.values().filter_map(Value::as_array).flatten() {
            topic(d, item, Some(i))?;
        }
    }
    Ok(())
}
fn xml(d: &mut Diagram, links: &mut Links, data: &[u8]) -> Result<(), String> {
    let doc = crate::xml(data)?;
    let mut parents = HashMap::new();
    for n in doc.descendants().filter(|n| n.is_element()) {
        let title = n
            .children()
            .find(|n| n.has_tag_name("title"))
            .and_then(|n| n.text())
            .unwrap_or("Untitled");
        match n.tag_name().name() {
            "sheet" => {
                d.sheet(title)?;
            }
            "topic" => {
                let parent = n
                    .ancestors()
                    .skip(1)
                    .take(128)
                    .find_map(|a| parents.get(&a.id()).copied());
                let notes = n
                    .children()
                    .find(|n| n.has_tag_name("notes"))
                    .and_then(|n| n.descendants().find(|n| n.has_tag_name("plain")))
                    .and_then(|n| n.text())
                    .unwrap_or_default();
                let i = d.node(title, "Topic", notes, parent, None)?;
                parents.insert(n.id(), i);
                if let Some(id) = n.attribute("id") {
                    d.ids.insert(id.into(), i);
                }
            }
            "relationship" => link(links, n.attribute("end1"), n.attribute("end2"))?,
            _ => {}
        }
    }
    if d.graph.sheets.is_empty() {
        return Err("No XMind sheets".into());
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn linked_topics_keep_parent_and_notes() {
        let mut d = Diagram::new("Test");
        let t = serde_json::json!({"title":"Library","children":{"attached":[{"title":"Storage","notes":{"plain":{"content":"On disk"}}}]}});
        topic(&mut d, &t, None).unwrap();
        assert_eq!(d.graph.nodes[1].parent, Some(0));
        assert_eq!(d.report.rows[1].detail, "On disk");
    }
}
