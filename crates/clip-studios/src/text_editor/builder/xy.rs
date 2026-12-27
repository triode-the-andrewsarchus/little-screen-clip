//! A Cartesian chart is a series × category table. A marker targets one
//! number. Category edits move a complete column, including point labels.
use super::*;
use canvas::{Pick, Port, View};
use clip_diagrams::diagram::mermaid_source::{
    Model,
    families::xy_chart::{XyChartAxisModel as Axis, XyChartPlotModel, XyChartPlotType as Kind},
};
use drawing::{Inspector, Surface};
use egui::Pos2;
use numbers::{Extent, compact_number};

mod panel;
mod plot;
mod source;
#[cfg(test)]
mod tests;

pub(super) fn parse(_: Format, s: &str) -> Result<Box<dyn Surface>, String> {
    Ok(Box::new(Chart::read(s)?))
}

const MAX_SERIES: usize = 16;
const MAX_POINTS: usize = 256;

struct Series {
    name: String,
    kind: Kind,
    line: Range<usize>,
    keyword: Range<usize>,
    caption: Range<usize>,
    // Entire entries are used to reorder the data. Individual value edits
    // leave any trailing point label and authored separators intact.
    entries: Vec<Range<usize>>,
    numbers: Vec<Range<usize>>,
    values: Vec<f64>,
    labels: Vec<String>,
}

struct Chart {
    title: drawing::Title,
    category_title: String,
    value_title: String,
    horizontal: bool,
    direction: Range<usize>,
    y_range: Option<Range<usize>>,
    scale: Extent,
    categories: Vec<String>,
    names: Option<Vec<Range<usize>>>,
    series: Vec<Series>,
    selected: Cell,
    drag: Option<(Cell, Pos2, f64)>,
    draft: Draft,
}
#[derive(Default)]
struct Draft {
    amount: String,
    category: String,
    series: String,
    next: String,
    min: String,
    max: String,
}
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Cell {
    row: usize,
    col: usize,
}
impl From<Cell> for Port {
    fn from(cell: Cell) -> Self {
        Self {
            node: cell.row,
            row: Some(cell.col),
        }
    }
}

fn value(text: &str) -> Option<f64> {
    let v = text.trim().parse::<f64>().ok()?;
    (v.is_finite() && v.abs() <= 1e15).then_some(v)
}

fn caption(text: &str) -> bool {
    !text.trim().is_empty()
        && !text.contains(['"', '\n', '\r', '\\', '<', '>'])
        && !text.contains("%%")
}

fn keyword(kind: Kind) -> &'static str {
    match kind {
        Kind::Bar => "bar",
        Kind::Line => "line",
    }
}

impl Series {
    fn heading(&self, i: usize) -> String {
        if self.name.is_empty() {
            format!(
                "{} {}",
                if self.kind == Kind::Bar {
                    "Bars"
                } else {
                    "Line"
                },
                i + 1
            )
        } else {
            self.name.clone()
        }
    }
    fn kind_edit(&self, s: &str, kind: Kind) -> String {
        replace(s, self.keyword.clone(), keyword(kind))
    }
    fn rename(&self, s: &str, name: &str) -> String {
        let prefix = if self.caption.is_empty() { " " } else { "" };
        replace(
            s,
            self.caption.clone(),
            &format!(r#"{prefix}"{}""#, name.trim()),
        )
    }
}

impl Chart {
    fn select(&mut self, row: usize, col: usize) {
        let row = row.min(self.series.len() - 1);
        let series = &self.series[row];
        let col = col.min(series.values.len() - 1);
        self.selected = Cell { row, col };
        self.draft.series = series.name.clone();
        self.draft.category = self.categories[col].clone();
        self.draft.amount = series.values[col].to_string();
    }

    fn number(&self, cell: Cell) -> f64 {
        self.series[cell.row].values[cell.col]
    }

    fn edit(&self, s: &str, cell: Cell, v: f64) -> String {
        replace(
            s,
            self.series[cell.row].numbers[cell.col].clone(),
            &v.to_string(),
        )
    }

    fn turn(&self, s: &str) -> String {
        let direction = if self.horizontal {
            " vertical"
        } else {
            " horizontal"
        };
        replace(s, self.direction.clone(), direction)
    }

    fn add_plot(&self, s: &str, kind: Kind) -> String {
        let vals = vec![self.scale.value(0.5).to_string(); self.categories.len()];
        let name = self.draft.next.trim();
        let title = if name.is_empty() {
            String::new()
        } else {
            format!(" \"{name}\"")
        };
        insert(
            s,
            s.len(),
            &format!("    {}{title} [{}]", keyword(kind), vals.join(", ")),
        )
    }

    fn complete(&self) -> bool {
        self.series
            .iter()
            .all(|r| r.entries.len() == self.categories.len())
    }

    fn append(&self, s: &str) -> String {
        let mut changes = Vec::new();
        let mut push = |at, text: String| changes.push((at..at, format!(", {text}")));
        if let Some(names) = &self.names {
            push(
                names.last().unwrap().end,
                format!("\"{}\"", self.draft.next.trim()),
            );
        }
        for row in &self.series {
            push(
                row.entries.last().unwrap().end,
                row.values[self.selected.col].to_string(),
            );
        }
        patches(s, changes)
    }

    fn column(&self, s: &str, to: Option<usize>) -> String {
        let mut changes = Vec::new();
        let i = self.selected.col;
        for list in self
            .names
            .iter()
            .chain(self.series.iter().map(|r| &r.entries))
        {
            let cell = list[i].clone();
            if let Some(j) = to {
                let other = list[j].clone();
                changes.push((cell.clone(), s[other.clone()].into()));
                changes.push((other, s[cell].into()));
            } else {
                let del = if i == 0 {
                    cell.start..list[1].start
                } else {
                    list[i - 1].end..cell.end
                };
                changes.push((del, String::new()));
            }
        }
        patches(s, changes)
    }
}
