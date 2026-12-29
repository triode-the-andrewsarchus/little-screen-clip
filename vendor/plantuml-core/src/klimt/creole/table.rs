//! Shared layout for Creole legend cells and map fields. Keep text as a
//! normal Creole block so links, emphasis, sprites and inline colors survive.

use super::display::Display;
use crate::klimt::color::HColor;
use crate::klimt::drawing::ugraphic::{UGraphic, URectangle, UTranslate};
use crate::klimt::font::{Dimension, StringBounder};
use crate::klimt::geom::HorizontalAlignment;
use crate::klimt::shape::{InnerRect, TextBlock, VerticalBlock};
use crate::skin::SkinParam;
use crate::style::{PName, Style};
use std::rc::Rc;

const PAD_X: f64 = 6.0;
const PAD_Y: f64 = 3.0;

struct Cell {
    text: Rc<dyn TextBlock>,
    background: HColor,
}

impl Cell {
    fn new(text: &str, color: HColor, style: &Style, skin: &SkinParam) -> Self {
        let mut font = style.font_configuration(None);
        if !color.is_transparent() && color.is_dark() && font.color().is_dark() {
            font = font.change_color(HColor::WHITE);
        }
        let display = Display::with_newlines(Some(text));
        let text =
            display.create_simple_block(&font, HorizontalAlignment::Left, &skin.skin_simple());
        Self {
            text,
            background: color,
        }
    }
}

struct Row {
    key: Option<String>,
    cells: Vec<Cell>,
}

struct Table {
    rows: Vec<Row>,
    line: HColor,
}

impl Table {
    fn block(rows: Vec<Row>, style: &Style) -> Rc<dyn TextBlock> {
        Rc::new(Self {
            rows,
            line: style.value(PName::LineColor).as_color(),
        })
    }

    fn sizes(&self, sb: &dyn StringBounder) -> (Vec<f64>, Vec<f64>) {
        let mut widths = Vec::<f64>::new();
        let mut heights = vec![0.0_f64; self.rows.len()];
        for (y, row) in self.rows.iter().enumerate() {
            if row.cells.len() > widths.len() {
                widths.resize(row.cells.len(), 0.0);
            }
            for (x, cell) in row.cells.iter().enumerate() {
                let d = cell.text.calculate_dimension(sb);
                widths[x] = widths[x].max(d.width + PAD_X * 2.0);
                heights[y] = heights[y].max(d.height + PAD_Y * 2.0);
            }
        }
        (widths, heights)
    }
}

impl TextBlock for Table {
    fn calculate_dimension(&self, sb: &dyn StringBounder) -> Dimension {
        let (w, h) = self.sizes(sb);
        Dimension::new(w.iter().sum(), h.iter().sum())
    }

    fn inner_position(&self, member: &str, sb: &dyn StringBounder) -> Option<InnerRect> {
        let index = self
            .rows
            .iter()
            .position(|r| r.key.as_deref() == Some(member))?;
        let (w, h) = self.sizes(sb);
        Some((0.0, h[..index].iter().sum(), w.iter().sum(), h[index]))
    }

    fn draw(&self, ug: &UGraphic) {
        let (widths, heights) = self.sizes(ug.string_bounder());
        let width = widths.iter().sum::<f64>();
        let mut y = 0.0;
        for (row, height) in self.rows.iter().zip(heights) {
            let mut x = 0.0;
            for (col, cell) in row.cells.iter().enumerate() {
                let w = if col + 1 == row.cells.len() {
                    width - x
                } else {
                    widths[col]
                };
                let at = ug.apply_translate(UTranslate::new(x, y));
                at.apply_color(self.line.clone())
                    .apply_back_color(cell.background.clone())
                    .draw(URectangle::build(w, height));
                let size = cell.text.calculate_dimension(ug.string_bounder());
                cell.text.draw(
                    &at.apply_translate(UTranslate::new(PAD_X, (height - size.height) / 2.0)),
                );
                x += w;
            }
            y += height;
        }
    }
}

pub(crate) fn map(
    entries: &[(String, String)],
    style: &Style,
    skin: &SkinParam,
) -> Rc<dyn TextBlock> {
    let rows = entries
        .iter()
        .map(|(key, value)| {
            let value = if value == "\0" { "" } else { value };
            Row {
                key: Some(key.clone()),
                cells: [key.as_str(), value]
                    .into_iter()
                    .map(|s| Cell::new(s, HColor::TRANSPARENT, style, skin))
                    .collect(),
            }
        })
        .collect();
    Table::block(rows, style)
}

/// A background may be attached to the whole row or an individual cell.
/// An unrecognized tag is still content and must not disappear.
fn color_tag(text: &str) -> Option<(HColor, &str)> {
    let (tag, rest) = text.strip_prefix("<#")?.split_once('>')?;
    let color = tag.split(',').next()?;
    Some((HColor::parse(&format!("#{color}"))?, rest))
}

fn legend_row(text: &str, style: &Style, skin: &SkinParam) -> Option<Row> {
    let text = text.trim();
    let (base, text) = color_tag(text).unwrap_or((HColor::TRANSPARENT, text));
    let body = text.strip_prefix('|')?.strip_suffix('|')?;
    let cells = body
        .split('|')
        .map(|s| {
            let s = s.trim();
            let (color, label) = color_tag(s).unwrap_or_else(|| (base.clone(), s));
            let text = label.trim();
            if let Some(heading) = text.strip_prefix('=') {
                Cell::new(&format!("**{}**", heading.trim()), color, style, skin)
            } else {
                Cell::new(text, color, style, skin)
            }
        })
        .collect();
    Some(Row { key: None, cells })
}

pub(crate) fn legend(
    display: &Display,
    style: &Style,
    skin: &SkinParam,
) -> Option<Rc<dyn TextBlock>> {
    if !display
        .lines()
        .iter()
        .any(|line| line.text().trim().ends_with('|'))
    {
        return None;
    }
    let mut blocks = Vec::new();
    let mut rows = Vec::new();
    let mut start = 0;
    for i in 0..display.size() {
        if let Some(row) = legend_row(&display.text_at(i), style, skin) {
            if start < i {
                blocks.push(style.text_block(
                    &display.sub_list(start, i),
                    skin,
                    &style.wrap_width(),
                ));
            }
            rows.push(row);
            start = i + 1;
        } else if !rows.is_empty() {
            blocks.push(Table::block(std::mem::take(&mut rows), style));
        }
    }
    if start == 0 {
        return None;
    }
    if !rows.is_empty() {
        blocks.push(Table::block(rows, style));
    }
    if start < display.size() {
        blocks.push(style.text_block(
            &display.sub_list(start, display.size()),
            skin,
            &style.wrap_width(),
        ));
    }
    Some(style.bordered(Rc::new(VerticalBlock {
        blocks,
        alignment: style.horizontal_alignment(),
    })))
}
