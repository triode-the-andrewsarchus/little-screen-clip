//! A linear Bytefield program. Numeric cells retain their source radix.
//! Only literal label and style arguments accept property edits.
use super::*;
mod forms;
mod patch;
use forms::{Attrs, Styles};

#[derive(Default)]
pub(super) struct Stream {
    pub headers: Option<Span>,
    pub width_expr: Option<Span>,
    pub bottom: Option<Span>,
    pub insert: usize,
    pub margin: usize,
}

pub(super) struct Cell {
    pub label: String,
    pub token: Span,
    pub value: Span,
    pub numeric: bool,
}

pub(super) struct Field {
    pub origin: usize,
    pub gap: bool,
    pub series: bool,
    pub cells: Vec<Cell>,
    pub attrs: Attrs,
    pub min: usize,
    pub vector: Option<Span>,
}

pub(super) fn count(raw: &str) -> Change<usize> {
    raw.parse::<usize>()
        .ok()
        .filter(|&n| n > 0 && n <= MAX_COLUMNS)
        .ok_or("Use a literal width between 1 and 128.")
}

fn literal(s: &str) -> Option<u64> {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        s.parse().ok()
    }
}

impl Cell {
    fn read(s: &str, token: Span, size: usize) -> Change<Self> {
        let mut value = token.clone();
        if s[token.clone()].starts_with('(') {
            let parts = forms::contents(s, &token)?;
            if parts.len() < 2 || &s[parts[0].clone()] != "text" {
                return Err("Use Source for a dynamically generated field.");
            }
            value = parts[1].clone();
        }
        let raw = &s[value.clone()];
        let numeric = literal(raw);
        let label = if let Some(n) = numeric {
            format!("{n:0w$x}", w = (size * 2).min(32))
        } else if raw == "nil" || raw.is_empty() {
            String::new()
        } else {
            let text: String = serde_json::from_str(raw)
                .map_err(|_| "Use a literal string, numeric byte, text label or nil.")?;
            text.replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&amp;", "&")
        };
        Ok(Self {
            label,
            token,
            value,
            numeric: numeric.is_some(),
        })
    }
}

impl Field {
    fn read(s: &str, form: &Span, call: &[Span], styles: &Styles) -> Change<Self> {
        let op = &s[call[0].clone()];
        let series = matches!(op, "draw-related-boxes" | "draw-boxes");
        let gap = op == "draw-gap";
        if call.len() > 3 || (!gap && call.len() < 2) {
            return Err("Check the label and style arguments of the field.");
        }
        let attrs = Attrs::read(s, call.get(2), styles)?;
        let min = attrs
            .label_min
            .as_ref()
            .map_or(Ok(8), |r| count(&s[r.clone()]))?;
        let size = attrs.size(s)?;
        let pos = form.end - 1;
        let token = call.get(1).cloned().unwrap_or(pos..pos);
        let (cells, vector) = if series {
            (Self::run(s, &token, size)?, Some(token))
        } else {
            (vec![Cell::read(s, token, size)?], None)
        };
        Ok(Self {
            origin: 0,
            gap,
            series,
            cells,
            attrs,
            min,
            vector,
        })
    }

    fn run(s: &str, token: &Span, size: usize) -> Change<Vec<Cell>> {
        if !s[token.clone()].starts_with('[') || size != 1 {
            return Err("Use a vector of individual byte literals for a related run.");
        }
        let tokens = forms::contents(s, token)?;
        if tokens.is_empty() {
            return Err("Add a literal to the empty run in Source.");
        }
        tokens
            .into_iter()
            .map(|value| Cell::read(s, value, 1))
            .collect()
    }

