//! Lower a few unambiguous current D2 properties to the bundled native
//! compiler's dialect. Only the worker copy changes. The graph inspector
//! and every edit use the parser's original byte ranges.
use super::super::d2_source::{self, Statement};
use d2_rs_core::theme::{DARK_CATALOG, LIGHT_CATALOG};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashSet},
    fmt::Write,
    ops::Range,
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    fn from_text(text: &str) -> Option<Self> {
        match text {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "top" => Some(Self::Top),
            "bottom" => Some(Self::Bottom),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Hints {
    pub(super) grid_tracks: Vec<Option<u16>>,
    pub(super) cycle: bool,
    pub(super) cycle_classes: BTreeSet<String>,
    pub(super) ports: BTreeMap<String, Side>,
    pub(super) tinted_numbers: bool,
}

pub(super) fn drawing(source: &str) -> Result<(Cow<'_, str>, Vec<String>, Hints), String> {
    let hints = Hints::default();
    if ![
        "layout",
        "sql-table",
        "d2-config",
        "stroke-width",
        "shape: port",
        "[*]",
    ]
    .iter()
    .any(|marker| source.contains(marker))
    {
        return Ok((Cow::Borrowed(source), Vec::new(), hints));
    }
    let Ok(doc) = d2_source::capture_preview(source) else {
        // Let the compiler provide its own syntax and limit diagnostics.
        return Ok((Cow::Borrowed(source), Vec::new(), hints));
    };
    let mut dialect = Dialect {
        source,
        sequence: false,
        changes: Vec::new(),
        notices: BTreeSet::new(),
        hints,
    };
    if let Some(row) = doc.layout {
        dialect.root_layout(row, &doc.statements)?;
    }
    dialect.properties(&doc.statements, &[])?;
    let drawing = apply(source, dialect.changes)?;
    let drawing = super::selectors::expand(drawing)?;
    Ok((
        drawing,
        dialect.notices.into_iter().map(str::to_owned).collect(),
        dialect.hints,
    ))
}

pub(super) fn apply(
    source: &str,
    mut changes: Vec<(Range<usize>, String)>,
) -> Result<Cow<'_, str>, String> {
    if changes.is_empty() {
        return Ok(Cow::Borrowed(source));
    }
    changes.sort_by_key(|(range, _)| (range.start, range.end));
    let mut result = String::with_capacity(source.len());
    let mut cursor = 0;
    for (range, replacement) in changes {
        result.push_str(
            source
                .get(cursor..range.start)
                .ok_or("Overlapping D2 properties")?,
        );
        result.push_str(&replacement);
        cursor = range.end;
    }
    result.push_str(&source[cursor..]);
    if result.len() > d2_source::MAX_BYTES {
        return Err("D2 layout exceeds the preview byte budget".into());
    }
    Ok(Cow::Owned(result))
}

fn property(row: &Statement, name: &str) -> bool {
    row.edges.is_empty() && matches!(row.path.as_slice(), [p] if p.spelling == name)
}

struct Dialect<'a> {
    source: &'a str,
    sequence: bool,
    changes: Vec<(Range<usize>, String)>,
    notices: BTreeSet<&'static str>,
    hints: Hints,
}

impl<'a> Dialect<'a> {
    fn root_layout(&mut self, row: Statement, rows: &[Statement]) -> Result<(), String> {
        let kind = row.value.as_ref().map(|v| v.text.as_str());
        let replacement = match kind {
            Some("grid") => {
                let (grid, sizes) = mapped_grid(self.source, &row)?;
                self.hints.grid_tracks = sizes;
                if row.children.iter().any(|row| {
                    !["map", "gap", "widths"]
                        .iter()
                        .any(|name| property(row, name))
                }) {
                    self.notices
                        .insert("Some D2 grid formatting options use native defaults.");
                }
                grid
            }
            Some("cycle") => {
                self.hints.cycle = true;
                String::new()
            }
            Some("sequence") => {
                self.sequence = true;
                if matches!(row.children.as_slice(), [n] if property(n, "numbered")
                    && n.value.as_ref().is_some_and(|v| v.text == "tinted" && v.literal))
                {
                    self.number_sequence(rows)?;
                } else if row.block.is_some() {
                    self.notices.insert("Layout options such as numbering, routing and spacing use native defaults.");
                }
                "shape: sequence_diagram".into()
            }
            _ => {
                if row.block.is_some() {
                    self.notices
                        .insert("Some D2 layout options use native defaults.");
                }
                String::new()
            }
        };
        self.changes.push((row.span, replacement));
        Ok(())
    }

