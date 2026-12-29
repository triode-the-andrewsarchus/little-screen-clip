//! The force layout can put multiple clients on exactly the same port axis.
//! Retry with native alignment hints so group bounds, paths, arrowheads and
//! service coordinates are always computed together. Never change the source.
use super::source::{self, Model, families::architecture::ArchitectureDiagramModel};
use std::collections::{BTreeMap, HashSet};

fn stacks(svg: &str) -> Result<Vec<Vec<&str>>, String> {
    let doc = super::super::engine_document(svg)?;
    let mut at = BTreeMap::<_, Vec<_>>::new();
    for n in doc
        .descendants()
        .filter(|n| n.attribute("class") == Some("architecture-service"))
    {
        if let (Some(pos), Some(id)) = (n.attribute_node("transform"), n.attribute_node("id")) {
            // Use slices from the original XML. Identifiers used below must
            // also occur in the parsed model, never arbitrary SVG content.
            if let Some(id) = svg[id.range_value()].strip_prefix("architecture-service-") {
                at.entry(&svg[pos.range_value()]).or_default().push(id);
            }
        }
    }
    Ok(at.into_values().filter(|ids| ids.len() > 1).collect())
}

fn chains(out: &mut String, model: &ArchitectureDiagramModel, axis: &str, sides: (char, char)) {
    // At a fan-in, only the first member belongs on the centerline. The
    // perpendicular hint separates its peers. Skip cycles and extra forks.
    let mut next = BTreeMap::new();
    let mut destinations = HashSet::new();
    for e in &model.edges {
        let ports = (e.lhs_dir, e.rhs_dir);
        let (a, b) = if ports == sides {
            (&e.lhs_id, &e.rhs_id)
        } else if ports == (sides.1, sides.0) {
            (&e.rhs_id, &e.lhs_id)
        } else {
            continue;
        };
        if !next.contains_key(a) && destinations.insert(b) {
            next.insert(a, b);
        }
    }
    for mut id in next.keys().copied().filter(|id| !destinations.contains(id)) {
        out.push_str(axis);
        out.push_str(id);
        while let Some(&to) = next.get(id) {
            out.push(' ');
            out.push_str(to);
            id = to;
        }
    }
}

fn hinted(source: &str, groups: &[Vec<&str>]) -> Option<String> {
    let Model::Architecture(model) = source::read(source).ok()? else {
        return None;
    };
    if !model.layout_hints.is_empty() {
        return None;
    }
    let mut copy = source.to_owned();
    let allowed: HashSet<_> = model.nodes.iter().map(|n| n.id.as_str()).collect();
    for ids in groups {
        if !ids.iter().all(|id| allowed.contains(id)) {
            return None;
        }
        let vertical_port = model.edges.iter().any(|edge| {
            (edge.lhs_id == ids[0] && matches!(edge.lhs_dir, 'T' | 'B'))
                || (edge.rhs_id == ids[0] && matches!(edge.rhs_dir, 'T' | 'B'))
        });
        copy.push_str(if vertical_port {
            "\nalign row "
        } else {
            "\nalign column "
        });
        copy.push_str(&ids.join(" "));
    }
    chains(&mut copy, &model, "\nalign row ", ('R', 'L'));
    chains(&mut copy, &model, "\nalign column ", ('B', 'T'));
    (copy.len() <= super::super::MAX_SOURCE).then_some(copy)
}

pub(super) fn separate(
    source: &str,
    svg: &mut String,
    render: impl Fn(&str) -> Result<String, String>,
) -> Result<bool, String> {
    let groups = stacks(svg)?;
    if groups.is_empty() {
        return Ok(false);
    }
    if let Some(aligned) = hinted(source, &groups)
        && let Ok(retry) = render(&aligned)
        && stacks(&retry)?.is_empty()
    {
        *svg = retry;
        return Ok(false);
    }
    Ok(true)
}

// The bottom port exits through the service caption. Mask only the
// letterforms, leaving the edge and its direction visible on both sides.
pub(super) fn captions(svg: &str) -> Result<String, String> {
    let doc = super::super::engine_document(svg)?;
    let mut edits = Vec::new();
    for node in doc
        .descendants()
        .filter(|n| n.attribute("class") == Some("architecture-service"))
    {
        if let Some(group) = node
            .children()
            .find(|n| n.attribute("text-anchor") == Some("middle"))
        {
            let pos = group.range();
            edits.push((pos.start..pos.start,r##"<g stroke="#fff" stroke-width="4" stroke-linejoin="round" paint-order="stroke fill">"##));
            edits.push((pos.end..pos.end, "</g>"));
        }
    }
    little_clip_core::diagram::apply_edits(svg, edits)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alignment_keeps_opposing_ports_and_does_not_mutate_the_source() {
        let source = "architecture-beta\n  service a(internet)[Web]\n  service b(internet)[App]\n  service c(server)[API]\n  service d(database)[DB]\n  a:R --> L:c\n  b:R --> L:c\n  c:B --> T:d";
        let copy = hinted(source, &[vec!["a", "b"]]).unwrap();
        assert!(copy.starts_with(source));
        assert!(copy.contains("align column a b"));
        assert!(copy.contains("align row a c"));
        assert!(copy.contains("align column c d"));
        assert!(!copy.contains("align row b c"));
        assert!(hinted(&copy, &[vec!["a", "b"]]).is_none());
    }
}
