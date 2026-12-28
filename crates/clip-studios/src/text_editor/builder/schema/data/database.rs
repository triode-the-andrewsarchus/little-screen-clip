//! Resolve aliases, partials, inline references and standalone foreign keys
//! with the same AST and ordered column pairs as the native DBML renderer.
use super::*;
use clip_diagrams::diagram::dbml_source::{
    self, IndexesColumnType, RefIdent, SchemaBlock, TableBlock, TableColumn,
};

struct Source<'a> {
    text: &'a str,
    bom: usize,
}

pub(in super::super) fn database(s: &str) -> Result<Document, String> {
    let body = s.trim_start_matches('\u{feff}');
    let source = Source {
        text: s,
        bom: s.len() - body.len(),
    };
    let ast = dbml_source::parse(body)?;
    let mut doc = Document {
        end: s.len(),
        ..Default::default()
    };
    let mut groups = source.group_entries(&ast);
    let mut bindings = BTreeMap::new();
    for r in ast.refs() {
        bindings.insert(r.span_range.start, [Some(&r.lhs), Some(&r.rhs)]);
    }
    for table in ast.tables() {
        let mut card = source.table(table)?;
        for r in table
            .cols
            .iter()
            .filter_map(|c| c.settings.as_ref())
            .flat_map(|v| &v.refs)
        {
            bindings.insert(r.span_range.start, [None, Some(&r.rhs)]);
        }
        if !card.references.is_empty() {
            let schema = table.ident.schema.as_ref().map(|id| id.to_string.as_str());
            if let Some(uses) = groups.remove(&(schema, table.ident.name.to_string.as_str())) {
                card.references.extend(uses);
            }
        }
        doc.groups.push(card);
        doc.check_limits()?;
    }
    for pair in dbml_source::references(&ast)? {
        let ends = *bindings
            .get(&pair.span.start)
            .ok_or("Missing DBML reference spans.")?;
        let link = source.reference(&mut doc, pair, ends)?;
        doc.links.push(link);
        doc.check_limits()?;
    }
    Ok(doc)
}

type GroupEntries<'a> = BTreeMap<(Option<&'a str>, &'a str), Vec<Range<usize>>>;