    fn number_sequence(&mut self, rows: &[Statement]) -> Result<(), String> {
        self.hints.tinted_numbers = true;
        let messages = rows
            .iter()
            .filter(|s| s.path.is_empty() && s.selector.is_none() && s.edges.len() == 1);
        for (index, edge) in messages.enumerate() {
            let number = format!("{}\u{a0}\u{a0}", index + 1);
            if let Some(label) = edge.value.as_ref().filter(|v| v.literal) {
                let display = serde_json::to_string(&format!("{number}{}", label.text))
                    .map_err(|error| error.to_string())?;
                self.changes.push((label.range.clone(), display));
            } else if edge.value.is_none() && edge.block.is_none() {
                self.changes
                    .push((edge.span.end..edge.span.end, format!(": \"{number}\"")));
            } else {
                self.notices.insert("Some complex sequence labels keep their authored text without a message badge.");
            }
        }
        Ok(())
    }

    fn properties(&mut self, rows: &[Statement], scope: &[&str]) -> Result<(), String> {
        let joint = self.composite_primary_key(rows)?;
        for row in rows {
            let mut path = scope.to_vec();
            path.extend(row.path.iter().map(|part| part.spelling.as_str()));
            if joint.is_some()
                && property(row, "shape")
                && row.block.is_some()
                && row
                    .value
                    .as_ref()
                    .is_some_and(|value| value.text == "sql-table")
            {
                self.changes
                    .push((row.span.clone(), "shape: sql_table".into()));
                continue;
            }
            if let Some(columns) = &joint
                && matches!(row.path.as_slice(), [column] if columns.contains(&column.spelling.as_str()))
            {
                self.add_joint_constraint(row)?;
                continue;
            }
            self.array_constraint(row);
            if !self.property(row, rows, scope, &path) {
                self.properties(&row.children, &path)?;
            }
        }
        Ok(())
    }

    fn property(
        &mut self,
        row: &Statement,
        rows: &[Statement],
        scope: &[&str],
        path: &[&str],
    ) -> bool {
        let Some(value) = &row.value else {
            return false;
        };
        let text = &self.source[value.range.clone()];
        let key = path.last().copied().unwrap_or("");
        match (key, text) {
            ("shape", "sql-table") | ("constraint", "primary-key" | "foreign-key")
                if row.block.is_none() && row.edges.is_empty() =>
            {
                self.changes
                    .push((value.range.clone(), text.replace('-', "_")));
            }
            ("shape", "port") if property(row, "shape") && !scope.is_empty() => {
                return self.port(row, scope);
            }
            ("shape", "edge-group") if self.sequence && row.block.is_none() => {
                self.changes.push((row.span.clone(), String::new()));
                return true;
            }
            ("theme", _) if path == ["vars", "d2-config", "theme"] => {
                self.theme(row, value);
            }
            ("layout", "hierarchical" | "cycle") => {
                return self.nested_layout(row, rows, scope, text);
            }
            _ => {}
        }
        false
    }

    fn array_constraint(&mut self, row: &Statement) {
        let Some(array) = &row.array else { return };
        if !property(row, "constraint") {
            return;
        }
        let raw = &self.source[array.clone()];
        if let Some(parts) = names(raw)
            && parts
                .iter()
                .any(|part| matches!(*part, "primary-key" | "foreign-key"))
        {
            let parts = parts
                .into_iter()
                .map(|part| match part {
                    "primary-key" => "primary_key",
                    "foreign-key" => "foreign_key",
                    part => part,
                })
                .collect::<Vec<_>>();
            self.changes
                .push((array.clone(), format!("[{}]", parts.join("; "))));
        }
    }

    fn port(&mut self, row: &Statement, scope: &[&str]) -> bool {
        let [side] = row.children.as_slice() else {
            return false;
        };
        if !property(side, "side") || side.block.is_some() {
            return false;
        }
        let Some(side) = side
            .value
            .as_ref()
            .filter(|v| v.literal)
            .and_then(|v| Side::from_text(&v.text))
        else {
            return false;
        };
        self.changes
            .push((row.span.clone(), "shape: rectangle".into()));
        self.hints.ports.insert(scope.join("."), side);
        true
    }

    fn nested_layout(
        &mut self,
        row: &Statement,
        rows: &[Statement],
        scope: &[&str],
        kind: &str,
    ) -> bool {
        if !property(row, "layout") || row.block.is_some() {
            return false;
        }
        match (kind, scope) {
            ("hierarchical", [container, ..])
                if *container != "vars" && simple_layout(row, rows) => {}
            ("cycle", ["classes", class]) => {
                self.hints.cycle_classes.insert((*class).to_owned());
            }
            _ => return false,
        }
        self.changes.push((row.span.clone(), String::new()));
        true
    }

