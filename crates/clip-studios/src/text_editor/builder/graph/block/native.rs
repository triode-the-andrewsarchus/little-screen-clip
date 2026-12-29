//! Match the bundled draw adapter by canonical identifier. Duplicate keys
//! stay accessible in the source outline but never receive a native hit.
use super::*;
use std::fmt::Write as _;

fn encoded(key: &str) -> Option<String> {
    if key.is_empty() || key.len() > 128 {
        return None;
    }
    let mut result = String::with_capacity(2 * key.len());
    for byte in key.bytes() {
        write!(result, "{byte:02x}").ok()?;
    }
    Some(result)
}

pub(in crate::text_editor::builder::graph) fn literal(token: &str) -> String {
    let text = value(token, 0..token.len());
    match token.as_bytes().first() {
        Some(b'"') => text.replace("\\\"", "\""),
        Some(b'\'') => text.replace("\\'", "'"),
        _ => text.to_owned(),
    }
}

impl Regions {
    pub(super) fn index_artwork(&mut self, g: &Graph) {
        let offset = g.nodes.len();
        let ids: Vec<_> = g.nodes.iter().map(|n| encoded(&n.key)).collect();
        for (i, name) in ids.iter().enumerate() {
            let Some(key) = name else { continue };
            self.native
                .put(format!("graph-0-bd-node-{key}"), Pick::from(i));
            if let Some(owner) = self.owners[i].area {
                self.native.put(
                    format!("graph-0-bd-owner-{key}"),
                    Pick::from(offset + owner),
                );
            }
        }
        for (i, area) in self.areas.iter().enumerate() {
            if let Some(key) = encoded(&area.key) {
                self.native
                    .put(format!("graph-0-bd-area-{key}"), Pick::from(offset + i));
            }
        }
        for (i, link) in g.links.iter().enumerate() {
            let (lhs, rhs) = link.arrow.endpoints(link.from, link.to);
            if let (Some(a), Some(b)) = (&ids[lhs], &ids[rhs]) {
                self.native
                    .put(format!("graph-0-bd-edge-{a}-{b}"), Pick::Link(i));
            }
        }
    }
}

pub(in crate::text_editor::builder::graph) fn target(g: &Graph, key: &str) -> Option<Pick> {
    g.regions.as_ref()?.native.pick(key)
}
