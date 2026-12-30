//! Aggregate before building the diagram. A recursive frame contributes
//! inclusive weight once per stack and self weight only at the leaf.
use super::*;
use std::collections::HashSet;
struct Node {
    parent: usize,
    depth: usize,
    weight: f64,
    name: Arc<str>,
}
pub(super) struct Samples {
    metrics: Vec<Metric>,
    primary: usize,
    nodes: Vec<Node>,
    edges: BTreeMap<(usize, Arc<str>), usize>,
    count: usize,
    frames: usize,
    pub partial: bool,
}
impl Samples {
    pub fn new(metrics: Vec<Metric>, primary: usize) -> Self {
        Self {
            metrics,
            primary,
            nodes: vec![],
            edges: BTreeMap::new(),
            count: 0,
            frames: 0,
            partial: false,
        }
    }
    // Frames arrive in leaf-to-root order.
    pub fn record(&mut self, stack: &[Arc<str>], values: &[f64]) -> Result<()> {
        if values.len() != self.metrics.len() || stack.is_empty() {
            return Err("Malformed profile sample".into());
        }
        self.frames += stack.len() * values.len();
        if self.frames > 12_000_000 {
            return Err("Profile stack budget exceeded".into());
        }
        let mut seen = HashSet::new();
        for (i, name) in stack.iter().enumerate() {
            if !seen.insert(name) {
                continue;
            }
            for (metric, &weight) in self.metrics.iter_mut().zip(values) {
                if metric.entries.len() >= NAMES && !metric.entries.contains_key(name) {
                    return Err("Profile name limit reached".into());
                }
                let total = metric.entries.entry(name.clone()).or_default();
                total.inclusive += weight;
                total.count += 1;
                if i == 0 {
                    total.value += weight;
                }
            }
        }
        self.count += 1;
        let weight = values[self.primary];
        if weight > 0. {
            self.add_path(stack, weight);
        } else if weight < 0. {
            self.partial = true;
        }
        Ok(())
    }
    fn add_path(&mut self, stack: &[Arc<str>], weight: f64) {
        let mut parent = usize::MAX;
        for (depth, name) in stack.iter().rev().enumerate() {
            if self.nodes.len() >= super::super::MAX_ROWS || depth >= 96 {
                self.partial = true;
                break;
            }
            let id = self.edges.entry((parent, name.clone())).or_insert_with(|| {
                self.nodes.push(Node {
                    parent,
                    depth,
                    name: name.clone(),
                    weight: 0.,
                });
                self.nodes.len() - 1
            });
            self.nodes[*id].weight += weight;
            parent = *id;
        }
    }
    pub fn finish(self, title: &str) -> Report {
        let mut doc = Report::new(title);
        let metric = &self.metrics[self.primary];
        let mut root = 0.;
        let mut next = vec![0.; self.nodes.len()];
        doc.limited = self.partial;
        for (i, node) in self.nodes.into_iter().enumerate() {
            let pos = if node.parent == usize::MAX {
                &mut root
            } else {
                &mut next[node.parent]
            };
            let start = *pos;
            *pos += node.weight;
            next[i] = start;
            let hot = metric.entries[&node.name];
            let detail = format!(
                "Depth {} · {} on this path\nSelf {} {} · inclusive {} {} across all stacks",
                node.depth, node.weight, hot.value, metric.unit, hot.inclusive, metric.unit
            );
            if !doc.row(
                &*node.name,
                format!("{} {}", node.weight, metric.unit),
                detail,
            ) {
                break;
            }
            doc.span(node.depth, start, start + node.weight);
        }
        if root > 0. {
            // Use a common percent axis for sample shares, never a time axis.
            for r in &mut doc.rows {
                if let Some(s) = &mut r.span {
                    s.start = s.start / root * 100.;
                    s.end = s.end / root * 100.;
                }
            }
            doc.visual = Visual::Timeline {
                unit: "% of weight",
            };
        } else {
            doc.row(
                "Flame graph",
                "No positive sample weight",
                "Select Hotspots for recorded values.",
            );
        }
        doc.summary = format!(
            "{} samples · {} frames · {} · {} {}",
            self.count,
            metric.entries.len(),
            metric.name,
            root,
            metric.unit
        );
        // Keep the input order until all sample weights have been assigned.
        let mut metrics = self.metrics;
        metrics[..=self.primary].rotate_right(1);
        doc.profile = Some(Box::new(Profile { metrics }));
        doc
    }
}
