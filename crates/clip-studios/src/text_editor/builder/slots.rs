//! Ranges share one occupancy view. Rack units are one-based and vertical.
//! Bytefield positions are implicit, so new boxes append in source order.
use super::*;
use regex::Regex;
struct Item {
    first: usize,
    size: usize,
    label: String,
    line: Range<usize>,
    name: Range<usize>,
    position: Option<Range<usize>>,
}
pub(super) struct Slots {
    format: Format,
    items: Vec<Item>,
    columns: usize,
    limit: usize,
    at: usize,
    selected: Option<usize>,
    name: String,
    size: usize,
}
impl Item {
    fn checked_end(&self, items: &[Self], capacity: usize) -> Result<usize, String> {
        let end = self.first.checked_add(self.size).ok_or("Invalid span")?;
        if self.size == 0 || end > capacity || items.len() >= 256 {
            return Err("Layout exceeds the unit or field limit.".into());
        }
        if items
            .iter()
            .any(|i| i.first < end && self.first < i.first + i.size)
        {
            return Err("Resolve overlapping ranges in Source first.".into());
        }
        Ok(end)
    }

    fn parse(
        format: Format,
        c: &regex::Captures<'_>,
        start: usize,
        range: Range<usize>,
        next: usize,
    ) -> Result<Self, String> {
        use Format::*;
        let number = |i| {
            c.get(i)
                .map(|m: regex::Match<'_>| m.as_str().parse::<usize>().unwrap_or(usize::MAX))
        };
        let span = |i| {
            let m = c.get(i).unwrap();
            start + m.start()..start + m.end()
        };
        let (first, size, label, position) = match format {
            Rackdiag => (
                number(1)
                    .unwrap()
                    .checked_sub(1)
                    .ok_or("Rack units begin at 1")?,
                number(3).unwrap_or(1),
                2,
                Some(span(1)),
            ),
            Packetdiag => {
                let first = number(1).unwrap();
                let last = number(2).unwrap_or(first);
                (
                    first,
                    last.checked_sub(first)
                        .and_then(|n| n.checked_add(1))
                        .ok_or("Invalid bit range")?,
                    3,
                    Some(span(1).start..span(if number(2).is_some() { 2 } else { 1 }).end),
                )
            }
            _ => (next, number(2).unwrap_or(1), 1, None),
        };
        Ok(Self {
            first,
            size,
            label: c[label].trim().into(),
            line: range,
            name: span(label),
            position,
        })
    }
}
impl Slots {
    pub fn parse(format: Format, s: &str) -> Result<Self, String> {
        use Format::*;
        let (pattern, unit, default) = match format {
            Rackdiag => (
                r"^(\d+):\s*([^\[;]+?)\s*(?:\[(?:(\d+)U)?.*\])?;$",
                r"^\s*(\d+)U;",
                42,
            ),
            Packetdiag => (
                r"^(\d+)(?:-(\d+))?:\s*([^\[;]+?)\s*(?:\[.*\])?;$",
                r"^\s*colwidth\s*=\s*(\d+);",
                32,
            ),
            _ => (
                r#"^\(draw-box "([^"]*)"(?:.*:span\s+(\d+)[^)]*)?\)$"#,
                r"^\(def boxes-per-row (\d+)\)",
                16,
            ),
        };
        let count = Regex::new(&format!("(?m){unit}"))
            .unwrap()
            .captures(s)
            .map_or(default, |c| c[1].parse().unwrap_or(0usize));
        if !(1..=128).contains(&count) {
            return Err("Layout needs 1 to 128 columns or units.".into());
        }
        let columns = if format == Rackdiag { 1 } else { count };
        let mut at = match format {
            Rackdiag => s.rfind('}').and_then(|i| s[..i].rfind('}')),
            Packetdiag => s.rfind('}'),
            _ => Some(s.find("(draw-bottom").unwrap_or(s.len())),
        }
        .ok_or("Missing closing brace")?;
        if format == Rackdiag && s.matches("rack {").count() != 1 {
            return Err("The rack editor needs one rack block.".into());
        }
        let regex = Regex::new(pattern).unwrap();
        let mut items = vec![];
        let mut next = 0usize;
        for (line, start, range) in statements(&s[..at]) {
            if format == Bytefield
                && line.starts_with("(draw-")
                && !line.starts_with("(draw-column-headers")
                && !line.starts_with("(draw-box ")
            {
                at = range.start;
                break;
            }
            let Some(c) = regex.captures(line) else {
                if line.starts_with("(draw-box")
                    || line.starts_with(|c: char| c.is_ascii_digit()) && line.contains(':')
                {
                    return Err("The layout contains a range that needs Source editing.".into());
                }
                continue;
            };
            let item = Item::parse(format, &c, start, range, next)?;
            let capacity = if format == Rackdiag { count } else { 1024 };
            next = item.checked_end(&items, capacity)?;
            items.push(item);
        }
        let last = items
            .iter()
            .map(|i| i.first + i.size)
            .max()
            .unwrap_or_default();
        let limit = if format == Rackdiag {
            count
        } else {
            ((last / columns + 1) * columns).min(1024)
        };
        Ok(Self {
            format,
            items,
            columns,
            limit,
            at,
            selected: None,
            name: String::new(),
            size: 1,
        })
    }

