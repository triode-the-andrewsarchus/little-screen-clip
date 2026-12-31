//! RackDiag unit numbering, equipment and per-rack descriptions.
use super::*;

struct Equipment<'a> {
    column: i32,
    columns: i32,
    unit: i32,
    height: i32,
    fill: &'a str,
    name: &'a str,
    details: String,
}

fn quantity(raw: &str, unit: &str) -> Option<String> {
    let s = raw.strip_suffix(unit)?;
    if !s.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    let value = s.parse::<f64>().ok()?;
    (value > 0.0 && value < 100_000.0).then(|| format!("{value:.1}{unit}"))
}

fn equipment<'a>(s: &'a str, entry: &Entry, next: i32) -> Option<Equipment<'a>> {
    let (position, name) = slot(s, entry)?;
    let unit = match position {
        Some(p) => number(p, 1, 128)?,
        None => next,
    };
    let mut fill = if name == "N/A" { "gray" } else { "white" };
    let (mut height, mut amps, mut mass) = (1, None, None);
    for (key, val) in options(s, entry)? {
        match (key, val) {
            ("color", Some(v)) => fill = color(v)?,
            ("height", Some(v)) => height = number(v, 1, 128)?,
            (k, None) if k.ends_with('U') => height = number(k.strip_suffix('U')?, 1, 128)?,
            (k, None) if k.ends_with('A') => amps = Some(quantity(k, "A")?),
            (k, None) if k.ends_with("kg") => mass = Some(quantity(k, "kg")?),
            _ => return None,
        }
    }
    let units = (height > 1).then(|| format!("{height}U"));
    let attrs = [units, amps, mass]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
    let details = if attrs.is_empty() {
        String::new()
    } else {
        format!("[{}]", attrs.join("/"))
    };
    Some(Equipment {
        column: 0,
        columns: 1,
        unit,
        height,
        fill,
        name,
        details,
    })
}

struct Rack<'a> {
    name: &'a str,
    units: i32,
    ascending: bool,
    devices: Vec<Equipment<'a>>,
}

impl<'a> Rack<'a> {
    fn read(s: &'a str, doc: &Document, index: usize) -> Option<Self> {
        let section = doc.sections.get(index)?;
        let heading = &section.heading;
        let mut name = "";
        if index != 0 {
            if section.parent != 0
                || heading.term(s, 0)? != "rack"
                || heading.append.is_some()
                || heading.terms.len() > 2
            {
                return None;
            }
            if let Some(r) = heading.terms.get(1) {
                name = literal(value(s, r.clone()))?;
            }
        }
        let mut rack = Self {
            name,
            units: 42,
            ascending: false,
            devices: Vec::new(),
        };
        for entry in doc.entries.iter().filter(|e| e.owner == index) {
            rack.insert(s, entry)?;
        }
        Some(rack)
    }

    /// Allocate the first free column in source order. Devices connected
    /// through a shared unit use the same horizontal subdivision, even
    /// when no single row houses the whole group.
    fn arrange(&mut self, width: i32) -> Option<i32> {
        let mut used = vec![0u16; self.units as usize];
        let mut starts = vec![0; self.units as usize];
        for device in &mut self.devices {
            let start = (device.unit - 1) as usize;
            let end = start + device.height as usize;
            let cells = used.get_mut(start..end)?;
            let taken = cells.iter().fold(0u16, |mask, v| mask | v);
            let column = taken.trailing_ones();
            let mask = 1u16.checked_shl(column)?;
            device.column = column as i32;
            for cell in cells {
                *cell |= mask;
            }
            let row = if self.ascending {
                start
            } else {
                self.units as usize - end
            };
            starts[row] = starts[row].max(device.column + 1);
        }
        self.devices.sort_by_key(|d| d.unit);
        let mut rest = self.devices.as_mut_slice();
        while let Some(first) = rest.first() {
            let mut end = first.unit + first.height;
            let mut columns = 1;
            let mut count = 0;
            for d in rest.iter() {
                if d.unit >= end {
                    break;
                }
                end = end.max(d.unit + d.height);
                columns = columns.max(d.column + 1);
                count += 1;
            }
            let (group, next) = rest.split_at_mut(count);
            for d in group {
                d.columns = columns;
            }
            rest = next;
        }
        // The reference divides the nominal width by the least common
        // multiple of row widths and rounds down to whole drawing units.
        (24..=width)
            .rev()
            .find(|w| starts.iter().all(|&n| n == 0 || w % n == 0))
    }

