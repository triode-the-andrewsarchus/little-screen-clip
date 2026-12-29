//! An all-descendants edge style can iterate existing edges. Leave other
//! wildcard expressions and topology changes under the compiler's own limits.
use super::{super::d2_source, compatibility};
use d2_rs_core::{
    ast::{self, Scalar as _},
    ir,
};
use d2_rs_language::{compiler, format};
use std::{borrow::Cow, collections::BTreeSet, fmt::Write, ops::Range};

struct Selector<'a> {
    span: Range<usize>,
    arrows: &'a str,
    style: &'a str,
}

impl<'a> Selector<'a> {
    fn from_statement(source: &'a str, row: &d2_source::Statement) -> Option<Self> {
        let ([], [edge], Some(style)) = (row.path.as_slice(), row.edges.as_slice(), &row.selector)
        else {
            return None;
        };
        let ([left], [right]) = (edge.left.as_slice(), edge.right.as_slice()) else {
            return None;
        };
        let name = &source[style.clone()];
        if left.spelling != "**"
            || right.spelling != "**"
            || source[right.range.end..style.start].trim() != ")[*]."
            || (name != "style" && !name.starts_with("style."))
        {
            return None;
        }
        Some(Self {
            span: row.span.clone(),
            arrows: &source[edge.operator.clone()],
            style: &source[style.start..row.span.end],
        })
    }
}

pub(super) fn expand(source: Cow<'_, str>) -> Result<Cow<'_, str>, String> {
    if !source.contains("**") || !source.contains("[*]") {
        return Ok(source);
    }
    let Ok(doc) = d2_source::capture_preview(&source) else {
        return Ok(source);
    };
    // Expanding a root style would miss edges introduced by inherited boards.
    if doc.statements.iter().any(|row| {
        matches!(row.path.first(), Some(p) if matches!(p.spelling.as_str(), "layers" | "steps" | "scenarios"))
    }) {
        return Ok(source);
    }
    let selectors: Vec<_> = doc
        .statements
        .iter()
        .filter_map(|row| Selector::from_statement(&source, row))
        .collect();
    if selectors.is_empty() {
        return Ok(source);
    }
    let scratch = compatibility::apply(
        &source,
        selectors
            .iter()
            .map(|s| (s.span.clone(), String::new()))
            .collect(),
    )?;
    let links = compiled_links(&scratch, selectors.len())?;
    let mut edits = Vec::new();
    let mut total = 0usize;
    for selector in selectors {
        let mut text = String::new();
        for (_, id) in links.iter().filter(|(arrow, _)| *arrow == selector.arrows) {
            writeln!(text, "{id}.{}", selector.style).map_err(|e| e.to_string())?;
            if total + text.len() > d2_source::MAX_BYTES {
                return Err("D2 edge styles exceed the preview byte budget".into());
            }
        }
        total += text.len();
        edits.push((selector.span, text));
    }
    Ok(Cow::Owned(
        compatibility::apply(&source, edits)?.into_owned(),
    ))
}

fn compiled_links(source: &str, count: usize) -> Result<BTreeSet<(&'static str, String)>, String> {
    let parsed = d2_rs_language::parse("", source.as_bytes(), None);
    if let Some(error) = parsed.error {
        return Err(error.to_string());
    }
    let (compiled, root) =
        compiler::compile_ir(ast::Shared::new(parsed.map)).map_err(|error| error.to_string())?;
    let edges = compiler::graph_edge_origins(&compiled, root);
    if edges.len().saturating_mul(count) > 4096 {
        return Err("D2 edge styling exceeds the preview limit for matched links".into());
    }
    edges
        .into_iter()
        .map(|(id, _)| {
            let ir::Node::Edge(edge) = compiled.arena.node(id) else {
                return Err("Invalid D2 edge identity".into());
            };
            let index = edge.id.as_ref().ok_or("Missing D2 edge identity")?.read();
            let arrows = match (index.src_arrow, index.dst_arrow) {
                (true, true) => "<->",
                (true, false) => "<-",
                (false, true) => "->",
                (false, false) => "--",
            };
            Ok((arrows, qualified_edge(&compiled.arena, id)?))
        })
        .collect()
}

fn qualified_edge(arena: &ir::Arena, edge: ir::NodeId) -> Result<String, String> {
    let path = d2_rs_language::ir::board_ida(arena, edge).ok_or("Missing D2 edge scope")?;
    let mut result = String::new();
    let (Some(ast::Child::Unquoted(id)), parents) =
        path.split_last().ok_or("Missing D2 edge name")?
    else {
        return Err("Invalid D2 edge selector".into());
    };
    for parent in parents {
        let bytes = format::format(parent.as_ref().ok_or("Missing D2 edge scope")?);
        result.push_str(std::str::from_utf8(&bytes).map_err(|e| e.to_string())?);
        result.push('.');
    }
    // The compiler formats a qualified edge as (src -> dst)[n]. A numeric
    // reference must follow the declaration, but Add after can append links
    // below this rule. Keep the index wildcard on each distinct pair so D2
    // applies the rule in source order, including subsequent overrides.
    let id = id.read();
    let bytes = id.scalar_bytes();
    let (pair, _) = std::str::from_utf8(&bytes)
        .map_err(|e| e.to_string())?
        .rsplit_once(")[")
        .ok_or("Missing D2 edge index")?;
    result.push_str(pair);
    result.push_str(")[*]");
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_only_styles_of_existing_links_in_their_correct_scopes() {
        let source = concat!(
            "parent: {a -> b; a -> b; a <-> b; unused}\n",
            "parent.a -> elsewhere\n",
            "(** -> **)[*].style.stroke: blue\n",
            "(** <-> **)[*].style.stroke: red\n",
        );
        let drawing = expand(Cow::Borrowed(source)).unwrap();
        for rule in [
            "parent.(a -> b)[*].style.stroke: blue",
            "parent.(a <-> b)[*].style.stroke: red",
            "(parent.a -> elsewhere)[*].style.stroke: blue",
        ] {
            assert!(drawing.contains(rule), "{rule}\n{drawing}");
        }
        assert_eq!(drawing.matches(".style.stroke").count(), 3);
        assert!(super::super::render(source).is_ok());
    }

    #[test]
    fn later_links_inherit_the_style_and_keep_their_own_overrides() {
        let source = concat!(
            "A -> B\n",
            "(** -> **)[*].style.stroke: red\n",
            "A -> B\n",
            "A -> C: {style.stroke: blue}\n",
        );
        let expected = concat!(
            "A -> B: {style.stroke: red}\n",
            "A -> B: {style.stroke: red}\n",
            "A -> C: {style.stroke: blue}\n",
        );
        let actual = super::super::render(source).unwrap();
        let expected = super::super::render(expected).unwrap();
        assert!(actual.png == expected.png);
    }
}