    fn theme(&mut self, row: &Statement, value: &d2_source::Value) {
        if value.literal
            && let Some(theme) = LIGHT_CATALOG
                .iter()
                .chain(DARK_CATALOG)
                .find(|theme| theme.name.eq_ignore_ascii_case(&value.text))
        {
            self.changes
                .push((row.path.last().unwrap().range.clone(), "theme-id".into()));
            self.changes
                .push((value.range.clone(), theme.id.to_string()));
        }
    }

    fn composite_primary_key(&self, rows: &[Statement]) -> Result<Option<Vec<&'a str>>, String> {
        let Some(shape) = rows.iter().find(|row| {
            property(row, "shape")
                && row
                    .value
                    .as_ref()
                    .is_some_and(|v| &self.source[v.range.clone()] == "sql-table")
                && row.block.is_some()
        }) else {
            return Ok(None);
        };
        let [primary] = shape.children.as_slice() else {
            return Ok(None);
        };
        if !property(primary, "primary-key") {
            return Ok(None);
        }
        let Some(columns) = primary
            .array
            .as_ref()
            .and_then(|a| names(&self.source[a.clone()]))
        else {
            return Ok(None);
        };
        if columns.len() < 2
            || columns.iter().copied().collect::<HashSet<_>>().len() != columns.len()
            || !columns.iter().all(|column| {
                rows.iter()
                    .filter(|row| property(row, column) && row.value.is_some())
                    .count()
                    == 1
            })
        {
            return Err("Composite D2 primary keys must name distinct, declared columns".into());
        }
        Ok(Some(columns))
    }

    fn add_joint_constraint(&mut self, column: &Statement) -> Result<(), String> {
        let existing = column
            .children
            .iter()
            .filter(|child| property(child, "constraint"))
            .collect::<Vec<_>>();
        match (existing.as_slice(), &column.block) {
            ([], None) => {
                let end = column
                    .value
                    .as_ref()
                    .ok_or("Missing D2 column type")?
                    .range
                    .end;
                self.changes
                    .push((end..end, " {constraint: \"PK (joint)\"}".into()));
            }
            ([], Some(block)) => self.changes.push((
                block.start + 1..block.start + 1,
                "constraint: \"PK (joint)\"; ".into(),
            )),
            ([constraint], _) if constraint.block.is_none() => {
                let mut constraints = vec!["\"PK (joint)\""];
                let range = if let Some(array) = &constraint.array {
                    constraints.extend(
                        names(&self.source[array.clone()])
                            .ok_or("Unsupported D2 composite-key column constraints")?,
                    );
                    array.clone()
                } else if let Some(value) = &constraint.value
                    && value.literal
                {
                    constraints.push(&self.source[value.range.clone()]);
                    value.range.clone()
                } else {
                    return Err("Unsupported D2 composite-key column constraint".into());
                };
                for part in &mut constraints {
                    *part = match *part {
                        "primary-key" | "primary_key" => {
                            return Err(
                                "A D2 column cannot declare a conflicting primary key".into()
                            );
                        }
                        "foreign-key" => "foreign_key",
                        value => value,
                    };
                }
                self.changes
                    .push((range, format!("[{}]", constraints.join("; "))));
            }
            _ => return Err("Unsupported D2 composite-key column constraints".into()),
        }
        Ok(())
    }
}

fn simple_layout(layout: &Statement, rows: &[Statement]) -> bool {
    !rows.iter().any(|row| {
        row.span != layout.span
            && (row
                .path
                .first()
                .is_some_and(|part| part.name.eq_ignore_ascii_case("layout"))
                || row.edges.iter().any(|edge| {
                    [&edge.left, &edge.right].iter().any(|path| {
                        path.first()
                            .is_some_and(|part| part.name.eq_ignore_ascii_case("layout"))
                    })
                }))
    })
}

fn names(array: &str) -> Option<Vec<&str>> {
    let parts: Vec<_> = array
        .strip_prefix('[')?
        .strip_suffix(']')?
        .split(';')
        .map(str::trim)
        .collect();
    parts
        .iter()
        .all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        })
        .then_some(parts)
}

