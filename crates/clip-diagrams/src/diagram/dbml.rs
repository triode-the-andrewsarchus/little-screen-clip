//! Native DBML parsing and field-port layout without database or SQL execution.
use super::graphviz::{foreground, label, rgb};
use dbml_rs::ast::*;
pub mod source;
use std::{collections::HashMap, fmt::Write};

struct Tables<'a> {
    nodes: Vec<&'a TableBlock>,
    names: HashMap<(String, String), Option<usize>>,
    aliases: HashMap<String, usize>,
}
impl<'a> Tables<'a> {
    fn new(nodes: Vec<&'a TableBlock>) -> Self {
        let mut names = HashMap::new();
        let mut aliases = HashMap::new();
        for (index, table) in nodes.iter().enumerate() {
            names
                .entry((
                    schema(&table.ident.schema).into(),
                    table.ident.name.to_string.clone(),
                ))
                .and_modify(|match_index| *match_index = None)
                .or_insert(Some(index));
            if let Some(alias) = &table.ident.alias {
                aliases.insert(alias.to_string.clone(), index);
            }
        }
        Self {
            nodes,
            names,
            aliases,
        }
    }
    fn endpoint(&self, endpoint: &RefIdent) -> Result<Vec<(usize, usize)>, String> {
        let name = &endpoint.table.to_string;
        let table = self
            .names
            .get(&(schema(&endpoint.schema).into(), name.clone()));
        let context_alias = endpoint
            .schema
            .is_none()
            .then(|| self.aliases.get(name))
            .flatten();
        let index = match (context_alias, table) {
            (Some(index), _) | (_, Some(Some(index))) => *index,
            (_, Some(None)) => return Err(format!("Ambiguous DBML table: {name}")),
            _ => return Err(format!("Unknown DBML table: {name}")),
        };
        endpoint
            .compositions
            .iter()
            .map(|column| {
                self.nodes[index]
                    .cols
                    .iter()
                    .position(|c| c.name.to_string == column.to_string)
                    .map(|column| (index, column))
                    .ok_or_else(|| format!("Unknown DBML column: {name}.{}", column.to_string))
            })
            .collect()
    }
}
fn schema(schema: &Option<Ident>) -> &str {
    schema
        .as_ref()
        .map_or(dbml_rs::DEFAULT_SCHEMA, |s| &s.to_string)
}

pub(super) fn svg(source: &str) -> Result<(String, Vec<String>), String> {
    let source = source.trim_start_matches('\u{feff}');
    let (ast, diagnostics) =
        dbml_rs::parse_dbml_preview(source).map_err(|e| format!("DBML: {e}"))?;
    let tables = Tables::new(ast.tables());
    let enums = ast.enums();
    let notes = ast
        .blocks
        .iter()
        .filter(|b| matches!(b, TopLevelBlock::Note(_)))
        .count();
    if tables.nodes.is_empty() && enums.is_empty() && notes == 0 {
        return Err("DBML preview requires a table, enum or note".into());
    }
    if tables.nodes.len() + enums.len() + notes > 128
        || tables.nodes.iter().map(|t| t.cols.len()).sum::<usize>()
            + enums.iter().map(|e| e.values.len()).sum::<usize>()
            > 2048
    {
        return Err("DBML exceeds the table or field budget".into());
    }
    let dot = dot(&ast, &tables)?;
    let (svg, layout_warnings) = super::graphviz::svg(&dot)?;
    let mut warnings: Vec<_> = diagnostics
        .into_iter()
        .map(|error| format!("DBML preview validation: {error}"))
        .collect();
    warnings.extend(layout_warnings);
    if ast
        .blocks
        .iter()
        .any(|b| matches!(b, TopLevelBlock::Project(_) | TopLevelBlock::TableGroup(_)))
    {
        warnings.push("Project metadata and table groups remain available in source. The preview displays tables, enums, notes and column relationships.".into());
    }
    if tables
        .nodes
        .iter()
        .flat_map(|t| t.settings.iter())
        .flat_map(|s| &s.attributes)
        .any(|attr| color_attribute(attr, "headercolor").is_none())
        || ast
            .refs()
            .iter()
            .filter_map(|r| r.settings.as_ref())
            .flat_map(|s| &s.attributes)
            .any(|attr| {
                !["delete", "update", "note"].contains(&attr.key.to_string.as_str())
                    && color_attribute(attr, "color").is_none()
            })
    {
        warnings.push("Some DBML presentation settings are available in source only.".into());
    }
    if tables.nodes.iter().any(|table| !table.records.is_empty()) {
        warnings.push("Sample records are never executed. The editor checks row length, required values, numbers and booleans. Dates and custom SQL types stay as written without database validation.".into());
    }
    Ok((svg, warnings))
}

