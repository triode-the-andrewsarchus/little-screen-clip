//! Native flowchart formatting uses the same reparse and semantic comparison
//! as structural edits. Never infer an occurrence by searching for a label.
use super::*;

impl Shape {
    pub const ALL: [Self; 7] = [
        Self::Box,
        Self::Rounded,
        Self::Decision,
        Self::Circle,
        Self::Stadium,
        Self::Database,
        Self::Subroutine,
    ];

    fn wraps(self, fragment: &str) -> bool {
        let (left, right) = self.delimiters();
        fragment.starts_with(left)
            && fragment.ends_with(right)
            && fragment.len() >= left.len() + right.len()
    }
}

/// Supported Mermaid operators, independent from link labels and linkStyle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Connector {
    Arrow,
    Dotted,
    Thick,
    Plain,
    Both,
}
impl Connector {
    pub const ALL: [Self; 5] = [
        Self::Arrow,
        Self::Dotted,
        Self::Thick,
        Self::Plain,
        Self::Both,
    ];
    pub fn token(self) -> &'static str {
        match self {
            Self::Arrow => "-->",
            Self::Dotted => "-.->",
            Self::Thick => "==>",
            Self::Plain => "---",
            Self::Both => "<-->",
        }
    }
}

impl Editable {
    fn definition(&self, id: &str) -> Option<&Occurrence> {
        let n = &self.nodes.iter().find(|n| n.id == id)?;
        self.occurrences.iter().rev().find(|item| {
            item.id == id
                && item
                    .label
                    .as_ref()
                    .is_some_and(|label| label.text == n.label)
        })
    }

    /// Direct the inspector to a particular authored statement, including
    /// inline declarations. The returned byte range belongs to this revision.
    pub fn source_range(&self, target: &Target) -> Option<Range<usize>> {
        match target {
            Target::Node(id) => {
                let item = self
                    .definition(id)
                    .or_else(|| self.occurrences.iter().find(|n| n.id == *id))?;
                Some(item.span.start..item.label.as_ref().map_or(item.span.end, |l| l.span.end))
            }
            Target::Edge(id) => self.operator(id),
        }
    }

    /// One-based editor line for an offset in this source revision.
    pub fn line_number(&self, offset: usize) -> usize {
        1 + self
            .source
            .bytes()
            .take(offset)
            .filter(|&v| v == b'\n')
            .count()
    }
    /// The authored delimiter pair, independent of the renderer's theme.
    pub fn node_shape(&self, id: &str) -> Option<Shape> {
        let label = self.definition(id)?.label.as_ref()?;
        let raw = &self.source[label.span.clone()];
        Shape::ALL
            .into_iter()
            .filter(|shape| shape.wraps(raw))
            .max_by_key(|shape| {
                let (left, right) = shape.delimiters();
                left.len() + right.len()
            })
    }
    pub fn node_fill(&self, id: &str) -> Option<&str> {
        fill_value(&self.flow.nodes.get(self.node_index(id).ok()?)?.styles)
    }
    /// Only expose independently editable, single operators between two
    /// parser-owned endpoints. Repeated source/destination pairs are ambiguous.
    pub fn operator(&self, id: &str) -> Option<Range<usize>> {
        self.segment(id).map(|(_, op, _)| op)
    }
    pub(super) fn segment(&self, id: &str) -> Option<(&Occurrence, Range<usize>, &Occurrence)> {
        let edge = self.edges.iter().find(|edge| edge.id == id)?;
        if self
            .edges
            .iter()
            .filter(|e| e.from == edge.from && e.to == edge.to)
            .count()
            != 1
        {
            return None;
        }
        let mut pairs = self
            .occurrences
            .windows(2)
            .filter(|pair| pair[0].id == edge.from && pair[1].id == edge.to)
            .filter_map(|pair| {
                let op = self.operator_span(&pair[0], &pair[1])?;
                Some((&pair[0], op, &pair[1]))
            });
        let first = pairs.next()?;
        pairs.next().is_none().then_some(first)
    }
    fn operator_span(&self, from: &Occurrence, to: &Occurrence) -> Option<Range<usize>> {
        let start = from
            .label
            .as_ref()
            .map_or(from.span.end, |label| label.span.end);
        let between = self.source.get(start..to.span.start)?;
        if between.contains(['\n', '\r']) {
            return None;
        }
        let text = between.trim();
        let at = start + between.len() - between.trim_start().len();
        let token = Connector::ALL
            .iter()
            .map(|op| op.token())
            .find(|op| text.starts_with(op))?;
        let rest = text[token.len()..].trim();
        (rest.is_empty() || (rest.starts_with('|') && rest.ends_with('|')))
            .then_some(at..at + token.len())
    }

