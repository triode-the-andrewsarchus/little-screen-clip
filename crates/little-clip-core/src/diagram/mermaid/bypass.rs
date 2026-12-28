//! A bypass is the inverse of inserting a step. The retained arrow keeps its
//! label and style. A second meaningful arrow must never disappear silently.
use super::*;

impl Editable {
    /// Prove the available removal on the selection worker. Plain Delete and
    /// bypass have different effects and are presented as distinct actions.
    pub fn checked_removal(&self, target: &Target) -> Option<Change> {
        let change = if let Target::Node(id) = target
            && let Some((enter, leave)) = self.through(id)
        {
            Change::Bypass {
                id: id.clone(),
                from: enter.from.clone(),
                to: leave.to.clone(),
            }
        } else {
            Change::Delete(target.clone())
        };
        self.revised(&self.source, change.clone())
            .ok()
            .map(|_| change)
    }

    fn through(&self, id: &str) -> Option<(&Edge, &Edge)> {
        let mut incoming = self.edges.iter().filter(|edge| edge.to == id);
        let mut outgoing = self.edges.iter().filter(|edge| edge.from == id);
        let (enter, leave) = (incoming.next()?, outgoing.next()?);
        if incoming.next().is_some()
            || outgoing.next().is_some()
            || enter.from == leave.to
            || self
                .edges
                .iter()
                .any(|edge| edge.from == enter.from && edge.to == leave.to)
        {
            return None;
        }
        Some((enter, leave))
    }

    /// Give the patch and the semantic check the same choice of surviving
    /// edge. One edge must be unlabelled and either plain or a style match.
    fn bypass_links(&self, id: &str, from: &str, to: &str) -> Result<(&Edge, &Edge), String> {
        let (enter, leave) = self
            .through(id)
            .filter(|(a, b)| a.from == from && b.to == to)
            .ok_or("Bypass needs a single route through this step.")?;
        let directed = |edge: &Edge| {
            let op = &self.source[self.operator(&edge.id)?];
            matches!(op, "-->" | "==>" | "-.->").then_some(op)
        };
        let left = directed(enter).ok_or("Expected a directed incoming link.")?;
        let right = directed(leave).ok_or("Expected a directed outgoing link.")?;
        if leave.label.is_empty() && (right == "-->" || left == right) {
            Ok((enter, leave))
        } else if enter.label.is_empty() && (left == "-->" || left == right) {
            Ok((leave, enter))
        } else {
            Err("Bypass would lose a link label or style. Use Source.".into())
        }
    }

    pub(super) fn bypass(&self, id: &str, from: &str, to: &str) -> Result<String, String> {
        self.node_index(id)?;
        let (keep, drop) = self.bypass_links(id, from, to)?;
        let (start, _, end) = self.segment(&keep.id).ok_or("Missing retained link")?;
        let (a, _, z) = self.segment(&drop.id).ok_or("Missing removed link")?;
        let (old, neighbor, other) = if drop.from == id {
            (end, z, a)
        } else {
            (start, a, z)
        };
        let mut edits = self.step_declarations(id, old, other)?;
        if old.span == other.span {
            // A --> B --> C. Keep the original delimiters around A and C.
            let span = if drop.from == id {
                old.span.start..z.span.start
            } else {
                a.declaration().end..old.declaration().end
            };
            edits.push((span, ""));
        } else {
            // A --> B and B --> C. Transfer the whole neighboring declaration,
            // including its shape, into the retained statement.
            edits.push((old.declaration(), &self.source[neighbor.declaration()]));
            edits.push((
                self.remove_statement(a.span.start..z.declaration().end)?,
                "",
            ));
        }
        crate::diagram::apply_edits(&self.source, edits)
    }

    fn step_declarations(
        &self,
        id: &str,
        b: &Occurrence,
        c: &Occurrence,
    ) -> Result<Vec<(Range<usize>, &str)>, String> {
        let mut declarations = self
            .occurrences
            .iter()
            .filter(|o| o.id == id && o.span != b.span && o.span != c.span);
        let extra = declarations.next();
        let count = 1 + usize::from(b.span != c.span) + usize::from(extra.is_some());
        if declarations.next().is_some() || self.references.get(id) != Some(&count) {
            return Err("This step has other references. Edit them in Source.".into());
        }
        let mut edits = Vec::new();
        if let Some(node) = extra {
            edits.push((self.remove_statement(node.declaration())?, ""));
        }
        Ok(edits)
    }

