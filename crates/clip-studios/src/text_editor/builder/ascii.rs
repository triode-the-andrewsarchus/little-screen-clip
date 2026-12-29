//! Character drawings edit cells in the original source. Keep styling
//! tokens, wrappers, untouched rows and line terminators byte-for-byte.
use super::*;
use egui::{Color32, Pos2, Response};
use std::collections::BTreeMap;

mod connect;
mod controls;
mod pen;
mod selection;
mod sheet;
#[cfg(test)]
mod tests;
use pen::{Route, Symbols};
use selection::{Area, Plan};

type Cell = (usize, usize);
type Stamp = BTreeMap<Cell, char>;
const COLS: usize = little_clip_core::diagram::GRID_AXIS_LIMIT;
const ROWS: usize = little_clip_core::diagram::GRID_AXIS_LIMIT;
const GRID_LIMIT: &str =
    "Draw within 256 columns and 32,768 cells. Ditaa allows 128 rows and other grids allow 256.";

#[derive(Default, PartialEq, Clone, Copy, Debug)]
enum Tool {
    #[default]
    Select,
    Box,
    Arrow,
    Line,
    Text,
    Erase,
}
#[derive(Default)]
pub(super) struct Tools {
    tool: Tool,
    text: String,
    drag: Option<Drag>,
    selected: Option<Area>,
    link: Option<Cell>,
    level: i8,
    fit: Option<(Vec2, f32)>,
    copy: bool,
    cells_only: bool,
    replace: bool,
    rounded: bool,
    route: Route,
    dashed: bool,
    tint: Option<usize>,
    shape: usize,
    note: Option<String>,
    rename: Option<Area>,
    focus_label: bool,
    reveal: Option<Cell>,
}
#[derive(Clone, Copy, Debug)]
enum Drag {
    Draw(Cell),
    Marquee(Cell),
    Move(Area, Cell, bool),
    Resize(Area),
    Endpoint(Cell),
}

pub(super) struct Grid {
    format: Format,
    body: Range<usize>,
    rows: Vec<Vec<char>>,
    width: usize,
    symbols: Symbols,
    boxes: Vec<Area>,
    links: Vec<connect::Run>,
    fills: Vec<(Area, Color32)>,
}
fn content(format: Format, s: &str) -> Result<Range<usize>, String> {
    let start = s.len() - s.trim_start_matches('\u{feff}').len();
    if format != Format::Ditaa || !s[start..].trim_start().starts_with("@startditaa") {
        return Ok(start..s.len());
    }
    let mut lines = statements(s).filter(|(line, _, _)| !line.is_empty());
    let header = lines.next().unwrap().2;
    let Some(("@endditaa", _, last)) = lines.last() else {
        return Err("Close the Ditaa block with @endditaa before drawing.".into());
    };
    Ok(header.end..last.start)
}

impl Grid {
    pub fn parse(format: Format, s: &str) -> Result<Self, String> {
        let body = content(format, s)?;
        let data = &s[body.clone()];
        let rows: Vec<Vec<char>> = data.lines().map(|l| l.chars().collect()).collect();
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        if !little_clip_core::diagram::fits_character_grid(format, width, rows.len()) {
            return Err(GRID_LIMIT.into());
        }
        if data.contains('\t') {
            return Err("Expand tabs to spaces before drawing.".into());
        }
        let symbols = if format == Format::Ditaa {
            Symbols::Ditaa
        } else if format == Format::Goat
            && data.chars().any(|c| ('\u{2500}'..='\u{257f}').contains(&c))
        {
            Symbols::Unicode
        } else {
            Symbols::Ascii
        };
        let mut grid = Self {
            format,
            body,
            rows,
            width,
            symbols,
            boxes: vec![],
            links: vec![],
            fills: vec![],
        };
        grid.boxes = grid.enclosures();
        grid.links = grid.connections();
        if format == Format::Ditaa {
            grid.fills = grid
                .boxes
                .iter()
                .filter_map(|&a| {
                    let (i, _) = grid.token(a, &pen::TINTS)?;
                    Some((a, Color32::from_hex(pen::COLORS[i]).ok()?))
                })
                .collect();
        }
        Ok(grid)
    }
    fn at(&self, (x, y): Cell) -> char {
        self.rows
            .get(y)
            .and_then(|r| r.get(x))
            .copied()
            .unwrap_or(' ')
    }
    fn apply(&self, s: &str, stamp: &Stamp) -> String {
        let mut rows: Vec<_> = s[self.body.clone()]
            .split_inclusive('\n')
            .map(str::to_owned)
            .collect();
        let nl = newline(s);
        let mut updates = BTreeMap::new();
        for (&(x, y), &ch) in stamp {
            if ch == ' ' && self.rows.get(y).is_none_or(|row| row.len() <= x) {
                continue;
            }
            let row = updates
                .entry(y)
                .or_insert_with(|| self.rows.get(y).cloned().unwrap_or_default());
            row.resize(row.len().max(x + 1), ' ');
            row[x] = ch;
        }
        let Some(&last) = updates.keys().next_back() else {
            return s.to_owned();
        };
        while rows.len() <= last {
            if let Some(row) = rows.last_mut()
                && !row.ends_with('\n')
            {
                row.push_str(nl);
            }
            rows.push(nl.into());
        }
        for (y, row) in updates {
            let end = if rows[y].ends_with("\r\n") {
                "\r\n"
            } else if rows[y].ends_with('\n') {
                "\n"
            } else {
                ""
            };
            rows[y] = row.into_iter().collect::<String>() + end;
        }
        replace(s, self.body.clone(), &rows.concat())
    }
}
