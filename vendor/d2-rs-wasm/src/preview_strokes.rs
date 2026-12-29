//! Fractional connection strokes in native previews. The D2 compiler and
//! layout contract still validate whole-pixel widths; the paint adapter can
//! recover the resolved fractional values after that layout completes.
use d2_rs_core::{EdgeId, Graph, ast, ir};
use d2_rs_language::compiler::{self, Compiler};
use std::collections::{BTreeMap, HashMap, HashSet};

pub(crate) struct ResolvedStrokes {
    widths: BTreeMap<EdgeId, f64>,
    rounded_other_attributes: bool,
}

impl ResolvedStrokes {
    pub(crate) fn prepare(
        compiler: &mut Compiler,
        document: ir::NodeId,
        board: ir::NodeId,
    ) -> Self {
        let mut widths = stroke_scalars(&compiler.arena, board);
        let mut matched = HashSet::new();
        let mut edges = BTreeMap::new();
        let key = style_path();
        if !widths.is_empty() {
            for (position, (id, _)) in compiler::graph_edge_origins(compiler, board)
                .into_iter()
                .enumerate()
            {
                if let Some(scalar) = width_scalar(&compiler.arena, compiler.arena.map(id), &key)
                    && let Some(&width) = widths.get(&scalar)
                {
                    matched.insert(scalar);
                    edges.insert(EdgeId(position as u32), width);
                }
            }
        }
        let rounded_other_attributes = matched.len() != widths.len();
        if document != board {
            // Selecting an inherited board still validates the document root.
            widths.extend(stroke_scalars(&compiler.arena, document));
        }
        for (&id, &width) in &widths {
            if let ir::Node::Scalar(scalar) = compiler.arena.node_mut(id) {
                let integer = width.round().max(1.0) as i64;
                let number = ast::Number {
                    raw: integer.to_string(),
                    value: Some(ast::Shared::new(ast::BigRational::from_integer(
                        integer.into(),
                    ))),
                    ..Default::default()
                };
                scalar.value = ast::ScalarBox {
                    number: Some(ast::Shared::new(number)),
                    ..Default::default()
                };
            }
        }
        Self {
            widths: edges,
            rounded_other_attributes,
        }
    }

    pub(crate) fn restore(self, graph: &mut Graph, report: &mut d2_rs_core::LayoutReport) {
        for (id, width) in self.widths {
            let mut style = graph.edge_style(id);
            let rounded = width.round().max(1.0).to_string();
            if style.stroke_width.as_deref() == Some(rounded.as_str()) {
                style.stroke_width = Some(width.to_string());
                graph.set_edge_style(id, style);
            }
        }
        if self.rounded_other_attributes {
            report
                .warnings
                .push("Fractional strokes away from connection shafts use whole pixels.".into());
        }
    }
}

fn style_path() -> [ast::StringBox; 2] {
    ["style", "stroke-width"].map(|key| ast::raw_string_box(key, true))
}

fn width_scalar(
    arena: &ir::Arena,
    map: Option<ir::NodeId>,
    key: &[ast::StringBox],
) -> Option<ir::NodeId> {
    let field = arena.get_field(map?, key)?;
    let ir::Node::Field(value) = arena.node(field) else {
        return None;
    };
    if value.name.unquoted_string.is_none() {
        return None;
    }
    arena.primary(field)
}

fn stroke_scalars(arena: &ir::Arena, root: ir::NodeId) -> HashMap<ir::NodeId, f64> {
    let mut todo = vec![root];
    let mut visited = HashSet::new();
    let mut result = HashMap::new();
    let key = style_path();
    while let Some(map) = todo.pop() {
        if !visited.insert(map) {
            continue;
        }
        if let Some(id) = width_scalar(arena, Some(map), &key)
            && let ir::Node::Scalar(scalar) = arena.node(id)
            && let Ok(width) = scalar.value.scalar_string().parse::<f64>()
            && (0.0..=15.0).contains(&width)
            && width.fract() != 0.0
        {
            result.insert(id, width);
        }
        if let ir::Node::Map(map) = arena.node(map) {
            todo.extend(
                map.fields
                    .iter()
                    .flatten()
                    .chain(map.edges.iter().flatten())
                    .filter_map(|&id| arena.map(id)),
            );
        }
    }
    result
}