    fn insert(&mut self, s: &'a str, entry: &Entry) -> Option<()> {
        if entry.terms.len() == 1 && entry.append.is_none() {
            match entry.term(s, 0)? {
                "ascending" => self.ascending = true,
                height => self.units = number(height.strip_suffix('U')?, 1, 128)?,
            }
        } else if let Some((key, val)) = assignment(s, entry) {
            match key {
                "description" => self.name = val,
                "rackheight" if entry.owner == 0 => self.units = number(val, 1, 128)?,
                _ => return None,
            }
        } else {
            let next = self.devices.last().map_or(1, |d| d.unit + d.height);
            self.devices.push(equipment(s, entry, next)?);
        }
        Some(())
    }

    fn header(&self, paper: &Paper) -> Option<i32> {
        if self.name.is_empty() {
            return Some(0);
        }
        Some(paper.measure(self.name)?.1 + paper.measure(&format!("[{}U]", self.units))?.1 + 10)
    }

    fn paint(&self, paper: &mut Paper, frame: Box2, step: i32) -> Option<()> {
        let Box2 { x, y, w, .. } = frame;
        paper.rect(frame, "white", "black")?;
        if !self.name.is_empty() {
            let h = self.header(paper)?;
            paper.pair(
                Box2 { x, y: y - h, w, h },
                self.name,
                &format!("[{}U]", self.units),
            )?;
        }
        let at = |unit, height| {
            let row = if self.ascending {
                unit - 1
            } else {
                self.units + 1 - unit - height
            };
            y + row * step
        };
        for unit in 1..=self.units {
            let text = unit.to_string();
            let width = paper.measure(&text)?.0;
            paper.text(
                Box2 {
                    x: x - 8 - width,
                    y: at(unit, 1),
                    w: width,
                    h: step,
                },
                &text,
            )?;
        }
        for item in &self.devices {
            let w = w / item.columns;
            let area = Box2 {
                x: x + w * item.column,
                y: at(item.unit, item.height),
                w,
                h: step * item.height,
            };
            paper.rect(area, item.fill, "black")?;
            paper.fitted(area, item.name, &item.details)?;
        }
        Some(())
    }
}

pub(super) fn draw(s: &str, doc: &Document) -> Option<String> {
    let mut racks = Vec::new();
    for index in 0..doc.sections.len() {
        let rack = Rack::read(s, doc, index)?;
        if !rack.devices.is_empty() {
            racks.push(rack);
        }
    }
    let units = racks.iter().map(|r| r.units).max()?;
    let (w, size) = if units >= 32 { (192, 16) } else { (128, 11) };
    let mut paper = Paper::new(size)?;
    let margin = racks
        .iter()
        .map(|r| r.header(&paper))
        .collect::<Option<Vec<_>>>()?
        .into_iter()
        .max()?;
    let mut frames = Vec::new();
    let mut x = 64;
    for rack in &mut racks {
        let frame = Box2 {
            x,
            y: 40 + margin,
            w: rack.arrange(w)?,
            h: 40 * rack.units,
        };
        x += frame.w + 64;
        paper.shadow(frame, 1.)?;
        frames.push(frame);
    }
    for (rack, frame) in racks.iter().zip(frames) {
        rack.paint(&mut paper, frame, 40)?;
    }
    paper.finish(x, 80 + 40 * units + margin)
}