    pub(super) fn edit_operator(&self, id: &str, style: Connector) -> Result<String, String> {
        let mut next = self.source.to_string();
        next.replace_range(
            self.operator(id)
                .ok_or("This link has compound or ambiguous syntax.")?,
            style.token(),
        );
        Ok(next)
    }
    pub(super) fn add_edge_label(&self, id: &str, label: &str) -> Result<String, String> {
        let range = self
            .operator(id)
            .ok_or("This link has no independent label slot.")?;
        let mut next = self.source.to_string();
        next.insert_str(range.end, &format!("|{}|", quote(label)?));
        Ok(next)
    }
    pub(super) fn reshape(&self, id: &str, shape: Shape) -> Result<String, String> {
        self.node_index(id)?;
        let Some(label) = self.definition(id).and_then(|n| n.label.as_ref()) else {
            identifier(id)?;
            let (left, right) = shape.delimiters();
            return Ok(self.append(&format!("{id}{left}{}{right};", quote(id)?)));
        };
        let (left, right) = self
            .node_shape(id)
            .map(Shape::delimiters)
            .ok_or("Edit this structured shape in Source.")?;
        let (open, close) = shape.delimiters();
        let mut next = self.source.to_string();
        next.replace_range(label.span.end - right.len()..label.span.end, close);
        next.replace_range(label.span.start..label.span.start + left.len(), open);
        Ok(next)
    }
    pub(super) fn paint_node(&self, id: &str, value: &str) -> Result<String, String> {
        self.node_index(id)?;
        identifier(id)?;
        if value.len() != 7
            || !value.starts_with('#')
            || !value[1..].bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("Choose a six-digit RGB color.".into());
        }
        let declaration = regex::Regex::new(&format!(
            r"(?m)^[\t ]*style[\t ]+{}[\t ]+([^;\r\n%]+)",
            regex::escape(id)
        ))
        .unwrap();
        let fill = regex::Regex::new(r"(?:^|,)\s*fill\s*:\s*([^,\s]+)").unwrap();
        let range = declaration
            .captures_iter(&self.source)
            .filter_map(|c| {
                let body = c.get(1)?;
                let match_color = fill.captures(body.as_str())?.get(1)?;
                Some(body.start() + match_color.start()..body.start() + match_color.end())
            })
            .last();
        if let Some(r) = range {
            let mut next = self.source.to_string();
            next.replace_range(r, value);
            Ok(next)
        } else {
            Ok(self.append(&format!("style {id} fill:{value};")))
        }
    }

    pub(super) fn verify_shape(
        &self,
        after: &FlowchartModel,
        id: &str,
        shape: Shape,
        before: &mut Value,
        next: &Value,
    ) -> Result<(), String> {
        let index = self.node_index(id)?;
        let (left, right) = shape.delimiters();
        let (sample, _) = parse(&format!("flowchart TD\nitem{left}\"Sample\"{right}\n"))?;
        let node = after.nodes.get(index).ok_or("Changed node was removed.")?;
        if node.shape != sample.nodes[0].shape || node.layout_shape != sample.nodes[0].layout_shape
        {
            return Err("This shape is overridden by another declaration.".into());
        }
        let old = &self.flow.nodes[index];
        if old.label.is_none() && node.label.as_deref() == Some(id) {
            before["nodes"][index]["label"] = next["nodes"][index]["label"].clone();
            before["nodes"][index]["labelType"] = next["nodes"][index]["labelType"].clone();
        }
        for key in ["shape", "layoutShape"] {
            before["nodes"][index][key] = next["nodes"][index][key].clone();
        }
        Ok(())
    }
    pub(super) fn verify_fill(
        &self,
        after: &FlowchartModel,
        id: &str,
        value: &str,
        before: &mut Value,
        next: &Value,
    ) -> Result<(), String> {
        let index = self.node_index(id)?;
        let styles = &after.nodes.get(index).ok_or("Missing node")?.styles;
        let others = |s: &Vec<String>| {
            s.iter()
                .filter(|v| !is_fill(v))
                .cloned()
                .collect::<Vec<_>>()
        };
        if fill_value(styles) != Some(value)
            || others(styles) != others(&self.flow.nodes[index].styles)
        {
            return Err("Could not change the fill independently.".into());
        }
        before["nodes"][index]["styles"] = next["nodes"][index]["styles"].clone();
        Ok(())
    }
    pub(super) fn verify_connector(
        &self,
        after: &FlowchartModel,
        id: &str,
        style: Connector,
        before: &mut Value,
    ) -> Result<(), String> {
        let index = self.edge_index(id)?;
        let (sample, _) = parse(&format!("flowchart TD\nA {} B\n", style.token()))?;
        let operator = &meaning(&sample)?["edges"][0];
        if after.edges.get(index).is_none() {
            return Err("Missing connection".into());
        }
        for key in [
            "arrow",
            "type",
            "startMarker",
            "endMarker",
            "stroke",
            "strokeKind",
            "visibility",
            "length",
        ] {
            before["edges"][index][key] = operator[key].clone();
        }
        Ok(())
    }
}
fn is_fill(s: &str) -> bool {
    s.split_once(':')
        .is_some_and(|(key, _)| key.trim() == "fill")
}
fn fill_value(styles: &[String]) -> Option<&str> {
    styles
        .iter()
        .rev()
        .find(|s| is_fill(s))?
        .split_once(':')
        .map(|(_, v)| v.trim())
}

