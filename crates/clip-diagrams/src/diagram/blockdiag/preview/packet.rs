//! PacketDiag scales, packed bit ranges and row continuations.
use super::*;
use std::ops::Range;

const BIT: i32 = 24;
const LEFT: i32 = 64;
const TOP: i32 = 80;
const BITS: i32 = 16_384;

struct Layout {
    columns: i32,
    height: i32,
    size: i32,
    interval: Option<i32>,
    rtl: bool,
}

impl Layout {
    fn set(&mut self, name: &str, val: &str) -> Option<()> {
        match name {
            "colwidth" => self.columns = number(val, 1, 256)?,
            "node_height" => self.height = number(val, 16, 512)?,
            "default_fontsize" => self.size = number(val, 6, 24)?,
            "scale_interval" => self.interval = Some(number(val, 1, 256)?),
            "scale_direction" => {
                self.rtl = match val {
                    "rtl" | "right_to_left" => true,
                    "ltr" | "left_to_right" => false,
                    _ => return None,
                }
            }
            _ => return None,
        }
        Some(())
    }

    fn scale(&self, paper: &mut Paper, columns: i32) -> Option<()> {
        let step = self.interval.map_or(columns, |n| 2 * n);
        for i in 0..=columns {
            let x = LEFT + i * BIT;
            let y = TOP - if 4 * i % columns == 0 { 32 } else { 16 };
            paper.line((x, y), (x, TOP), "none")?;
            if i * 2 % step == 0 {
                let label = if self.rtl { columns - i } else { i };
                paper.text(
                    Box2 {
                        x: x - 32,
                        y: y - 24,
                        w: 64,
                        h: 24,
                    },
                    &label.to_string(),
                )?;
            }
        }
        Some(())
    }

    fn place<'a>(&self, field: Field<'a>, parts: &mut Vec<Part<'a>>) -> Option<()> {
        let mut bit = field.bits.start;
        while bit < field.bits.end {
            let offset = bit % self.columns;
            let w = (self.columns - offset).min(field.bits.end - bit);
            if field.height > 1 && w != field.bits.end - field.bits.start {
                return None; // Multi-row fields crossing a boundary need the full split algorithm.
            }
            let x = if self.rtl {
                self.columns - offset - w
            } else {
                offset
            };
            let y = bit / self.columns;
            let h = field.height;
            if y + h > 256
                || parts.len() >= 512
                || parts
                    .iter()
                    .any(|tile| tile.cells.overlaps(Box2 { x, y, w, h }))
            {
                return None;
            }
            let (before, after) = (bit != field.bits.start, bit + w != field.bits.end);
            parts.push(Part {
                cells: Box2 { x, y, w, h },
                fill: field.fill,
                label: field.label,
                rotation: field.rotation,
                left: if self.rtl { after } else { before },
                right: if self.rtl { before } else { after },
            });
            bit += w;
        }
        Some(())
    }
}

struct Part<'a> {
    cells: Box2,
    fill: &'a str,
    label: &'a str,
    rotation: i32,
    left: bool,
    right: bool,
}

impl Part<'_> {
    fn paint(&self, paper: &mut Paper, height: i32) -> Option<()> {
        let x = LEFT + self.cells.x * BIT;
        let y = TOP + self.cells.y * height;
        let area = Box2 {
            x,
            y,
            w: self.cells.w * BIT,
            h: self.cells.h * height,
        };
        let (right, bottom) = (x + area.w, y + area.h);
        let dash = |open| if open { "4" } else { "none" };
        paper.rect(area, self.fill, self.fill)?;
        paper.line((x, y), (right, y), "none")?;
        paper.line((right, y), (right, bottom), dash(self.right))?;
        paper.line((right, bottom), (x, bottom), "none")?;
        paper.line((x, bottom), (x, y), dash(self.left))?;
        if self.rotation == 0 {
            return paper.fitted(area, self.label, "");
        }
        let (x, y, w, h) = match self.rotation {
            90 => (right, y, area.h, area.w),
            180 => (right, bottom, area.w, area.h),
            270 => (x, bottom, area.h, area.w),
            _ => return None,
        };
        use std::fmt::Write;
        write!(
            paper.svg,
            r#"<g transform="rotate({},{x},{y})">"#,
            self.rotation
        )
        .ok()?;
        paper.text(Box2 { x, y, w, h }, self.label)?;
        paper.svg.push_str("</g>");
        Some(())
    }
}

struct Field<'a> {
    bits: Range<i32>,
    height: i32,
    rotation: i32,
    fill: &'a str,
    label: &'a str,
}

fn bit_range(position: Option<&str>, next: i32) -> Option<Range<i32>> {
    let Some(raw) = position else {
        return (next < BITS).then_some(next..next + 1);
    };
    let (first, last) = raw.split_once('-').unwrap_or((raw, raw));
    let start = number(first.trim_end(), 0, BITS - 1)?;
    Some(start..number(last.trim_start(), start, BITS - 1)? + 1)
}

fn field<'a>(s: &'a str, entry: &Entry, next: i32) -> Option<Field<'a>> {
    let (position, label) = slot(s, entry)?;
    let mut bits = bit_range(position, next)?;
    let mut fill = "white";
    let mut height = 1;
    let mut rotation = 0;
    for (key, v) in options(s, entry)? {
        match key {
            "len" => bits.end = bits.start + number(v?, 1, BITS)?,
            "height" | "colheight" => height = number(v?, 1, 128)?,
            "rotate" => rotation = number(v?, 0, 270)?,
            "color" => fill = color(v?)?,
            _ => return None,
        }
    }
    (bits.end <= BITS).then_some(Field {
        bits,
        fill,
        label,
        height,
        rotation,
    })
}

pub(super) fn draw(s: &str, doc: &Document) -> Option<String> {
    if doc.sections.len() != 1 {
        return None;
    }
    let mut layout = Layout {
        columns: 16,
        height: 40,
        size: 11,
        interval: None,
        rtl: false,
    };
    let mut fields = Vec::new();
    let mut next = 0;
    for entry in &doc.entries {
        if let Some((key, val)) = assignment(s, entry) {
            layout.set(key, val)?;
        } else {
            let field = field(s, entry, next)?;
            next = field.bits.end;
            fields.push(field);
        }
    }
    let mut parts = Vec::new();
    for field in fields {
        layout.place(field, &mut parts)?;
    }
    let columns = parts.iter().map(|p| p.cells.x + p.cells.w).max()?;
    let rows = parts.iter().map(|p| p.cells.y + p.cells.h).max()?;
    let mut paper = Paper::new(layout.size)?;
    layout.scale(&mut paper, columns)?;
    for part in parts {
        part.paint(&mut paper, layout.height)?;
    }
    paper.finish(2 * LEFT + columns * BIT, TOP + rows * layout.height + 40)
}
