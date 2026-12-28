//! A bounded, read-only projection of D2's own parser. Never expand
//! substitutions, resolve an import, lay out nodes or format the document.
//! Ranges refer to the original UTF-8 input, including quote delimiters.
mod artwork;
#[cfg(test)]
mod artwork_tests;
pub use artwork::{Names, Target, artwork};

use d2_rs_core::ast::{self, Node as _, keywords};
use std::ops::Range;

#[derive(Debug)]
pub struct Part {
    /// The authored identifier, including its quote delimiters.
    pub range: Range<usize>,
    pub spelling: String,
    pub name: String,
    pub reserved: bool,
}

#[derive(Debug)]
pub struct Value {
    pub text: String,
    pub range: Range<usize>,
    pub literal: bool,
}

#[derive(Debug)]
pub struct Edge {
    pub left: Vec<Part>,
    pub right: Vec<Part>,
    pub operator: Range<usize>,
}

#[derive(Debug)]
pub struct Statement {
    pub span: Range<usize>,
    pub path: Vec<Part>,
    pub edges: Vec<Edge>,
    pub value: Option<Value>,
    pub children: Vec<Statement>,
    /// Use an explicit label here when a statement has none.
    pub label_at: usize,
    /// Includes the braces, even for an empty block.
    pub block: Option<Range<usize>>,
}

/// Native renderer margin in artwork units when no pad option was set.
pub const DEFAULT_PAD: f64 = 100.;
pub const MAX_BYTES: usize = 256 * 1024;

pub struct Document {
    /// A canvas may fit to the native contents without the empty border.
    /// Use the full page if configuration could have customized this value.
    pub default_margin: bool,
    pub statements: Vec<Statement>,
    pub omitted: usize,
}

/// A bare identifier with this spelling is interpreted as a property.
pub fn reserved(value: &str) -> bool {
    keywords::is_reserved_keyword(&value.to_ascii_lowercase())
}

pub fn capture(source: &str) -> Result<Document, String> {
    if source.len() > MAX_BYTES {
        return Err("The D2 canvas supports up to 256 KiB.".into());
    }
    let parsed = d2_rs_language::parse("", source.as_bytes(), None);
    if let Some(error) = parsed.error {
        return Err(error.to_string());
    }
    let mut reader = Reader {
        source,
        count: 0,
        custom_margin: false,
        omitted: 0,
    };
    let statements = reader.map(&parsed.map, 0)?;
    Ok(Document {
        statements,
        default_margin: reader.omitted == 0 && !reader.custom_margin,
        omitted: reader.omitted,
    })
}

struct Reader<'a> {
    source: &'a str,
    count: usize,
    custom_margin: bool,
    omitted: usize,
}