#[cfg(test)]
mod tests {
    use super::*;
    const EXAMPLE: &str = "flowchart LR\r\n  a[\"One\"] --> b{Ready}\r\n  b --> c\r\n  style a fill:#123456,stroke:#eee\r\n  %% keep this!\r\n";
    #[test]
    fn restyle_nodes_without_rewriting_inline_labels_or_classes() {
        let m = Editable::parse(EXAMPLE).unwrap();
        for shape in Shape::ALL {
            let s = m
                .apply(
                    EXAMPLE,
                    Change::Shape {
                        id: "a".into(),
                        shape,
                    },
                )
                .unwrap();
            assert_eq!(Editable::parse(&s).unwrap().node_shape("a"), Some(shape));
            let (left, right) = shape.delimiters();
            assert_eq!(
                s,
                EXAMPLE.replace("[\"One\"]", &format!("{left}\"One\"{right}"))
            );
        }
        let next = m
            .apply(
                EXAMPLE,
                Change::Fill {
                    id: "a".into(),
                    value: "#ffbbee".into(),
                },
            )
            .unwrap();
        assert_eq!(next, EXAMPLE.replace("#123456", "#ffbbee"));
        let next = m
            .apply(
                EXAMPLE,
                Change::Fill {
                    id: "b".into(),
                    value: "#ffbbee".into(),
                },
            )
            .unwrap();
        assert!(next.starts_with(EXAMPLE));
        assert!(next.ends_with("style b fill:#ffbbee;\r\n"));
        assert!(
            m.apply(
                EXAMPLE,
                Change::Fill {
                    id: "a".into(),
                    value: "red;X".into()
                }
            )
            .is_err()
        );
    }
    #[test]
    fn label_unlabelled_link_and_cycle_operators() {
        let m = Editable::parse(EXAMPLE).unwrap();
        let id = m.edges[0].id.clone();
        let next = m
            .apply(
                EXAMPLE,
                Change::EdgeLabel {
                    id,
                    label: "Run".into(),
                },
            )
            .unwrap();
        assert_eq!(next, EXAMPLE.replace("--> b", "-->|\"Run\"| b"));
        let m = Editable::parse(&next).unwrap();
        for style in Connector::ALL {
            let edited = m
                .apply(
                    &next,
                    Change::Connector {
                        id: m.edges[0].id.clone(),
                        style,
                    },
                )
                .unwrap();
            assert_eq!(edited, next.replacen("-->", style.token(), 1));
        }
    }
    #[test]
    fn parallel_connections_do_not_receive_unqualified_label_edits() {
        let s = "flowchart TD\n a-->b\n a --> b";
        let m = Editable::parse(s).unwrap();
        assert!(m.operator(&m.edges[0].id).is_none());
    }
}
