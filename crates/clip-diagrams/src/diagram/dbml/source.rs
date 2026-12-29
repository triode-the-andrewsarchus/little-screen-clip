//! Bounded DBML source inspection for the designer and DOT emitter. Indexing
//! never invokes the SVG engine. Row indices refer to the expanded table,
//! including inherited columns whose source spans lie in a partial.
use super::*;
pub use dbml_rs::ast::{IndexesColumnType, RefIdent, SchemaBlock, TableBlock, TableColumn};
use std::ops::Range;

/// Parse exactly the supplied UTF-8 slice so callers can retain its byte ranges.
/// The caller strips any BOM and adjusts offsets when editing the original.
pub fn parse(source: &str) -> Result<SchemaBlock<'_>, String> {
    if source.len() > 256 * 1024 {
        return Err("The DBML designer accepts up to 256 KiB.".into());
    }
    dbml_rs::parse_dbml(source).map_err(|e| format!("DBML: {e}"))
}

/// One pair of columns in an inline or standalone DBML reference.
pub struct Pair {
    pub from: (usize, usize),
    pub to: (usize, usize),
    pub span: Range<usize>,
    pub between: Range<usize>,
    pub inline: bool,
    pub composite: bool,
    pub relation: Relation,
    pub optional: (bool, bool),
}

/// Resolve aliases and composite keys identically in the viewer and designer.
pub fn references(ast: &SchemaBlock<'_>) -> Result<Vec<Pair>, String> {
    Tables::new(ast.tables()).pairs(ast)
}

struct Reference<'a> {
    span: Range<usize>,
    lhs_end: Option<usize>,
    rhs: &'a RefIdent,
    cardinality: &'a Relation,
    optional: (bool, bool),
}

impl Tables<'_> {
    pub(super) fn pairs(&self, ast: &SchemaBlock<'_>) -> Result<Vec<Pair>, String> {
        let mut pairs = Vec::new();
        for r in ast.refs() {
            let reference = Reference {
                span: r.span_range.clone(),
                lhs_end: Some(r.lhs.span_range.end),
                rhs: &r.rhs,
                cardinality: &r.rel,
                optional: (r.lhs_optional, r.rhs_optional),
            };
            self.pair(&mut pairs, self.endpoint(&r.lhs)?, reference)?;
        }
        for (a, table) in self.nodes.iter().enumerate() {
            for (ac, field) in table.cols.iter().enumerate() {
                let Some(settings) = &field.settings else {
                    continue;
                };
                for r in &settings.refs {
                    let reference = Reference {
                        span: r.span_range.clone(),
                        lhs_end: None,
                        rhs: &r.rhs,
                        cardinality: &r.rel,
                        optional: (r.lhs_optional, r.rhs_optional),
                    };
                    // The left side is the concrete declaring table, even
                    // when another table uses its name as an alias.
                    self.pair(&mut pairs, vec![(a, ac)], reference)?;
                }
            }
        }
        Ok(pairs)
    }
    fn pair(
        &self,
        pairs: &mut Vec<Pair>,
        left: Vec<(usize, usize)>,
        r: Reference<'_>,
    ) -> Result<(), String> {
        let right = self.endpoint(r.rhs)?;
        if left.len() != right.len() || left.is_empty() {
            return Err("DBML relationship has unequal or empty composite endpoints".into());
        }
        if pairs.len() + left.len() > 2048 {
            return Err("DBML exceeds the relationship budget".into());
        }
        let composite = left.len() > 1;
        for (from, to) in left.into_iter().zip(right) {
            pairs.push(Pair {
                from,
                to,
                span: r.span.clone(),
                between: r.lhs_end.unwrap_or(r.span.start)..r.rhs.span_range.start,
                inline: r.lhs_end.is_none(),
                composite,
                relation: r.cardinality.clone(),
                optional: r.optional,
            });
        }
        Ok(())
    }
}