impl Reader<'_> {
    fn span(&self, r: &ast::Range) -> Result<Range<usize>, String> {
        let range = r.start.byte as usize..r.end.byte as usize;
        self.source
            .get(range.clone())
            .ok_or("Invalid D2 source range.")?;
        Ok(range)
    }

    fn path(&self, p: &ast::KeyPath) -> Result<Vec<Part>, String> {
        let mut result = Vec::new();
        for slot in p.path.iter().flat_map(|path| path.iter()) {
            let slot = slot.read();
            let text = slot.as_ref().ok_or("Incomplete D2 key.")?.read();
            let node = text.unbox().ok_or("Missing D2 name.")?;
            let r = self.span(&node.range())?;
            let name = text.scalar_string();
            let spelling = self.source[r.clone()].to_string();
            let reserved = text.unquoted_string.is_some() && reserved(&name);
            result.push(Part {
                range: r,
                name,
                spelling,
                reserved,
            });
        }
        Ok(result)
    }

    fn edge(&self, e: &ast::Edge) -> Result<Edge, String> {
        let left = e.src.as_ref().ok_or("Missing source.")?.read();
        let right = e.dst.as_ref().ok_or("Missing destination.")?.read();
        let span = self.span(&left.range)?.end..self.span(&right.range)?.start;
        let gap = self
            .source
            .get(span.clone())
            .ok_or("Invalid D2 operator location.")?;
        let start = span.end - gap.trim_start().len();
        let operator = start..start + gap.trim().len();
        Ok(Edge {
            left: self.path(&left)?,
            right: self.path(&right)?,
            operator,
        })
    }

    fn value(&self, k: &ast::Key) -> Result<Option<Value>, String> {
        let scalar = if k.primary.unbox().is_some() {
            k.primary.clone()
        } else {
            k.value.scalar_box()
        };
        let Some(node) = scalar.unbox() else {
            return Ok(None);
        };
        let range = self.span(&node.range())?;
        let raw = &self.source[range.clone()];
        let literal =
            scalar.block_string.is_none() && !raw.contains('\n') && node.children().is_empty();
        let text = if literal {
            scalar.scalar_string()
        } else {
            raw.into()
        };
        Ok(Some(Value {
            range,
            text,
            literal,
        }))
    }

    fn map(&mut self, map: &ast::Map, depth: usize) -> Result<Vec<Statement>, String> {
        if depth > 32 {
            return Err("Use Source for D2 maps deeper than 32 scopes.".into());
        }
        let mut out = Vec::new();
        for node in map.nodes.iter().flat_map(|list| list.iter()) {
            let node = node.read();
            let Some(key) = &node.map_key else {
                self.omitted += usize::from(node.import.is_some() || node.substitution.is_some());
                continue;
            };
            let key = key.read();
            if key.has_glob() || key.edge_index.is_some() || key.value.import.is_some() {
                self.omitted += 1;
                continue;
            }
            self.count += 1;
            if self.count > 4096 {
                return Err("The D2 canvas supports up to 4096 definitions and properties.".into());
            }
            out.push(self.statement(&key, depth)?);
        }
        Ok(out)
    }

    fn edges(&self, k: &ast::Key, label_at: &mut usize) -> Result<Vec<Edge>, String> {
        let mut edges = Vec::new();
        for slot in k.edges.iter().flat_map(|list| list.iter()) {
            let slot = slot.read();
            let edge = slot.as_ref().ok_or("Missing D2 link.")?.read();
            *label_at = self.span(&edge.range)?.end;
            edges.push(self.edge(&edge)?);
        }
        Ok(edges)
    }

    fn statement(&mut self, k: &ast::Key, depth: usize) -> Result<Statement, String> {
        let span = self.span(&k.range)?;
        let mut path = Vec::new();
        let mut label_at = span.end;
        if let Some(key) = &k.key {
            let key = key.read();
            path = self.path(&key)?;
            self.custom_margin |= path.iter().any(|p| p.name.eq_ignore_ascii_case("pad"));
            label_at = self.span(&key.range)?.end;
        }
        let edges = self.edges(k, &mut label_at)?;
        let mut children = Vec::new();
        let mut block = None;
        if let Some(map) = &k.value.map {
            let map = map.read();
            block = Some(self.span(&map.range)?);
            children = self.map(&map, depth + 1)?;
        }
        Ok(Statement {
            span,
            path,
            edges,
            value: self.value(k)?,
            children,
            label_at,
            block,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_d2_positions_include_quotes_and_original_newlines() {
        let s = "project: Héllo {\r\n  \"a.b\" -> x <-> _.y: \"On click\" { style.stroke-dash: 3 }\r\n}\r\n";
        let doc = capture(s).unwrap();
        let node = &doc.statements[0];
        assert_eq!(node.value.as_ref().unwrap().text, "Héllo");
        let link = &node.children[0];
        assert_eq!(link.edges.len(), 2);
        assert_eq!(link.edges[0].left[0].name, "a.b");
        assert_eq!(&s[link.edges[0].operator.clone()], "->");
        assert_eq!(&s[link.edges[1].operator.clone()], "<->");
        assert_eq!(
            &s[link.value.as_ref().unwrap().range.clone()],
            "\"On click\""
        );
        assert_eq!(&s[link.block.clone().unwrap()], "{ style.stroke-dash: 3 }");
        assert_eq!(&s[link.label_at..link.label_at + 1], ":");
    }
}
