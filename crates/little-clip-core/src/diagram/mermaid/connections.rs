//! Operate on independently identified links. Preserve the authored operator,
//! inline definitions, label spelling, indentation, comments and line endings.
use super::*;

impl Editable {
    pub(super) fn insert_step(
        &self,
        edge: &str,
        id: &str,
        label: &str,
        shape: Shape,
    ) -> Result<String, String> {
        let (_, op, to) = self
            .segment(edge)
            .ok_or("Select an independent arrow to insert a step.")?;
        let node = self.node_declaration(id, label, shape)?;
        let token = &self.source[op];
        let at = to.span.start;
        let gap = if self.source[..at].ends_with(char::is_whitespace) {
            ""
        } else {
            " "
        };
        let mut next = self.source.to_string();
        next.insert_str(at, &format!("{gap}{node} {token} "));
        Ok(next)
    }

    /// An endpoint that also declares a shape or belongs to a chain cannot
    /// be changed independently. Insertion is still possible on such links.
    fn endpoints(&self, edge: &str) -> Option<(&Occurrence, &Occurrence)> {
        let (a, _, z) = self.segment(edge)?;
        if a.label.is_some() || z.label.is_some() {
            return None;
        }
        self.standalone_range(a.span.start, z.span.end).ok()?;
        Some((a, z))
    }

    pub fn can_reconnect(&self, edge: &str) -> bool {
        self.endpoints(edge).is_some()
    }

    pub(super) fn reconnect(&self, edge: &str, from: &str, to: &str) -> Result<String, String> {
        let (a, z) = self
            .endpoints(edge)
            .ok_or("This connection shares a declaration. Reconnect it in Source.")?;
        for node in [from, to] {
            self.node_index(node)?;
            identifier(node)?;
        }
        if self
            .edges
            .iter()
            .any(|e| e.id != edge && e.from == from && e.to == to)
        {
            return Err("This step pair already has a link. Use Source for parallel links.".into());
        }
        let mut next = self.source.to_string();
        next.replace_range(z.span.clone(), to);
        next.replace_range(a.span.clone(), from);
        Ok(next)
    }

    pub(super) fn verify_insertion(
        &self,
        edge: &str,
        id: &str,
        node: &str,
        before: &mut Value,
        next: &mut Value,
    ) -> Result<(), String> {
        let i = self.edge_index(edge)?;
        let (_, op, to) = self.segment(edge).ok_or("Missing Mermaid link")?;
        // Parse the exact added fragment in isolation. An indexed linkStyle
        // moving onto the new segment must not be silently accepted.
        let (sample, _) = parse(&format!(
            "flowchart TD\n{node} {} {}\n",
            &self.source[op], to.id
        ))?;
        let expected = meaning(&sample)?;
        if remove_step(next, id)? != expected["nodes"][0] {
            return Err("The inserted step conflicts with another declaration.".into());
        }
        let links = next["edges"].as_array_mut().ok_or("Missing connections")?;
        if links.len() != self.edges.len() + 1 || links.remove(i + 1) != expected["edges"][0] {
            return Err(
                "This insertion would change a styled or compound link. Use Source.".into(),
            );
        }
        before["edges"][i]["to"] = id.into();
        Ok(())
    }
}

/// Compare the two models on either side of an insertion or a bypass, including
/// the membership of every other node in nested subgraphs.
pub(super) fn remove_step(model: &mut Value, id: &str) -> Result<Value, String> {
    if let Some(groups) = model["subgraphs"].as_array_mut() {
        for group in groups {
            if let Some(members) = group["nodes"].as_array_mut() {
                members.retain(|n| n != id);
            }
        }
    }
    let nodes = model["nodes"].as_array_mut().ok_or("Missing nodes")?;
    let index = nodes
        .iter()
        .position(|n| n["id"] == id)
        .ok_or("Missing step")?;
    Ok(nodes.remove(index))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn insert(s: &str, i: usize) -> Result<String, String> {
        let m = Editable::parse(s)?;
        m.apply(
            s,
            Change::Insert {
                edge: m.edges[i].id.clone(),
                id: "gate".into(),
                label: "Review".into(),
                shape: Shape::Decision,
            },
        )
    }

    #[test]
    fn insertion_splits_the_selected_segment_and_keeps_inline_definitions_and_line_endings() {
        let s = "flowchart LR\r\n%% owner\r\n A[One] -.->|yes| B[Two] --> C;\r\n";
        let updated = insert(s, 0).unwrap();
        assert_eq!(
            updated,
            s.replace("|yes| B", "|yes| gate{\"Review\"} -.-> B")
        );
        let after = Editable::parse(&updated).unwrap();
        assert_eq!(after.edges[0].label, "yes");
        assert_eq!(after.edges[1].label, "");
        assert_eq!(after.edges[1].to, "B");
        assert_eq!(after.edges[2].from, "B");
        assert!(!after.can_reconnect(&after.edges[0].id));
        assert_eq!(
            insert("graph TD\nA-->B\n", 0).unwrap(),
            "graph TD\nA--> gate{\"Review\"} --> B\n"
        );
    }

    #[test]
    fn inserted_node_joins_its_subgraph_and_preserves_independent_memberships() {
        let s = "flowchart LR\nsubgraph stock\n A --> B\nend\nB --> C\n";
        let edited = insert(s, 0).unwrap();
        let m = Editable::parse(&edited).unwrap();
        assert!(m.flow.subgraphs[0].nodes.contains(&"gate".into()));
        let removal = m.checked_removal(&Target::Node("gate".into())).unwrap();
        assert!(matches!(removal, Change::Bypass { .. }));
        assert!(m.apply(s, removal.clone()).is_err());
        assert_eq!(m.apply(&edited, removal).unwrap(), s);
    }

    #[test]
    fn refuse_parallel_case_and_linkstyle_index_drift() {
        assert!(insert("flowchart LR\n A --> B\n A -->|later| B\n", 1).is_err());
        assert!(
            insert(
                "flowchart LR\n A --> B\n B --> C\n linkStyle 1 stroke:red\n",
                0
            )
            .is_err()
        );
        assert!(insert("graph LR\n A --> B\n gate[Previous]\n", 0).is_err());
    }

    #[test]
    fn reconnect_preserves_the_operator_style_and_spacing_and_guards_the_original_draft() {
        let s = "flowchart LR\n A[Fetch]\n B[Sort]\n C[Ship]\n A   ==>|bulk| B;\n linkStyle 0 stroke:red\n";
        let m = Editable::parse(s).unwrap();
        let edge = m.edges[0].id.clone();
        assert!(m.can_reconnect(&edge));
        let edit = Change::Reconnect {
            edge,
            from: "C".into(),
            to: "A".into(),
        };
        assert!(m.apply("graph TD\n X-->Y", edit.clone()).is_err());
        assert_eq!(
            m.apply(s, edit).unwrap(),
            s.replace("A   ==>|bulk| B", "C   ==>|bulk| A")
        );
    }

    #[test]
    fn reconnect_never_discards_an_implicit_node_or_retargets_an_adjacent_segment() {
        for s in [
            "graph LR\n A --> B --> C\n",
            "graph LR\n A --> B\n C\n",
            "graph LR\n A --> B[Two]\n C\n",
        ] {
            let m = Editable::parse(s).unwrap();
            let change = Change::Reconnect {
                edge: m.edges[0].id.clone(),
                from: "A".into(),
                to: "C".into(),
            };
            assert!(m.apply(s, change).is_err(), "{s}");
        }
    }
}