// Only simple, unique identifiers can be re-emitted as declarations.
// Reject spans, substitutions and arbitrary D2 source inside block strings.
fn mapped_grid(source: &str, layout: &Statement) -> Result<(String, Vec<Option<u16>>), String> {
    let property = |key: &str| {
        layout
            .children
            .iter()
            .find(|r| matches!(r.path.as_slice(), [p] if p.spelling == key))
            .and_then(|r| r.value.as_ref())
            .map(|v| &source[v.range.clone()])
    };
    let map = property("map")
        .and_then(|s| s.strip_prefix('|')?.strip_suffix('|'))
        .ok_or("This D2 grid requires a rectangular map of named cells")?;
    let mut rows = 0;
    let mut columns = 0;
    let mut cells = Vec::new();
    for line in map.trim().lines() {
        let start = cells.len();
        cells.extend(line.split_whitespace());
        let count = cells.len() - start;
        if count == 0 || rows > 0 && columns != count || cells.len() > 256 {
            return Err("D2 grid maps must be rectangular with at most 256 cells".into());
        }
        columns = count;
        rows += 1;
    }
    if rows == 0 || source.to_ascii_lowercase().contains("clipemptycell") {
        return Err("Cannot resolve this D2 grid map".into());
    }
    let mut grid = format!("grid-rows: {rows}\ngrid-columns: {columns}\n");
    if let Some(gap) = property("gap") {
        let gap = gap
            .parse::<u16>()
            .map_err(|_| "Expected an integer grid gap")?;
        writeln!(grid, "grid-gap: {gap}").unwrap();
    }
    grid_cells(&cells, &mut grid)?;
    let tracks = if let Some(widths) = property("widths") {
        let tracks = widths
            .split_whitespace()
            .map(|value| {
                if value == "fit" {
                    Ok(None)
                } else {
                    value
                        .parse::<u16>()
                        .ok()
                        .filter(|value| (1..=100).contains(value))
                        .map(Some)
                        .ok_or("D2 grid widths must be fit or integer weights from 1 to 100")
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        if tracks.len() != columns {
            return Err("D2 grid widths must supply one entry per column".into());
        }
        tracks
    } else {
        Vec::new()
    };
    Ok((grid, tracks))
}

fn grid_cells(cells: &[&str], grid: &mut String) -> Result<(), String> {
    let mut names = HashSet::new();
    for (i, &cell) in cells.iter().enumerate() {
        if cell == "_" {
            writeln!(
                grid,
                "clipEmptyCell{i}: \"\" {{style.opacity: 0; width: 1; height: 1}}"
            )
            .unwrap();
        } else if cell.starts_with(|c: char| c.is_ascii_alphabetic())
            && cell.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            && !d2_source::reserved(cell)
            && names.insert(cell.to_ascii_lowercase())
        {
            writeln!(grid, "{cell}").unwrap();
        } else {
            return Err(
                "D2 grid maps support only unique, simple identifiers and _ for empty cells".into(),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_a_property_only_for_unambiguous_bare_directives() {
        let sequence = "layout: sequence\nA -> B: reply";
        assert_eq!(
            drawing(sequence).unwrap().0,
            "shape: sequence_diagram\nA -> B: reply"
        );
        assert_eq!(d2_source::capture(sequence).unwrap().statements.len(), 1);
        for s in [
            "layout: sequence\nlayout -> viewer",
            "\"layout\": grid",
            "layout: \"cycle\"",
            "box: sql-table",
            "a: {layout: grid}",
        ] {
            assert_eq!(drawing(s).unwrap().0, s);
        }
        let schema = "a: {shape: sql-table; id: int {constraint: primary-key}}";
        assert_eq!(
            drawing(schema).unwrap().0,
            "a: {shape: sql_table; id: int {constraint: primary_key}}"
        );
    }

    #[test]
    fn grid_rows_preserve_cell_order_and_block_untrusted_declarations() {
        let map = "layout: grid {map: |\n a b\n c _\n|}\na: Start\nc: Done";
        let (native, _, _) = drawing(map).unwrap();
        assert!(native.contains("grid-rows: 2\ngrid-columns: 2\na\nb\nc\nclipEmptyCell"));
        assert!(super::super::render(map).is_ok());
        for invalid in ["c c", "c", "c @import", "c a->b", "c shape", "c %{var}"] {
            assert!(drawing(&map.replace("c _", invalid)).is_err(), "{invalid}");
        }
    }

    #[test]
    fn previews_named_themes_and_joint_keys_without_losing_foreign_keys() {
        let source = concat!(
            "vars: {d2-config: {theme: Terminal}}\nlayout: hierarchical\n",
            "memberships: { shape: sql-table {primary-key: [user_id; team_id]}; ",
            "user_id: uuid {constraint: foreign-key}; team_id: uuid }\n",
        );
        let (native, _, _) = drawing(source).unwrap();
        assert!(native.contains("theme-id: 300"), "{native}");
        assert!(native.contains("shape: sql_table"), "{native}");
        assert!(native.contains("[\"PK (joint)\"; foreign_key]"), "{native}");
        assert!(
            native.contains("team_id: uuid {constraint: \"PK (joint)\"}"),
            "{native}"
        );
        let result = super::super::render(source).unwrap();
        assert!(result.svg.contains("PK (joint)"));
    }
}