    fn available_span(&self, first: usize) -> Option<usize> {
        if self.selected.is_none() && !plain(&self.name) {
            return None;
        }

        let size = self.selected.map_or(self.size, |i| self.items[i].size);
        let end = first + size;
        if end > self.limit
            || self
                .items
                .iter()
                .enumerate()
                .any(|(i, x)| Some(i) != self.selected && x.first < end && first < x.first + x.size)
        {
            return None;
        }
        Some(size)
    }

    fn place(&self, s: &str, first: usize) -> Option<String> {
        let size = self.available_span(first)?;
        let end = first + size;
        let range = if self.format == Format::Rackdiag {
            (first + 1).to_string()
        } else if size == 1 {
            first.to_string()
        } else {
            format!("{first}-{}", end - 1)
        };
        if let Some(i) = self.selected {
            return Some(replace(s, self.items[i].position.clone()?, &range));
        }
        let label = self.name.trim();
        let text = match self.format {
            Format::Rackdiag => format!("    {range}: {label} [{size}U];"),
            Format::Bytefield => format!("(draw-box \"{label}\" {{:span {size}}})"),
            _ => format!("  {range}: {label};"),
        };
        Some(insert(s, self.at, &text))
    }

    pub fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette) -> Option<String> {
        let mut edit = None;
        let rack = self.format == Format::Rackdiag;
        let bytes = self.format == Format::Bytefield;
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(self.selected.is_none(), "New")
                .clicked()
            {
                self.selected = None;
                self.name.clear();
            }
            field(
                ui,
                &mut self.name,
                if rack { "Equipment" } else { "Field name" },
                144.,
            );
            if let Some(i) = self.selected {
                let item = &self.items[i];
                if action(ui, p, "Rename", plain(&self.name)) {
                    edit = Some(replace(s, item.name.clone(), &self.name));
                }
                if ui
                    .add(ButtonRole::Destructive.button("Remove", p).compact())
                    .clicked()
                {
                    edit = Some(replace(s, item.line.clone(), ""));
                }
            } else {
                ui.label("Span");
                ui.add(
                    egui::DragValue::new(&mut self.size)
                        .range(1..=if rack { self.limit } else { self.columns }),
                );
                if bytes && action(ui, p, "Append", plain(&self.name)) {
                    edit = self.place(s, self.items.last().map_or(0, |x| x.first + x.size));
                }
            }
        });
        ui.small(if bytes{"Select a header field to edit it. Boxes append before the payload."}else{"Select a field to rename it or move it into a gap. Click empty space to place a new field."});
        edit.or_else(|| self.grid(ui, s, p))
    }

    // Rack units grow up from the base. Bit ranges grow right and wrap.
    fn block(
        &self,
        rect: Rect,
        pos: usize,
        item: Option<usize>,
        width: f32,
        height: f32,
    ) -> (Rect, usize) {
        let len = item.map_or(1, |i| self.items[i].first + self.items[i].size - pos);
        let (x, y, w, h, n) = if self.format == Format::Rackdiag {
            (0, self.limit - pos - len, 1, len, len)
        } else {
            let x = pos % self.columns;
            let n = len.min(self.columns - x);
            (x, pos / self.columns, n, 1, n)
        };
        let origin = rect.min + vec2(x as f32 * width, y as f32 * height);
        (
            Rect::from_min_size(origin, vec2(w as f32 * width, h as f32 * height)).shrink(1.),
            n,
        )
    }

    fn gap(&self, ui: &Ui, s: &str, pos: usize, response: &egui::Response) -> Option<String> {
        let Some(span) = self.available_span(pos) else {
            response
                .clone()
                .on_hover_text("Enter a plain name and choose enough free space.");
            return None;
        };
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        let first = pos + usize::from(self.format == Format::Rackdiag);
        let last = first + span - 1;
        response
            .clone()
            .on_hover_text(format!("{}  ·  {first}–{last}", self.name));
        if response.clicked() {
            self.place(s, pos)
        } else {
            None
        }
    }
    fn grid(&mut self, ui: &mut Ui, s: &str, p: &AppPalette) -> Option<String> {
        let rack = self.format == Format::Rackdiag;
        let bytes = self.format == Format::Bytefield;
        let mut edit = None;
        let width = (ui.available_width() / self.columns as f32).max(22.);
        let height = if rack { 28. } else { 64. };
        let accent = crate::hex_to_c32(&p.harmonies.base);
        let fg = ui.visuals().text_color();
        egui::ScrollArea::horizontal()
            .id_salt("slots")
            .show(ui, |ui| {
                let (rect, response) = ui.allocate_exact_size(
                    vec2(
                        width * self.columns as f32,
                        height * self.limit.div_ceil(self.columns) as f32,
                    ),
                    Sense::click(),
                );
                let paint = ui.painter_at(rect);
                let mut pos = 0;
                while pos < self.limit {
                    let item = self
                        .items
                        .iter()
                        .position(|x| pos >= x.first && pos < x.first + x.size);
                    let (r, n) = self.block(rect, pos, item, width, height);
                    let hover = response.hover_pos().is_some_and(|pt| r.contains(pt));
                    let selected = item.is_some() && self.selected == item;
                    let color = if item.is_some() {
                        accent.gamma_multiply(if selected { 0.4 } else { 0.18 })
                    } else {
                        ui.visuals().faint_bg_color
                    };
                    paint.rect_filled(r, 4., color);
                    if hover || selected {
                        paint.rect_stroke(r, 4., Stroke::new(1.5, accent), StrokeKind::Inside);
                    }
                    let number = pos + usize::from(rack);
                    paint.text(
                        r.min + vec2(3., 3.),
                        Align2::LEFT_TOP,
                        number,
                        FontId::monospace(10.),
                        fg,
                    );
                    if let Some(i) = item {
                        let label = &self.items[i].label;
                        paint.with_clip_rect(r).text(
                            r.center(),
                            Align2::CENTER_CENTER,
                            label,
                            FontId::proportional(13.),
                            fg,
                        );
                        if hover {
                            response.clone().on_hover_text(label);
                            if response.clicked() {
                                self.selected = Some(i);
                                self.name = label.clone();
                            }
                        }
                    } else if hover && !bytes {
                        edit = self.gap(ui, s, pos, &response);
                    }
                    pos += n;
                }
            });
        edit
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_available_gap_roundtrips() {
        for (f, s, pos) in [
            (
                Format::Packetdiag,
                include_str!("../../../../../docs/examples/diagrams/header.packetdiag"),
                64,
            ),
            (
                Format::Rackdiag,
                include_str!("../../../../../docs/examples/diagrams/server.rackdiag"),
                1,
            ),
            (
                Format::Bytefield,
                include_str!("../../../../../docs/examples/diagrams/packet.bytefield"),
                8,
            ),
        ] {
            let mut layout = Slots::parse(f, s).unwrap();
            if f == Format::Rackdiag {
                let area = Rect::from_min_size(egui::Pos2::ZERO, vec2(200., 336.));
                assert!(
                    layout.block(area, 0, Some(0), 200., 28.).0.top()
                        > layout.block(area, 11, None, 200., 28.).0.bottom()
                );
            }
            layout.name = "Extra".into();
            assert!(layout.place(s, 0).is_none());
            let edited = layout.place(s, pos).unwrap();
            let next = Slots::parse(f, &edited).unwrap();
            assert_eq!(next.items.last().unwrap().first, pos);
            super::super::tests::render(f, &edited);
        }
    }
}