fn dot(ast: &SchemaBlock<'_>, tables: &Tables<'_>) -> Result<String, String> {
    let enums = ast.enums();
    let mut dot = String::from(
        "digraph DBML { graph [rankdir=LR, bgcolor=\"white\", size=\"112,112\", nodesep=0.4, ranksep=0.8]; node [shape=plain, fontname=\"Helvetica\"]; edge [color=\"#506879\", arrowsize=0.7, fontname=\"Helvetica\", fontsize=10];\n",
    );
    let repeated_declarations = tables.names.values().any(Option::is_none);
    if repeated_declarations {
        dot.push_str("graph [rankdir=TB, pack=20, packmode=\"array_u\"];\n");
    } else if tables.nodes.len() + enums.len() > 12 {
        dot.push_str("graph [pack=20, packmode=\"graph\"];\n");
    }
    for (index, table) in tables.nodes.iter().enumerate() {
        let duplicate = tables.names.get(&(
            schema(&table.ident.schema).to_owned(),
            table.ident.name.to_string.clone(),
        )) == Some(&None);
        let source_line = duplicate.then(|| {
            ast.input[..table.span_range.start]
                .bytes()
                .filter(|&byte| byte == b'\n')
                .count()
                + 1
        });
        render_table(&mut dot, index, table, repeated_declarations, source_line);
    }
    for (index, enumeration) in enums.into_iter().enumerate() {
        render_enum(&mut dot, index, enumeration);
    }
    for (index, block) in ast.blocks.iter().enumerate() {
        if let TopLevelBlock::Note(sticky) = block {
            write!(dot, "n{index} [id=\"dbml-note-{index}\" label=<").unwrap();
            let title = sticky.name.as_ref().map_or("", |name| &name.to_string);
            header(&mut dot, title, "NOTE", Some([0xfd, 0xe6, 0x9a]), 3);
            note(&mut dot, &sticky.value.value.to_string());
            dot.push_str("</TABLE>>];\n");
        }
    }
    let references: HashMap<_, _> = ast
        .refs()
        .into_iter()
        .map(|r| (r.span_range.start, r))
        .collect();
    for (i, pair) in tables.pairs(ast)?.iter().enumerate() {
        link(
            &mut dot,
            pair,
            i + 1,
            references.get(&pair.span.start).copied(),
        )?;
    }
    dot.push_str("}\n");
    if dot.len() > 1024 * 1024 {
        return Err("DBML generated diagram exceeds the byte budget".into());
    }
    Ok(dot)
}

fn render_enum(dot: &mut String, index: usize, enumeration: &EnumBlock) {
    write!(dot, "e{index} [id=\"dbml-enum-{index}\" label=<").unwrap();
    let columns = enumeration.values.len().div_ceil(24).clamp(1, 8);
    header(
        dot,
        &format!(
            "{}.{}",
            schema(&enumeration.ident.schema),
            enumeration.ident.name.to_string
        ),
        "ENUM",
        None,
        columns,
    );
    for row in enumeration.values.chunks(columns) {
        dot.push_str("<TR>");
        for value in row {
            write!(
                dot,
                "<TD ALIGN=\"LEFT\">{}</TD>",
                label(&value.value.to_string)
            )
            .unwrap();
        }
        for _ in row.len()..columns {
            dot.push_str("<TD></TD>");
        }
        dot.push_str("</TR>");
    }
    dot.push_str("</TABLE>>];\n");
}
fn color_attribute(attribute: &Attribute, name: &str) -> Option<[u8; 3]> {
    if !attribute.key.to_string.eq_ignore_ascii_case(name) {
        return None;
    }
    let Value::HexColor(hex) = &attribute.value.as_ref()?.value else {
        return None;
    };
    let (r, g, b, _) = little_clip_core::color::parse_hex_color_rgba_strict(hex)?;
    Some([r, g, b])
}