    /// A full gap completes the current row. A label which does not fit
    /// occupies the next row. Reserve one further row for the slanted break.
    pub fn gap_size(&self, first: usize, columns: usize, labeled: bool) -> usize {
        let remaining = first.next_multiple_of(columns) - first;
        let label_row = if labeled && remaining < self.min {
            columns
        } else {
            0
        };
        remaining + label_row + columns
    }
    fn place(&self, s: &str, first: usize, columns: usize) -> Change<Place> {
        let size = if self.gap {
            self.gap_size(first, columns, !self.cells[0].label.is_empty())
        } else if self.series {
            self.cells.len()
        } else {
            let n = self.attrs.size(s)?;
            if first % columns + n > columns {
                return Err(
                    "A Bytefield box must fit on one row. Adjust the preceding spans in Source.",
                );
            }
            n
        };
        if first + size > MAX_CELLS {
            return Err("This layout exceeds 4096 cells.");
        }
        Ok(Place {
            first,
            size,
            track: 0,
        })
    }
}

#[derive(Default)]
struct Reader {
    styles: Styles,
    stream: Stream,
    track: Track,
    items: Vec<Item>,
    after: usize,
    origin: usize,
}

impl Reader {
    fn definition(&mut self, s: &str, call: &[Span]) -> Change<()> {
        if call.len() != 3 {
            return Err("Use Source for dynamic definitions.");
        }
        let key = &s[call[1].clone()];
        let value = call[2].clone();
        match key {
            "boxes-per-row" => {
                if !self.items.is_empty() {
                    return Err("Edit layouts that change width between rows in Source.");
                }
                self.track.count = count(&s[value.clone()])?;
                self.track.count_span = Some(value);
            }
            "column-labels" => {
                let text = &s[value.clone()];
                if let Some(n) = text
                    .strip_prefix("(mapv #(number-as-hex % 2) (range ")
                    .and_then(|n| n.strip_suffix("))"))
                {
                    count(n)?;
                    self.stream.width_expr = Some(value.end - n.len() - 2..value.end - 2);
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn field(&mut self, s: &str, span: Span, call: &[Span]) -> Change<()> {
        if self.items.len() >= 512 {
            return Err("Use up to 512 box and gap calls.");
        }
        let mut field = Field::read(s, &span, call, &self.styles)?;
        field.origin = self.origin;
        let place = field.place(s, self.after, self.track.count)?;
        let label = if field.series {
            units(place.size, "byte")
        } else {
            field.cells[0].label.clone()
        };
        let fill = field.attrs.fill.as_ref().map_or_else(
            || field.attrs.inherited.clone(),
            |r| blocks::value(s, r.clone()).into(),
        );
        self.after = place.end();
        if field.gap {
            self.origin = self.after;
        }
        self.items.push(Item {
            place,
            span,
            label,
            fill,
            binding: Binding::Stream(field),
        });
        Ok(())
    }
    fn read(&mut self, s: &str, span: Span) -> Change<()> {
        let call = forms::contents(s, &span)?;
        let op = &s[call.first().ok_or("Empty Bytefield form.")?.clone()];
        if self.items.is_empty() && op.starts_with("draw-") && op != "draw-column-headers" {
            self.stream.margin = span.start;
        }
        match op {
            "def" => self.definition(s, &call)?,
            "defattrs" if call.len() == 3 => {
                let attrs = Attrs::read(s, call.get(2), &self.styles)?;
                self.styles.insert(s[call[1].clone()].into(), attrs);
            }
            "draw-box" | "draw-related-boxes" | "draw-boxes" | "draw-gap" => {
                self.field(s, span, &call)?
            }
            "draw-column-headers" => self.stream.headers = Some(span),
            "draw-bottom" => self.stream.bottom = Some(span),
            _ => return Err("Use Source for custom Bytefield drawing functions."),
        }
        Ok(())
    }
}

pub(super) fn read(s: &str) -> Result<Book, String> {
    let mut reader = Reader::default();
    reader.track.count = 16;
    reader.stream.margin = s.len();
    for form in forms::all(s)? {
        reader.read(s, form)?;
    }
    let mut stream = reader.stream;
    stream.insert = stream
        .bottom
        .as_ref()
        .filter(|r| {
            reader
                .items
                .last()
                .is_none_or(|item| r.start > item.span.end)
        })
        .map_or(s.len(), |r| r.start);
    Ok(Book {
        format: Format::Bytefield,
        tracks: vec![reader.track],
        items: reader.items,
        source: Source::Stream(stream),
    })
}
