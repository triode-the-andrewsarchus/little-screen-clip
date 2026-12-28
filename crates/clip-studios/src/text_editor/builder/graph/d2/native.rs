//! Match the editor's source records to the same native names the D2 engine
//! uses for output. Never depend on SVG order or displayed labels.
use super::*;
use d2_source::{Names, Target};
use std::collections::{HashMap, hash_map::Entry};

#[derive(Default)]
pub(super) struct Native(HashMap<String, Option<Pick>>);

impl Native {
    fn put(&mut self, target: Target<'_>, pick: Pick) {
        match self.0.entry(target.key()) {
            Entry::Vacant(v) => {
                v.insert(Some(pick));
            }
            Entry::Occupied(mut v) => {
                v.insert(None);
            }
        }
    }
    pub(super) fn index(g: &Graph, source: &str) -> Option<Self> {
        let mut names = Names::default();
        let mut index = Self::default();
        for (node, n) in g.nodes.iter().enumerate() {
            let id = names.object(&n.key, n.parent)?;
            index.put(Target::Shape(id), Pick::from(node));
            let class = Properties::text(source, &n.props.shape) == "class";
            for (row, field) in n.members.iter().enumerate() {
                let name = if class {
                    field.key.trim_start_matches(['+', '-', '#'])
                } else {
                    &field.key
                };
                index.put(
                    Target::Row(id, name),
                    Pick::Port(Port {
                        node,
                        row: Some(row),
                    }),
                );
            }
        }
        // A glob, substitution or imported edge may consume an equivalent
        // index. Leave those paths selectable through the source-backed view.
        if g.d2.omitted == 0 {
            for (i, link) in g.links.iter().enumerate() {
                let (a, b) = link.arrow.endpoints(link.from, link.to);
                let id = names.edge(a, b, link.arrow.token())?;
                index.put(Target::Link(&id), Pick::Link(i));
            }
        }
        Some(index)
    }
    pub(super) fn group(g: &Graph, key: &str) -> Option<Pick> {
        g.d2.native.0.get(key).copied().flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clip_diagrams::diagram::render_fixture;
    use clip_ui::vectors::svg::Geometry;
    use std::collections::HashSet;
    fn observed(source: &str) -> HashSet<Pick> {
        let g = parse(source).unwrap();
        let svg = render_fixture(Format::D2, source, None).unwrap().svg;
        let sheet = d2_source::artwork(&svg).unwrap();
        let geo = Geometry::with_traces(&sheet.tree, "d2-clip-", "d2-clip-edge_");
        let mut result = HashSet::new();
        for key in geo.groups.keys() {
            let pick = Native::group(&g, key).unwrap_or_else(|| panic!("unresolved {key}"));
            if let Pick::Link(edge) = pick {
                let path = &geo.traces[key];
                assert!(!path.strokes.is_empty());
                if g.links[edge].label == "Author" {
                    let bounds = geo.groups[key];
                    let [caption] = path.fills.as_slice() else {
                        panic!("Missing D2 caption")
                    };
                    assert!(bounds.width() > 2. * caption.width());
                    assert_eq!(path.distance(caption.center_top()), 0.);
                }
            }
            assert!(result.insert(pick));
        }
        result
    }
    #[test]
    fn every_authored_shape_and_connection_in_the_starters_is_pickable() {
        let projects = [
            (
                include_str!("../../../../../../../docs/examples/diagrams/portal.d2"),
                8,
            ),
            (
                include_str!("../../../../../../../docs/examples/diagrams/pipeline.d2"),
                7,
            ),
            (
                include_str!("../../../../../../../docs/examples/diagrams/tables.d2"),
                7,
            ),
        ];
        for (source, n) in projects {
            assert_eq!(observed(source).len(), n);
        }
    }
    #[test]
    fn every_palette_symbol_can_be_created_and_selected_in_the_native_drawing() {
        let mut tools = Tools::default();
        let mut source = String::new();
        for (i, &(name, shape)) in CHOICES.iter().enumerate() {
            tools.shape = shape;
            source.push_str(&tools.declare(&format!("n{i}"), name));
            source.push('\n');
        }
        let picks = observed(&source);
        for (i, entry) in CHOICES.iter().enumerate() {
            assert!(picks.contains(&Pick::from(i)), "{entry:?}");
        }
    }
    #[test]
    fn named_fields_are_resolved_after_class_rows_reorder_and_edges_collapse() {
        let source = r#"g: {
    "a.b": {shape: class; +run(): void; -id: int}
    sql: {shape: sql_table; one: int; two: text}
    "a.b" -> sql.one
    sql.two <- "a.b"
}"#;
        let picks = observed(source);
        assert_eq!(picks.len(), 9);
        assert!(picks.contains(&Pick::Link(1)));
        assert!(picks.contains(&Pick::Port(Port {
            node: 1,
            row: Some(1)
        })));
    }
}