fn render_table(
    dot: &mut String,
    index: usize,
    table: &TableBlock,
    repeated_declarations: bool,
    source_line: Option<usize>,
) {
    write!(dot, "t{index} [id=\"dbml-table-{index}\"").unwrap();
    if repeated_declarations {
        write!(dot, " sortv={index}").unwrap();
    }
    dot.push_str(" label=<");
    let kind = source_line.map(|line| format!("TABLE, Line {line}"));
    header(
        dot,
        &format!(
            "{}.{}",
            schema(&table.ident.schema),
            table.ident.name.to_string
        ),
        kind.as_deref().unwrap_or("TABLE"),
        table.settings.as_ref().and_then(|s| {
            s.attributes
                .iter()
                .find_map(|attr| color_attribute(attr, "headercolor"))
        }),
        3,
    );
    for (column, field) in table.cols.iter().enumerate() {
        render_column(dot, column, field);
    }
    if let Some(indexes) = &table.indexes {
        render_indexes(dot, table, &indexes.defs);
    }
    for check in &table.checks {
        let name = check
            .attributes
            .iter()
            .find(|attr| attr.key.to_string.eq_ignore_ascii_case("name"))
            .and_then(|attr| attr.value.as_ref());
        match name {
            Some(name) => note(
                dot,
                &format!("CHECK {}: {}", name.value.to_string(), check.expression.raw),
            ),
            None => note(dot, &format!("CHECK: {}", check.expression.raw)),
        }
    }
    if let Some(text) = &table.note {
        note(dot, &text.value.value.to_string());
    }
    render_records(dot, table);
    dot.push_str("</TABLE>>];\n");
}
fn render_column(dot: &mut String, column: usize, field: &TableColumn) {
    let settings = field.settings.as_ref();
    let flags = [
        (settings.is_some_and(|s| s.is_pk), "PK"),
        (settings.is_some_and(|s| s.is_unique), "UQ"),
        (
            settings.is_some_and(|s| s.nullable == Some(Nullable::NotNull)),
            "NN",
        ),
        (settings.is_some_and(|s| s.is_incremental), "AUTO"),
    ]
    .into_iter()
    .filter_map(|(yes, flag)| yes.then_some(flag))
    .collect::<Vec<_>>()
    .join(" ");
    write!(dot, "<TR><TD PORT=\"c{column}\" ALIGN=\"LEFT\">{}</TD><TD ALIGN=\"LEFT\">{}</TD><TD PORT=\"r{column}\" ALIGN=\"LEFT\">{}</TD></TR>", label(&field.name.to_string), label(&field.r#type.raw), label(&flags)).unwrap();
    if let Some(default) = settings.and_then(|s| s.default.as_ref()) {
        note(dot, &format!("default: {}", default.to_string()));
    }
    if let Some(text) = settings.and_then(|s| s.note.as_ref()) {
        note(dot, text);
    }
    for attr in settings
        .into_iter()
        .flat_map(|settings| &settings.attributes)
    {
        if attr.key.to_string.eq_ignore_ascii_case("check")
            && let Some(value) = &attr.value
        {
            note(dot, &format!("CHECK: {}", value.raw));
        }
    }
}

fn render_indexes(dot: &mut String, table: &TableBlock, indexes: &[IndexesDef]) {
    for index in indexes {
        let prefix = if index.settings.as_ref().is_some_and(|s| s.is_pk) {
            "PK"
        } else if index.settings.as_ref().is_some_and(|s| s.is_unique) {
            "UNIQUE"
        } else {
            "INDEX"
        };
        let columns = index
            .cols
            .iter()
            .enumerate()
            .map(|(position, column)| {
                let mut text = match column {
                    IndexesColumnType::String(c) => c.to_string.clone(),
                    IndexesColumnType::Expr(e) => e.raw.clone(),
                };
                match index.directions.get(position).copied().flatten() {
                    Some(IndexDirection::Asc) => text.push_str(" ASC"),
                    Some(IndexDirection::Desc) => text.push_str(" DESC"),
                    None => {}
                }
                if let IndexesColumnType::String(column) = column
                    && !table
                        .cols
                        .iter()
                        .any(|field| field.name.to_string == column.to_string)
                {
                    text.push_str(" [undeclared]");
                }
                text
            })
            .collect::<Vec<_>>()
            .join(", ");
        let name = index
            .settings
            .as_ref()
            .and_then(|settings| settings.name.as_deref());
        let heading = match name {
            Some(name) => format!("{prefix} {name} ({columns})"),
            None => format!("{prefix} ({columns})"),
        };
        note(dot, &heading);
        if let Some(text) = index
            .settings
            .as_ref()
            .and_then(|settings| settings.note.as_deref())
        {
            note(dot, text);
        }
    }
}

fn render_records(dot: &mut String, table: &TableBlock) {
    for records in &table.records {
        note(
            dot,
            if records.example {
                "RECORDS [example]"
            } else {
                "RECORDS"
            },
        );
        let columns = if records.columns.is_empty() {
            table
                .cols
                .iter()
                .map(|c| c.name.to_string.as_str())
                .collect::<Vec<_>>()
        } else {
            records
                .columns
                .iter()
                .map(|c| c.to_string.as_str())
                .collect::<Vec<_>>()
        };
        note(dot, &columns.join(" | "));
        for row in &records.rows {
            note(
                dot,
                &row.iter()
                    .map(|cell| {
                        if cell.raw.is_empty() {
                            "NULL"
                        } else {
                            cell.raw.as_str()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" | "),
            );
        }
    }
}

fn header(dot: &mut String, title: &str, kind: &str, color: Option<[u8; 3]>, columns: usize) {
    let fill = color.unwrap_or([0x22, 0x38, 0x4d]);
    let title = if title.is_empty() {
        kind.to_owned()
    } else {
        format!("<B>{}</B> | {kind}", label(title))
    };
    write!(dot, "<TABLE BORDER=\"1\" CELLBORDER=\"0\" CELLSPACING=\"0\" CELLPADDING=\"6\" BGCOLOR=\"#f4f7fa\"><TR><TD COLSPAN=\"{columns}\" BGCOLOR=\"{}\"><FONT COLOR=\"{}\">{title}</FONT></TD></TR>", rgb(fill), foreground(fill)).unwrap();
}
fn note(dot: &mut String, text: &str) {
    // Keep an empty value from becoming a literal empty <text> node upstream.
    if !text.is_empty() {
        write!(
            dot,
            "<TR><TD COLSPAN=\"3\" ALIGN=\"LEFT\">{}</TD></TR>",
            label(&wrap_label(text))
        )
        .unwrap();
    }
}

fn wrap_label(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut column = 0;
    for ch in text.chars() {
        if column == 72 && ch != '\n' {
            result.push('\n');
            column = 0;
        }
        result.push(ch);
        column = if ch == '\n' { 0 } else { column + 1 };
    }
    result
}

fn link(
    dot: &mut String,
    pair: &source::Pair,
    count: usize,
    reference: Option<&RefBlock>,
) -> Result<(), String> {
    let source::Pair {
        from: (a, ac),
        to: (b, bc),
        optional,
        relation,
        ..
    } = pair;
    let (tail, head) = match relation {
        Relation::One2One => ("tee", "tee"),
        Relation::One2Many => ("tee", "crow"),
        Relation::Many2One => ("crow", "tee"),
        Relation::Many2Many => ("crow", "crow"),
        Relation::Undef => return Err("Unknown DBML relationship cardinality".into()),
    };
    let tail = if optional.0 {
        format!("odot{tail}")
    } else {
        tail.into()
    };
    let head = if optional.1 {
        format!("odot{head}")
    } else {
        head.into()
    };
    // Ports on opposite outer cells keep edges outside the type/flags text;
    // a port on the name cell alone would draw through the rest of the row.
    let end = if a == b {
        format!("c{ac}:w")
    } else {
        format!("r{ac}:e")
    };
    write!(dot, "t{a}:{end} -> t{b}:c{bc}:w [id=\"dbml-ref-{count}\", dir=both, arrowtail={tail}, arrowhead={head}").unwrap();
    let (text, color) = relationship_presentation(reference, pair.composite);
    if let Some(color) = color {
        write!(dot, ", color=\"{}\"", rgb(color)).unwrap();
    }
    if !text.is_empty() {
        write!(dot, ", label=<{}>", label(&wrap_label(&text))).unwrap();
    }
    dot.push_str("];\n");
    Ok(())
}

fn relationship_presentation(
    reference: Option<&RefBlock>,
    composite: bool,
) -> (String, Option<[u8; 3]>) {
    let mut lines = Vec::new();
    if composite {
        lines.push("composite".to_owned());
    }
    if let Some(name) = reference.and_then(|r| r.name.as_ref()) {
        lines.push(name.to_string.clone());
    }
    let mut color = None;
    if let Some(settings) = reference.and_then(|r| r.settings.as_ref()) {
        for (which, action) in [
            ("delete", &settings.on_delete),
            ("update", &settings.on_update),
        ] {
            if let Some(action) = action {
                lines.push(format!("{which}: {}", action.to_string()));
            }
        }
        for attr in &settings.attributes {
            if let Some(rgb) = color_attribute(attr, "color") {
                color = Some(rgb);
            }
            if attr.key.to_string.eq_ignore_ascii_case("note")
                && let Some(value) = &attr.value
            {
                lines.push(value.value.to_string());
            }
        }
    }
    (lines.join("\n"), color)
}

#[cfg(test)]
mod tests {
    use super::*;
    const CARDINALITIES: [(&str, &str, &str); 4] = [
        ("<", "tee", "crow"),
        (">", "crow", "tee"),
        ("-", "tee", "tee"),
        ("<>", "crow", "crow"),
    ];
    const SOURCE: &str = "Table core.users as U {\n id int [pk]\n name varchar(50) [not null]\n}\nTable posts {\n id int [pk]\n user_id int [ref: > U.id]\n title varchar [default: 'draft']\n}\n";
    #[test]
    fn native_tables_fields_and_alias_references_use_the_actual_column_ports() {
        let ast = dbml_rs::parse_dbml(SOURCE).unwrap();
        let tables = Tables::new(ast.tables());
        let dot = dot(&ast, &tables).unwrap();
        assert!(dot.contains("core.users"));
        assert!(dot.contains("t1:r1:e -> t0:c0:w"));
        assert!(dot.contains("arrowtail=crow, arrowhead=tee"));
        assert!(dot.contains("default: draft"));
        let (svg, warnings) = svg(SOURCE).unwrap();
        assert!(svg.contains("dbml-table-0"));
        assert!(svg.contains("dbml-ref-1"));
        assert!(svg.contains("<path"));
        assert!(!svg.contains("<text"));
        assert!(warnings.is_empty(), "{warnings:?}");
        let tree = super::super::retained::prepare(&svg).unwrap().tree;
        let posts = tree
            .node_by_id("graph-0-dbml-table-1")
            .unwrap()
            .abs_bounding_box()
            .unwrap();
        let users = tree
            .node_by_id("graph-0-dbml-table-0")
            .unwrap()
            .abs_bounding_box()
            .unwrap();
        let edge = tree
            .node_by_id("graph-0-dbml-ref-1")
            .unwrap()
            .abs_bounding_box()
            .unwrap();
        assert!(
            edge.left() >= posts.right() - 2.0,
            "relationship must leave outside the field text"
        );
        assert!(
            edge.right() <= users.left() + 2.0,
            "relationship must enter at the outer name edge"
        );
    }
    #[test]
    fn composite_keys_enums_comments_and_quoted_identifiers_preserve_relationships() {
        let source = "Enum status { draft published }\nTable \"parent table\" {\n a int\n b int\n indexes { (a,b) [pk] }\n}\nTable children {\n a int\n b int\n state status\n}\nRef: children.(a,b) > \"parent table\".(a,b)\n";
        let ast = dbml_rs::parse_dbml(source).unwrap();
        let dot = dot(&ast, &Tables::new(ast.tables())).unwrap();
        assert!(dot.contains("PK (a, b)"));
        assert!(dot.contains("t1:r0:e -> t0:c0:w"));
        assert!(dot.contains("t1:r1:e -> t0:c1:w"));
        assert!(dot.contains("composite"));
        assert!(svg(source).is_ok());
    }
    #[test]
    fn all_four_maximum_cardinalities_keep_their_authored_direction() {
        for (operator, tail, head) in CARDINALITIES {
            let source = format!(
                "Table a {{ id int [pk] }}\nTable b {{ id int [pk] }}\nRef: a.id {operator} b.id"
            );
            let ast = dbml_rs::parse_dbml(&source).unwrap();
            let dot = dot(&ast, &Tables::new(ast.tables())).unwrap();
            assert!(dot.contains(&format!("arrowtail={tail}, arrowhead={head}")));
            assert!(svg(&source).is_ok());
        }
    }
    #[test]
    fn exported_dbml_resolves_default_schema_aliases_and_typed_indexes() {
        let schema = r#"
          Table users as U { id int [pk] }
          Table orders {
            id int [pk]
            owner int [ref: > U.id]
            amount decimal(10, 2)
            code "character varying"(2)
            indexes { (code) [type: btree, unique] }
            Note: "Order details"
          }
          Ref: orders.id - public.users.id [delete: Set Null]
          Note summary { 'Details' }
        "#;
        let ast = source::parse(schema).unwrap();
        assert_eq!(source::references(&ast).unwrap().len(), 2);
        assert!(svg(schema).is_ok());
        assert!(source::parse(&schema.replace("U.id", "missing.id")).is_err());
        assert!(source::parse(&schema.replace("Set Null", "Ignore")).is_err());
    }

    #[test]
    fn serial_keys_match_their_storage_width_and_type_errors_name_both_types() {
        let schema = "Table entries { parent_id bigint [ref: > items.id] }\nTable items { id bigserial [pk] created datetime }";
        assert!(svg(schema).is_ok());
        let invalid = schema.replace("bigint", "int");
        let message = source::parse(&invalid).unwrap_err();
        assert!(message.contains("'parent_id': 'int'") && message.contains("'id': 'bigserial'"));
        let (svg, warnings) = svg(&invalid).unwrap();
        assert!(svg.contains("dbml-ref-1"));
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("Mismatched foreign key type"))
        );
    }

    #[test]
    fn named_notes_checks_and_ordered_indexes_keep_visible_text() {
        let body = r#"
            Table orders {
                id int [pk, check: `id > 0`, check: `id < 100`]
                placed timestamp
                Indexes { (placed [desc], id [ASC]) (placed [asc], id [ASC]) }
                Checks { `id != 20` [name: 'skip twenty'] }
            }
            Note explanation { '<IMG src="http://example.invalid/">' }
        "#;
        let ast = source::parse(body).unwrap();
        let dot = dot(&ast, &Tables::new(ast.tables())).unwrap();
        assert!(dot.contains("placed DESC, id ASC"));
        assert!(dot.contains("CHECK skip twenty: `id != 20`"));
        assert!(dot.contains("CHECK: `id &gt; 0`"));
        let (svg, warnings) = svg(body).unwrap();
        assert!(svg.contains("dbml-note-1") && !svg.contains("<image"));
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn a_relational_preview_warning_does_not_hide_missing_columns() {
        let source = "Table a { id int } Table b { id int } Ref: a.id > b.id Ref: a.id > b.missing";
        assert!(svg(source).unwrap_err().contains("Column not found"));
    }

    #[test]
    fn dangling_index_is_visible_in_preview_and_invalid_for_edits() {
        let source = "Table ready { id int Indexes { missing [name: 'import_idx', note: 'Waiting for migration'] } }";
        let error = source::parse(source).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Index on 'ready' refers to missing column 'missing'")
        );
        let (ast, warnings) = dbml_rs::parse_dbml_preview(source).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("Index on 'ready' refers to missing column 'missing'"));
        let dot = dot(&ast, &Tables::new(ast.tables())).unwrap();
        assert!(dot.contains("INDEX import_idx (missing [undeclared])"));
        assert!(dot.contains("Waiting for migration"));
        assert!(!dot.contains("PORT=\"c1\""));
        assert_eq!(svg(source).unwrap().1.len(), 1);
    }

    #[test]
    fn independent_repeated_declarations_keep_both_tables_and_source_locations() {
        let source = "Table users { first_id int [pk] }\n\nTable public.users { second_id uuid indexes { second_id [pk] } }";
        assert!(
            source::parse(source)
                .unwrap_err()
                .contains("Duplicate table name")
        );
        let (ast, warnings) = dbml_rs::parse_dbml_preview(source).unwrap();
        assert!(warnings[0].contains("schema is invalid"));
        assert!(warnings[0].contains("separate declarations"));
        let dot = dot(&ast, &Tables::new(ast.tables())).unwrap();
        assert!(dot.contains("packmode=\"array_u\""));
        assert_eq!(dot.matches("public.users").count(), 2);
        assert!(dot.find("TABLE, Line 1").unwrap() < dot.find("TABLE, Line 3").unwrap());
        assert!(dot.find("first_id").unwrap() < dot.find("second_id").unwrap());
        assert!(dot.contains("PK (second_id)"));
        assert!(!dot.contains(" -> "));
        let (rendered, warnings) = svg(source).unwrap();
        let tree = super::super::retained::prepare(&rendered).unwrap().tree;
        let first = tree
            .node_by_id("graph-0-dbml-table-0")
            .unwrap()
            .abs_bounding_box()
            .unwrap();
        let second = tree
            .node_by_id("graph-0-dbml-table-1")
            .unwrap()
            .abs_bounding_box()
            .unwrap();
        assert!(
            first.right() < second.left(),
            "declarations must read in source order"
        );
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("schema is invalid"))
        );
    }

    #[test]
    fn repeated_table_names_with_shared_declarations_are_hard_errors() {
        for source in [
            "Table users { id int }\nTable users { id int }\nRef: users.id > users.id",
            "Table users { id int }\nTable users { id int [ref: > users.id] }",
            "Table users { id int }\nTable users { id int }\nTable posts { id int [pk] parent int }\nRef: posts.parent > posts.id",
            "Table users { id int }\nTable users { id int }\nRecords users { 1 }",
            "Table users { id int }\nTable users { id int }\nTableGroup g { users }",
            "Table users as originals { id int }\nTable users { id int }",
        ] {
            assert!(svg(source).is_err(), "{source}");
        }
    }

    #[test]
    fn self_loop_uses_outer_left_ports_and_reference_display_metadata() {
        let source = r##"
            Table tasks { id int [pk] parent int }
            Ref parent_task: tasks.parent > tasks.id [color: #a91a37, delete: restrict]
        "##;
        let ast = source::parse(source).unwrap();
        let dot = dot(&ast, &Tables::new(ast.tables())).unwrap();
        assert!(dot.contains("t0:c1:w -> t0:c0:w"));
        assert!(dot.contains("color=\"#a91a37\""));
        assert!(dot.contains("parent_task<BR ALIGN=\"LEFT\"/>delete: restrict"));
    }

    #[test]
    fn large_schema_packs_independent_tables_and_all_enum_values() {
        let mut source = (0..13)
            .map(|i| format!("Table t{i} {{ id int }}\n"))
            .collect::<String>();
        let values = (0..60).map(|i| format!("value{i} ")).collect::<String>();
        write!(source, "Enum status {{ {values} }}").unwrap();
        let ast = source::parse(&source).unwrap();
        let dot = dot(&ast, &Tables::new(ast.tables())).unwrap();
        assert!(dot.contains("value59</TD>"));
        assert!(dot.contains("value0</TD><TD ALIGN=\"LEFT\">value1</TD>"));
        let (svg, _) = svg(&source).unwrap();
        assert!(svg.contains("dbml-enum-0") && svg.contains("dbml-table-12"));
    }

    #[test]
    fn authored_header_colors_use_contrasting_text_and_never_inject_dot() {
        let schema =
            "Table a [headerColor: #fff] { id int } Table b [headercolor: #123456] { id int }";
        let ast = source::parse(schema).unwrap();
        let dot = dot(&ast, &Tables::new(ast.tables())).unwrap();
        assert!(dot.contains(r##"BGCOLOR="#ffffff"><FONT COLOR="#000000""##));
        assert!(dot.contains(r##"BGCOLOR="#123456"><FONT COLOR="#ffffff""##));
        let (image, _) = svg(schema).unwrap();
        assert!(image.contains("#123456"));
    }

    #[test]
    fn unpainted_presentation_and_context_metadata_have_visible_limitations() {
        let source = "Project example { database_type: 'PostgreSQL' }\nTable users [note: 'A note'] { id int [pk] }\nTableGroup group_a { users }\nNote: 'Context remains in source'";
        let (_, warnings) = svg(source).unwrap();
        assert!(warnings.iter().any(|w| w.contains("table groups")));
        assert!(warnings.iter().any(|w| w.contains("presentation settings")));
    }

    #[test]
    fn current_partials_and_sample_records_render_resolved_fields_and_literal_values() {
        let source = include_str!("../../../../docs/examples/diagrams/modern-schema.dbml");
        let ast = dbml_rs::parse_dbml(source).unwrap();
        let dot = dot(&ast, &Tables::new(ast.tables())).unwrap();
        assert!(dot.contains("varchar(100)"));
        assert!(!dot.contains("varchar(50)"));
        assert!(dot.contains("RECORDS [example]"));
        assert!(dot.contains("created_at | name | state"));
        assert!(dot.contains("Alice, O"));
        assert!(dot.contains("`now()`"));
        assert!(dot.contains("NULL |"));
        assert!(dot.contains("arrowtail=crow, arrowhead=odottee"));
        let (svg, warnings) = svg(source).unwrap();
        assert!(svg.contains("dbml-table-0") && svg.contains("dbml-table-1"));
        assert!(svg.contains("dbml-ref-1") && svg.contains("<path"));
        assert!(!svg.contains("<text"));
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("never executed"))
        );
        let rendered =
            super::super::render_inline(little_clip_core::diagram::Format::Dbml, source, None)
                .unwrap();
        let image = image::load_from_memory(&rendered.png).unwrap().to_rgba8();
        assert!(image.width() > 100 && image.height() > 100);
        assert!(
            image
                .pixels()
                .filter(|pixel| pixel[0] < 100 && pixel[1] < 130 && pixel[2] < 160 && pixel[3] > 0)
                .count()
                > 500
        );
    }

    #[test]
    fn explicit_optional_markers_preserve_both_ends_for_every_operator() {
        for (operator, tail, head) in CARDINALITIES {
            let source = format!(
                "Table a {{ id int [pk] }} Table b {{ id int [pk] }} Ref: a.id ?{operator}? b.id"
            );
            let ast = dbml_rs::parse_dbml(&source).unwrap();
            let dot = dot(&ast, &Tables::new(ast.tables())).unwrap();
            assert!(dot.contains(&format!("arrowtail=odot{tail}, arrowhead=odot{head}")));
            let (svg, _) = svg(&source).unwrap();
            let tree = super::super::retained::prepare(&svg).unwrap().tree;
            let edge = tree
                .node_by_id("graph-0-dbml-ref-1")
                .unwrap()
                .abs_bounding_box()
                .unwrap();
            assert!(
                edge.width() > 20.0 && edge.height() > 4.0,
                "{operator}: optional endpoint glyphs must have visible geometry"
            );
        }
    }

    #[test]
    fn invalid_or_unsupported_schema_never_becomes_a_silently_partial_preview() {
        for source in [
            "Table broken {",
            "Table users { id int }\nRef: users.id > missing.id",
            "Table users { id int id text }",
            "TablePartial base { id int }\nTable users { ~missing }",
            "Table users { id int }\nRecords users(missing) { 1 }",
        ] {
            assert!(svg(source).is_err(), "{source}");
        }
        let source = (0..129)
            .map(|i| format!("Table t{i} {{ id int }}\n"))
            .collect::<String>();
        assert!(svg(&source).unwrap_err().contains("budget"));
    }
    #[test]
    fn expressions_and_markup_in_names_or_notes_are_never_executed() {
        let source = "Table \"<IMG SRC='/etc/passwd'>\" {\n id int [pk, default: `system('no')`]\n Note: '<script>alert(1)</script>'\n}";
        let (svg, _) = svg(source).unwrap();
        assert!(!svg.contains("<script"));
        assert!(!svg.contains("<image"));
    }
}
