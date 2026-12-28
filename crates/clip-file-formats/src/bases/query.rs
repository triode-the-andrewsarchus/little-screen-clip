//! Compile the query once for a bounded snapshot. The evaluator only sees
//! immutable values, the snapshot clock and the local link index.
mod dates;
mod eval;
mod functions;
mod parser;
mod strings;
mod summary;
mod value;
mod vault;

use super::{Base, MAX_BYTES, Row, Sheet, View, notes};
use eval::Eval;
use parser::Expr;
use serde_json::Value;
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicBool, Ordering},
};
use value::V;
use vault::Vault;

const MAX_VALUE: usize = 512 * 1024;
type Expressions = BTreeMap<String, Result<Expr, String>>;

struct Engine<'a> {
    vault: Vault,
    formulas: Expressions,
    summaries: Expressions,
    now: dates::Date,
    remaining: Cell<usize>,
    cancel: &'a AtomicBool,
}

impl Engine<'_> {
    fn charge(&self, cost: usize) -> Result<(), String> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err("Base loading cancelled".into());
        }
        let left = self
            .remaining
            .get()
            .checked_sub(cost)
            .ok_or("Query exceeded the snapshot work limit")?;
        self.remaining.set(left);
        Ok(())
    }
}

fn expressions(fields: &BTreeMap<String, String>, patterns: &mut usize) -> Expressions {
    fields
        .iter()
        .map(|(key, src)| {
            (
                key.clone(),
                parser::parse(src, patterns).map_err(|e| format!("{key} · {e}")),
            )
        })
        .collect()
}

pub(super) fn evaluate(
    base: &Base,
    notes: Vec<notes::Note>,
    origin: &str,
    cancel: &AtomicBool,
) -> Result<Vec<Result<Sheet, String>>, String> {
    // Each compiled pattern can use a separate automaton and search cache.
    // Limit their aggregate across all filters, formulas and summaries.
    let mut patterns = 64;
    let engine = Engine {
        vault: Vault::new(notes, origin)?,
        formulas: expressions(&base.formulas, &mut patterns),
        summaries: expressions(&base.summaries, &mut patterns),
        now: chrono::Local::now(),
        remaining: Cell::new(96 * 1024 * 1024),
        cancel,
    };
    let global = Filter::parse(&base.filters, &mut patterns);
    let mut sheets = Vec::with_capacity(base.views.len());
    for view in &base.views {
        sheets.push(global.as_ref().map_err(Clone::clone).and_then(|global| {
            let filter = Filter::parse(&view.filters, &mut patterns)?;
            sheet(&engine, base, view, global, &filter)
        }));
        if cancel.load(Ordering::Relaxed) {
            return Err("Base loading cancelled".into());
        }
    }
    Ok(sheets)
}

enum Filter {
    Test(Expr),
    All(Vec<Filter>),
    Any(Vec<Filter>),
    None(Vec<Filter>),
}

impl Filter {
    fn parse(v: &Value, patterns: &mut usize) -> Result<Self, String> {
        if v.is_null() {
            return Ok(Self::All(Vec::new()));
        }
        if let Some(s) = v.as_str() {
            return parser::parse(s, patterns).map(Self::Test);
        }
        if let Some(b) = v.as_bool() {
            return Ok(Self::Test(Expr::Bool(b)));
        }
        let (op, args) = v
            .as_object()
            .filter(|m| m.len() == 1)
            .and_then(|m| m.iter().next())
            .ok_or("Expected an expression or an and/or/not filter")?;
        let parts = args
            .as_array()
            .ok_or("Expected a filter list")?
            .iter()
            .map(|part| Self::parse(part, patterns))
            .collect::<Result<_, _>>()?;
        match op.as_str() {
            "and" => Ok(Self::All(parts)),
            "or" => Ok(Self::Any(parts)),
            "not" => Ok(Self::None(parts)),
            _ => Err(format!("Unsupported filter {op}")),
        }
    }
    fn matches(&self, row: &Eval<'_>) -> Result<bool, String> {
        let (list, stop, negate) = match self {
            Self::Test(expr) => return row.run(expr).map(|v| v.truthy()),
            Self::All(list) => (list, false, false),
            Self::Any(list) => (list, true, false),
            Self::None(list) => (list, true, true),
        };
        for part in list {
            if part.matches(row)? == stop {
                return Ok(stop != negate);
            }
        }
        Ok(stop == negate)
    }
}