impl Source<'_> {
    fn group_entries<'a>(&self, ast: &'a SchemaBlock<'_>) -> GroupEntries<'a> {
        let mut entries = GroupEntries::new();
        for part in ast.table_groups().iter().flat_map(|g| &g.items) {
            let key = (
                part.schema.as_ref().map(|id| id.to_string.as_str()),
                part.ident_alias.to_string.as_str(),
            );
            entries
                .entry(key)
                .or_default()
                .push(self.span(&part.ident_alias.span_range));
        }
        entries
    }

    fn span(&self, r: &Range<usize>) -> Range<usize> {
        r.start + self.bom..r.end + self.bom
    }

    fn table(&self, table: &TableBlock) -> Result<Group, String> {
        let s = self.text;
        let header = trimmed(s, self.span(&table.ident.span_range));
        let mut group = Group::new(&s[header.clone()], header);
        if let Some(alias) = &table.ident.alias {
            group.key = alias.raw.clone();
        }
        let block = self.span(&table.span_range);
        let close = block
            .end
            .checked_sub(1)
            .filter(|&i| s.as_bytes()[i] == b'}')
            .ok_or("Missing table boundary.")?;
        let positional = table.records.iter().any(|r| r.columns.is_empty());
        if !positional {
            group.insertion = Insertion::Block(slot(s, close));
        }
        if table.records.is_empty() {
            group
                .references
                .push(self.span(&table.ident.name.span_range));
            if table.ident.alias.is_none() && table.indexes.is_none() {
                group.declaration = owned_line(s, &block);
            }
        }
        for column in &table.cols {
            let inherited = !block.contains(&self.span(&column.span_range).start);
            group.fields.push(self.field(column, table, inherited));
        }
        group.description = if positional {
            "Sample records · fixed columns".into()
        } else {
            let alias = table
                .ident
                .alias
                .as_ref()
                .map_or(String::new(), |a| format!("{} · ", a.raw));
            format!("{alias}{}", units(group.fields.len(), "column"))
        };
        Ok(group)
    }

    fn field(&self, column: &TableColumn, table: &TableBlock, inherited: bool) -> Member {
        let source = trimmed(self.text, self.span(&column.span_range));
        let locked = inherited || !table.records.is_empty();
        let mut member = Member {
            name: column.name.raw.clone(),
            kind: column.r#type.raw.clone(),
            typed: (!locked).then(|| self.span(&column.r#type.span_range)),
            identifier: (!locked).then(|| self.span(&column.name.span_range)),
            inherited,
            source,
            ..Default::default()
        };
        let mut flags = Flags::default();
        let settings = self.column_settings(column, &mut flags);
        if !locked {
            member.options = Options::Db(Box::new(settings));
        }
        if let Some(indexes) = &table.indexes {
            for index in indexes.defs.iter().flat_map(|d| &d.cols) {
                match index {
                    IndexesColumnType::Expr(_) => member.identifier = None,
                    IndexesColumnType::String(name) if name.to_string == column.name.to_string => {
                        member.references.push(self.span(&name.span_range));
                    }
                    _ => (),
                }
            }
        } else if !locked && !self.has_comment(&member.source) {
            member.remove = owned_line(self.text, &member.source);
        }
        member.flags = flags;
        member.badges = flags.badges();
        member
    }

    fn has_comment(&self, span: &Range<usize>) -> bool {
        let text = &self.text[span.clone()];
        text.contains("/*") || text.contains("//")
    }

    fn column_settings(&self, column: &TableColumn, flags: &mut Flags) -> columns::Column {
        use columns::{Column, DefaultKind, Entry};
        let Some(settings) = &column.settings else {
            return Column::default();
        };
        flags.primary = settings.is_pk;
        flags.foreign = !settings.refs.is_empty();
        flags.unique = settings.is_unique;
        flags.increment = settings.is_incremental;
        let mut info = Column {
            bracket: Some(self.span(&settings.span_range)),
            ..Column::default()
        };
        for a in &settings.attributes {
            let key = a.key.raw.to_ascii_lowercase();
            flags.read(&key);
            if let Some(value) = &a.value {
                if key == "default" {
                    info.values.kind = match value.raw.as_bytes().first() {
                        Some(b'\'') => DefaultKind::Text,
                        Some(b'`') => DefaultKind::Expression,
                        _ => DefaultKind::Value,
                    };
                    info.values.value = value.value.to_string();
                } else if key == "note" {
                    info.values.note = value.value.to_string();
                }
            }
            info.entries.push(Entry {
                span: self.span(&a.span_range),
                key,
                value: a.value.as_ref().map(|v| self.span(&v.span_range)),
            });
        }
        info.entries.extend(settings.refs.iter().map(|r| Entry {
            span: self.span(&r.span_range),
            key: "ref".into(),
            value: None,
        }));
        info.entries.sort_by_key(|r| r.span.start);
        info
    }
    fn bind(&self, g: &mut Group, i: usize, endpoint: &RefIdent) {
        if let Some(original) = g.references.first()
            && self.text[edits::inner(self.text, original.clone())] == endpoint.table.to_string
        {
            g.references.push(self.span(&endpoint.table.span_range));
        }
        let field = &mut g.fields[i];
        if let Some(id) = endpoint
            .compositions
            .iter()
            .find(|v| v.raw == field.name || v.to_string == field.name.trim_matches('"'))
        {
            field.references.push(self.span(&id.span_range));
        } else {
            field.identifier = None;
        }
    }

    fn reference(
        &self,
        doc: &mut Document,
        pair: dbml_source::Pair,
        ends: [Option<&RefIdent>; 2],
    ) -> Result<Link, String> {
        let s = self.text;
        let span = self.span(&pair.span);
        let mut between = self.span(&pair.between);
        if pair.inline {
            between.start += s[between.clone()]
                .find(':')
                .ok_or("Missing inline reference.")?
                + 1;
        }
        let (a, i) = pair.from;
        let (b, j) = pair.to;
        let mut link = Link::new(row(a, i), row(b, j), s, span.clone(), trimmed(s, between));
        let editable = !pair.composite
            && !self.has_comment(&span)
            && !(pair.inline && doc.groups[a].fields[i].inherited);
        for (side, (group, field)) in [pair.from, pair.to].into_iter().enumerate() {
            if let Some(endpoint) = ends[side] {
                self.bind(&mut doc.groups[group], field, endpoint);
                if editable {
                    link.targets[side] = Some(self.span(&endpoint.span_range));
                }
            }
        }
        let foreign = match link.style.trim_matches('?') {
            ">" => Some((a, i)),
            "<" => Some((b, j)),
            _ => None,
        };
        if let Some((group, field)) = foreign {
            let f = &mut doc.groups[group].fields[field];
            f.flags.foreign = true;
            f.badges = f.flags.badges();
        }
        if !editable {
            link.token = None;
        } else if pair.inline {
            link.remove = inline_removal(s, &span);
        } else {
            link.remove = ref_removal(s, &span);
        }
        if pair.composite {
            link.label = "Composite".into();
        }
        Ok(link)
    }
}
fn inline_removal(s: &str, range: &Range<usize>) -> Option<Range<usize>> {
    let before = s[..range.start].trim_end();
    let after = s[range.end..].trim_start();
    if after.starts_with(',') {
        return Some(range.start..s.len() - after.len() + 1);
    }
    if before.ends_with(',') {
        return Some(before.len() - 1..range.end);
    }
    if before.ends_with('[') && after.starts_with(']') {
        return Some(before.len() - 1..s.len() - after.len() + 1);
    }
    None
}
fn ref_removal(s: &str, range: &Range<usize>) -> Option<Range<usize>> {
    let statement = line(s, range);
    let head = s[statement.start..range.start].trim();
    (head.eq_ignore_ascii_case("ref:") && s[range.end..statement.end].trim().is_empty())
        .then_some(statement)
}
