//! JSON Canvas 1.0. Preserve array order for z-ordering and resolve endpoints once.
use serde::Deserialize;
use std::collections::HashMap;

pub const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_NODES: usize = 4096;
const MAX_EDGES: usize = 8192;

#[derive(Deserialize, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Background {
    #[default]
    Cover,
    Ratio,
    Repeat,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Body {
    Text {
        text: String,
    },
    File {
        file: String,
        #[serde(default)]
        subpath: String,
    },
    Link {
        url: String,
    },
    Group {
        #[serde(default)]
        label: String,
        #[serde(default)]
        background: String,
        #[serde(default, rename = "backgroundStyle")]
        style: Background,
    },
}

impl Body {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Text { .. } => "Text",
            Self::File { .. } => "File",
            Self::Link { .. } => "Link",
            Self::Group { .. } => "Group",
        }
    }
    pub fn content(&self) -> &str {
        match self {
            Self::Text { text } => text,
            Self::File { file, .. } => file,
            Self::Link { url } => url,
            Self::Group { label, .. } => label,
        }
    }
    pub fn resource(&self) -> Option<&str> {
        match self {
            Self::File { file, .. } => Some(file),
            Self::Group { background, .. } if !background.is_empty() => Some(background),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
pub struct Node {
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub color: String,
    #[serde(flatten)]
    pub body: Body,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Top,
    Right,
    Bottom,
    Left,
}
#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum End {
    None,
    Arrow,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEdge {
    id: String,
    from_node: String,
    from_side: Option<Side>,
    from_end: Option<End>,
    to_node: String,
    to_side: Option<Side>,
    to_end: Option<End>,
    #[serde(default)]
    color: String,
    #[serde(default)]
    label: String,
}

pub struct Endpoint {
    pub node: usize,
    pub side: Option<Side>,
    pub arrow: bool,
}
pub struct Edge {
    pub from: Endpoint,
    pub to: Endpoint,
    pub color: String,
    pub label: String,
}
#[derive(Deserialize)]
struct File {
    nodes: Option<Vec<Node>>,
    edges: Option<Vec<RawEdge>>,
}
pub struct Document {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub dangling: usize,
}
impl Document {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_BYTES {
            return Err("JSON Canvas exceeds 8 MiB".into());
        }
        let file: File =
            serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))
                .map_err(|e| format!("JSON Canvas · {e}"))?;
        let nodes = file.nodes.unwrap_or_default();
        let raw = file.edges.unwrap_or_default();
        if nodes.len() > MAX_NODES || raw.len() > MAX_EDGES {
            return Err("JSON Canvas exceeds 4,096 nodes or 8,192 connections".into());
        }
        let mut ids = HashMap::new();
        for (index, n) in nodes.iter().enumerate() {
            if n.id.is_empty() || ids.insert(n.id.as_str(), index).is_some() {
                return Err("Every canvas node needs a unique nonempty id".into());
            }
            if !(1..=10_000_000).contains(&n.width)
                || !(1..=10_000_000).contains(&n.height)
                || n.x.unsigned_abs().max(n.y.unsigned_abs()) > 10_000_000
            {
                return Err("Invalid canvas node dimensions or coordinates".into());
            }
        }
        let mut edges = Vec::with_capacity(raw.len());
        let mut dangling = 0;
        let mut seen = std::collections::HashSet::new();
        for e in raw {
            if e.id.is_empty() || !seen.insert(e.id) {
                return Err("Every connection needs a unique nonempty id".into());
            }
            let (Some(&a), Some(&b)) = (ids.get(e.from_node.as_str()), ids.get(e.to_node.as_str()))
            else {
                dangling += 1;
                continue;
            };
            edges.push(Edge {
                from: Endpoint {
                    node: a,
                    side: e.from_side,
                    arrow: e.from_end == Some(End::Arrow),
                },
                to: Endpoint {
                    node: b,
                    side: e.to_side,
                    arrow: e.to_end != Some(End::None),
                },
                color: e.color,
                label: e.label,
            });
        }
        Ok(Self {
            nodes,
            edges,
            dangling,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn honors_node_order_and_endpoint_defaults_and_counts_broken_links() {
        let doc=Document::parse(br##"{
            "nodes":[{"id":"z","type":"group","x":-10,"y":-20,"width":100,"height":100},
            {"id":"a","type":"file","file":"a.md","subpath":"#Idea","x":0,"y":0,"width":40,"height":30}],
            "edges":[{"id":"e","fromNode":"a","toNode":"z"},{"id":"lost","fromNode":"z","toNode":"gone"}]
        }"##).unwrap();
        assert_eq!(doc.nodes[0].id, "z");
        assert_eq!(doc.edges[0].from.node, 1);
        assert!(!doc.edges[0].from.arrow && doc.edges[0].to.arrow);
        assert_eq!(doc.dangling, 1);
    }

    #[test]
    fn rejects_invalid_geometry_ids_and_types() {
        let n = r#"{"id":"x","type":"text","text":"hello","x":0,"y":0,"width":12,"height":10}"#;
        for nodes in [
            format!("{n},{n}"),
            n.replace("12", "0"),
            n.replace("text", "code"),
        ] {
            assert!(Document::parse(format!(r#"{{"nodes":[{nodes}]}}"#).as_bytes()).is_err());
        }
        assert!(Document::parse(b"{}").unwrap().nodes.is_empty());
    }
}