    fn remove_statement(&self, span: Range<usize>) -> Result<Range<usize>, String> {
        let code = self.standalone_range(span.start, span.end)?;
        let tail = &self.source[code.end..];
        if tail.starts_with("%%") {
            return Ok(code);
        }
        let start = self.source[..code.start]
            .rfind(['\n', '\r'])
            .map_or(0, |at| at + 1);
        let ending = tail
            .strip_prefix("\r\n")
            .map_or(usize::from(!tail.is_empty()), |_| 2);
        Ok(start..code.end + ending)
    }

    pub(super) fn verify_bypass(
        &self,
        id: &str,
        from: &str,
        to: &str,
        before: &mut Value,
    ) -> Result<(), String> {
        let (keep, drop) = self.bypass_links(id, from, to)?;
        let op = self.operator(&drop.id).ok_or("Missing link")?;
        let (sample, _) = parse(&format!(
            "flowchart TD\n{} {} {}\n",
            drop.from, &self.source[op], drop.to
        ))?;
        connections::remove_step(before, id)?;
        let links = before["edges"]
            .as_array_mut()
            .ok_or("Missing connections")?;
        let updated = &mut links[self.edge_index(&keep.id)?];
        updated["from"] = from.into();
        updated["to"] = to.into();
        if links.remove(self.edge_index(&drop.id)?) != meaning(&sample)?["edges"][0] {
            return Err("Bypass would lose a link label or style. Use Source.".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bypass(source: &str, id: &str, from: &str, to: &str) -> String {
        let model = Editable::parse(source).unwrap();
        let change = Change::Bypass {
            id: id.into(),
            from: from.into(),
            to: to.into(),
        };
        let updated = model.apply(source, change).unwrap_or_else(|err| {
            panic!("{source:?}: {err} ({:?})", model.references);
        });
        assert!(matches!(
            model.checked_removal(&Target::Node(id.into())),
            Some(Change::Bypass { .. })
        ));
        updated
    }

    #[test]
    fn retain_a_label_on_either_side_of_an_inline_step() {
        let source = "\u{feff}flowchart LR\r\n A[One] -.->|yes| B{Review} -.-> C[Three] --> D;\r\n";
        assert_eq!(
            bypass(source, "B", "A", "C"),
            source.replace("B{Review} -.-> ", "")
        );
        let other = "graph TD\n A[One] --> B ==>|ready| C[Three]\n";
        assert_eq!(bypass(other, "B", "A", "C"), other.replace(" --> B ", " "));
        let thick = "graph LR\n A --> B ==> C\n";
        assert_eq!(bypass(thick, "B", "A", "C"), "graph LR\n A ==> C\n");
    }

    #[test]
    fn remove_the_independent_step_without_losing_comments_or_neighbors() {
        let source =
            "flowchart LR\r\n  A[One] --> B[Two]\r\n  %% Keep this\r\n  B --> C[Three];\r\n";
        assert_eq!(
            bypass(source, "B", "A", "C"),
            "flowchart LR\r\n  A[One] --> C[Three]\r\n  %% Keep this\r\n"
        );
        let order = include_str!("../../../../../docs/examples/diagrams/fulfillment.mermaid");
        assert_eq!(
            bypass(order, "pack", "check", "ship"),
            order
                .replace("    pack[\"Pack order\"]\n", "")
                .replace("|Yes| pack", "|Yes| ship")
                .replace("    pack --> ship\n", "")
        );
    }

    #[test]
    fn bypass_never_merges_branches_labels_or_retargets_indexed_styles() {
        for body in [
            "A --> B --> A",
            "A --> B --> C\nD --> B",
            "A --> B --> C\nB --> D",
            "A --> B --> C\nA --> C",
            "A -->|in| B -->|out| C",
            "A ==> B -.-> C",
            "A --- B --> C",
            "A --> B <--> C",
            "A --> B --> C\nstyle B fill:red",
            "A --> B --> C\nlinkStyle 1 stroke:red",
            "A --> B --> C\nD --> E\nlinkStyle 2 stroke:red",
            "A --> B --> C\nclick B callback",
        ] {
            let model = Editable::parse(&format!("graph TD\n{body}\n")).unwrap();
            assert!(
                model.checked_removal(&Target::Node("B".into())).is_none(),
                "{body}"
            );
        }
    }
}
