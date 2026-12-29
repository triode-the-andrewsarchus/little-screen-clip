//! Add tinted number backgrounds at the same positions in D2 SVG and PNG.
use d2_rs_target::Diagram;
use std::collections::BTreeMap;

pub(super) fn paint_svg(svg: &mut String, target: &Diagram) -> Result<(), String> {
    let badges: BTreeMap<_, _> = target
        .connections()
        .iter()
        .filter_map(|connection| {
            let bounds = d2_rs_scenebuild::sequence_badge(connection)?;
            Some((
                super::strokes::encoded_group(&connection.id),
                (bounds, &connection.text.label),
            ))
        })
        .collect();
    if badges.is_empty() {
        return Ok(());
    }
    let document = super::super::engine_document(svg)?;
    let mut edits = Vec::new();
    for group in document.descendants().filter(|node| node.has_tag_name("g")) {
        let Some(key) = group
            .attribute("class")
            .and_then(|classes| classes.split_ascii_whitespace().next())
        else {
            continue;
        };
        let Some((bounds, label)) = badges.get(key) else {
            continue;
        };
        let Some(text) = group
            .children()
            .find(|node| node.has_tag_name("text") && node.text() == Some(label.as_str()))
        else {
            continue;
        };
        let tint = group
            .children()
            .find(|node| node.has_tag_name("path") && node.attribute("class") == Some("connection"))
            .and_then(|path| path.attribute("stroke"))
            .unwrap_or("#384663");
        let tint = quick_xml::escape::escape(tint);
        let (x, y, width, height) = (bounds.x, bounds.y, bounds.width, bounds.height);
        let rect = format!(
            r#"<rect class="clip-d2-sequence-number" x="{x}" y="{y}" width="{width}" height="{height}" rx="4" fill="{tint}" fill-opacity="0.2"/>"#
        );
        edits.push((text.range().start, rect));
    }
    for (index, rect) in edits.into_iter().rev() {
        svg.insert_str(index, &rect);
    }
    Ok(())
}
