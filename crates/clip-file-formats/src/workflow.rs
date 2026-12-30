//! Only graph topology and display labels survive a ComfyUI metadata probe.
use serde_json::Value;
use std::{
    collections::HashMap,
    io::{Read, Seek},
    sync::atomic::AtomicBool,
};
pub struct Graph {
    pub limited: bool,
    pub nodes: Vec<(String, [f32; 2])>,
    pub edges: Vec<(usize, usize)>,
}
impl Graph {
    pub fn heap_bytes(&self) -> usize {
        self.nodes.capacity() * size_of::<(String, [f32; 2])>()
            + self.nodes.iter().map(|n| n.0.capacity()).sum::<usize>()
            + self.edges.capacity() * size_of::<(usize, usize)>()
    }
    pub fn read_json(
        path: &std::path::Path,
        file: &mut (impl Read + Seek),
        bytes: u64,
        token: &AtomicBool,
    ) -> Option<Self> {
        if bytes > 2_097_152
            || !path.extension()?.eq_ignore_ascii_case("json")
            || token.load(std::sync::atomic::Ordering::Relaxed)
        {
            return None;
        }
        file.rewind().ok()?;
        let mut bytes = vec![];
        file.take(2_097_153).read_to_end(&mut bytes).ok()?;
        Self::parse(&bytes)
    }
    pub(crate) fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > 2_097_152 {
            return None;
        }
        let doc: Value = serde_json::from_slice(bytes).ok()?;
        let value = doc.get("workflow").unwrap_or(&doc);
        if let (Some(nodes), Some(links)) = (value["nodes"].as_array(), value["links"].as_array()) {
            Self::layout(nodes, links)
        } else {
            Self::api(doc.get("prompt").unwrap_or(&doc))
        }
    }
    fn layout(nodes: &[Value], links: &[Value]) -> Option<Self> {
        let mut graph = Self {
            limited: nodes.len() > 256 || links.len() > 1024,
            nodes: vec![],
            edges: vec![],
        };
        let mut ids = HashMap::new();
        for node in nodes.iter().take(256) {
            let typ = node.get("type")?.as_str()?;
            let title = node["title"].as_str().unwrap_or(typ);
            let pos = &node["pos"];
            let coord = |i: usize| {
                pos.get(i)
                    .or_else(|| pos.get(i.to_string()))?
                    .as_f64()
                    .map(|v| v.clamp(-1e6, 1e6) as f32)
            };
            ids.insert(node["id"].to_string(), graph.nodes.len());
            graph
                .nodes
                .push((title.chars().take(64).collect(), [coord(0)?, coord(1)?]));
        }
        for link in links.iter().take(1024) {
            let a = link.get("origin_id").unwrap_or(&link[1]);
            let b = link.get("target_id").unwrap_or(&link[3]);
            if let (Some(&from), Some(&to)) = (ids.get(&a.to_string()), ids.get(&b.to_string())) {
                graph.edges.push((from, to))
            }
        }
        (!graph.nodes.is_empty()).then_some(graph)
    }
    fn api(doc: &Value) -> Option<Self> {
        let map = doc.as_object()?;
        let ids: HashMap<_, _> = map
            .keys()
            .take(256)
            .enumerate()
            .map(|(i, k)| (k.as_str(), i))
            .collect();
        let mut graph = Self {
            limited: map.len() > 256,
            nodes: vec![],
            edges: vec![],
        };
        for (i, n) in map.values().take(256).enumerate() {
            let name = n["class_type"].as_str()?;
            graph.nodes.push((
                name.chars().take(64).collect(),
                [(i % 5) as f32 * 210., (i / 5) as f32 * 115.],
            ));
            let inputs = n["inputs"].as_object()?;
            graph.limited |= inputs.len() > 64;
            for v in inputs.values().take(64) {
                if let Some(pair) = v.as_array()
                    && pair.len() == 2
                    && pair[1].is_u64()
                    && let Some(&src) = pair[0].as_str().and_then(|id| ids.get(id))
                {
                    if graph.edges.len() == 1024 {
                        graph.limited = true;
                        break;
                    }
                    graph.edges.push((src, i))
                }
            }
        }
        (!graph.nodes.is_empty()).then_some(graph)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reports_clipping_in_layout_and_api() {
        let nodes = vec![serde_json::json!({"id":1, "type":"test","pos":[1,2]}); 257];
        let graph = Graph::layout(&nodes, &[]).unwrap();
        assert!(graph.limited);
        assert_eq!(graph.nodes.len(), 256);
        let inputs: serde_json::Map<_, _> = (0..65).map(|i| (i.to_string(), Value::Null)).collect();
        let doc = serde_json::json!({"n":{"class_type":"sample","inputs":inputs}});
        assert!(Graph::api(&doc).unwrap().limited);
    }

    #[test]
    fn exported_layout_and_api_links() {
        let g=Graph::parse(br#"{"nodes":[{"type":"A","id":1,"pos":[10,0]},{"type":"B","id":2,"pos":[19,0]}],"links":[[1,1,0,2,0,"IMAGE"]]}"#).unwrap();
        assert_eq!(g.edges, [(0, 1)]);
        let api=Graph::parse(br#"{"1":{"class_type":"A","inputs":{}},"2":{"class_type":"B","inputs":{"images":["1",0]}}}"#).unwrap();
        assert_eq!(api.edges, [(0, 1)]);
        assert!(Graph::parse(br#"{"nodes":[1],"links":[]}"#).is_none());
    }
}