struct Record {
    id: usize,
    group: Option<V>,
    position: Option<usize>,
    sort: Vec<V>,
    cells: Vec<V>,
}

impl Record {
    fn compare(&self, other: &Self, view: &View) -> std::cmp::Ordering {
        fn directed(order: std::cmp::Ordering, dir: &str) -> std::cmp::Ordering {
            if dir.eq_ignore_ascii_case("DESC") {
                order.reverse()
            } else {
                order
            }
        }
        let group = match (&self.group, &other.group, &view.group) {
            (Some(a), Some(b), Some(g)) if self.position.is_none() => {
                directed(a.compare(b), &g.direction)
            }
            _ => self.position.cmp(&other.position),
        };
        if !group.is_eq() {
            return group;
        }
        for (i, spec) in view.sort.iter().enumerate() {
            let order = self.sort[i].compare(&other.sort[i]);
            if !order.is_eq() {
                return directed(order, &spec.direction);
            }
        }
        std::cmp::Ordering::Equal
    }
    fn row(self, engine: &Engine<'_>, view: &View) -> Row {
        let id = self.id;
        let values = self
            .cells
            .iter()
            .zip(&view.order)
            .map(|(v, k)| {
                // The table shows Markdown titles. Expressions still see the
                // complete filename, and file.path always preserves the suffix.
                if k == "file.name"
                    && let V::Text(t) = v
                    && t.to_lowercase().ends_with(".md")
                {
                    return t[..t.len() - 3].to_owned();
                }
                v.cell()
            })
            .collect();
        Row {
            path: engine.vault.file(id).string(),
            values,
            group: self.group.map(|v| v.cell()),
        }
    }
}

fn select(
    engine: &Engine<'_>,
    view: &View,
    global: &Filter,
    filter: &Filter,
    warnings: &mut BTreeSet<String>,
) -> Result<Vec<Record>, String> {
    let mut rows = Vec::new();
    for id in 0..engine.vault.len() {
        engine.charge(64)?;
        let eval = Eval::new(engine, Some(id), None);
        if !global.matches(&eval)? || !filter.matches(&eval)? {
            continue;
        }
        let group = view
            .group
            .as_ref()
            .map(|g| eval.column(&g.property))
            .transpose()?;
        let mut position = None;
        if let (Some(group), Some(order)) = (&group, &view.group_order) {
            position = order.iter().position(|v| group_match(group, v));
            if position.is_none() {
                continue;
            }
        }
        let sort = view
            .sort
            .iter()
            .map(|s| eval.column(&s.property))
            .collect::<Result<_, _>>()?;
        let cells = view
            .order
            .iter()
            .map(|key| {
                eval.column(key).unwrap_or_else(|e| {
                    if warnings.len() < 8 {
                        warnings.insert(format!("{key} · {e}"));
                    }
                    V::Null
                })
            })
            .collect();
        rows.push(Record {
            id,
            group,
            position,
            sort,
            cells,
        });
    }
    rows.sort_by(|a, b| a.compare(b, view));
    if let Some(limit) = view.limit {
        rows.truncate(limit)
    }
    Ok(rows)
}

fn group_match(group: &V, target: &Value) -> bool {
    match target {
        Value::Null => matches!(group, V::Null),
        Value::String(s) => group.string() == *s,
        Value::Bool(b) => group.same(&V::Bool(*b)),
        Value::Number(n) => n.as_f64().is_some_and(|n| group.same(&V::Num(n))),
        _ => false,
    }
}

fn sheet(
    engine: &Engine<'_>,
    base: &Base,
    view: &View,
    global: &Filter,
    filter: &Filter,
) -> Result<Sheet, String> {
    let mut warnings = BTreeSet::new();
    let selected = select(engine, view, global, filter, &mut warnings)?;
    let mut summary = Vec::new();
    if !view.summaries.is_empty() {
        for (i, key) in view.order.iter().enumerate() {
            let Some(method) = view.summaries.get(key) else {
                summary.push(String::new());
                continue;
            };
            let values = selected.iter().map(|row| row.cells[i].clone()).collect();
            summary.push(summary::calculate(engine, method, values)?);
        }
    }
    let rows = selected
        .into_iter()
        .map(|record| record.row(engine, view))
        .collect();
    let columns = view
        .order
        .iter()
        .map(|key| base.label(key).to_owned())
        .collect();
    Ok(Sheet {
        columns,
        rows,
        summary,
        warnings: warnings.into_iter().collect(),
    })
}
