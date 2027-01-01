//! Altium sheet records in native Cartesian coordinates, scaled to millimetres.
use super::{Drawing, arc, check_cancelled, decode, frame, short_text, take};
use std::{borrow::Cow, collections::BTreeMap, sync::atomic::AtomicBool};

const STEP: f64 = 0.254; // ten mils
const SYMBOL: &str = "Symbol outlines";
type Point = [f64; 2];

struct Properties<'a>(BTreeMap<String, &'a [u8]>);

impl<'a> Properties<'a> {
    fn parse(raw: &'a [u8]) -> Result<Self, String> {
        if raw.len() > 1 << 20 {
            return Err("Oversized Altium properties".into());
        }
        let mut map = BTreeMap::new();
        for field in raw.strip_suffix(&[0]).unwrap_or(raw).split(|b| *b == b'|') {
            let Some(i) = field.iter().position(|b| *b == b'=') else {
                continue;
            };
            if i > 96 {
                continue;
            }
            if map.len() >= 8192 {
                return Err("Too many fields in Altium record".into());
            }
            let key = String::from_utf8_lossy(&field[..i]).to_ascii_uppercase();
            map.insert(key, &field[i + 1..]);
        }
        Ok(Self(map))
    }
    fn value(&self, key: &str) -> Cow<'_, str> {
        self.0
            .get(&format!("%UTF8%{key}"))
            .or_else(|| self.0.get(key))
            .map_or(Cow::Borrowed(""), |v| decode(v))
    }
    fn num(&self, key: &str) -> f64 {
        self.0
            .get(key)
            .and_then(|v| std::str::from_utf8(v).ok())
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|x| x.is_finite())
            .unwrap_or_default()
    }
    fn mm(&self, key: &str) -> f64 {
        (self.num(key) + self.num(&format!("{key}_FRAC")) / 100_000.) * STEP
    }
    fn at(&self) -> Point {
        [self.mm("LOCATION.X"), self.mm("LOCATION.Y")]
    }
    fn corner(&self) -> Point {
        [self.mm("CORNER.X"), self.mm("CORNER.Y")]
    }
    fn hidden(&self) -> bool {
        self.value("ISHIDDEN").eq_ignore_ascii_case("T")
    }
}

#[derive(Default)]
struct Sheet {
    // Record indices exclude FileHeader. Children of a multipart component
    // are absolute but only the active part and display mode belong on the sheet.
    parts: BTreeMap<usize, (i32, i32)>,
    records: usize,
    images: bool,
}

fn records(
    mut data: &[u8],
    binary: bool,
    mut add: impl FnMut(u8, &[u8]) -> Result<(), String>,
) -> Result<(), String> {
    if binary {
        while !data.is_empty() {
            let (kind, body) = frame(&mut data)?;
            add(kind, body)?;
        }
    } else {
        for line in data
            .split(|b| *b == b'\n')
            .skip(1)
            .map(<[u8]>::trim_ascii)
            .filter(|s| !s.is_empty())
        {
            add(0, line)?;
        }
    }
    Ok(())
}

pub(super) fn draw(
    out: &mut Drawing,
    data: &[u8],
    binary: bool,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut sheet = Sheet::default();
    records(data, binary, |kind, body| {
        sheet.add(out, kind, body, cancel)
    })?;
    sheet.describe(out);
    Ok(())
}

pub(super) fn metrics(
    data: &[u8],
    binary: bool,
    out: &mut crate::eda::Inventory,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let (mut components, mut wires) = (0, 0);
    records(data, binary, |kind, body| {
        check_cancelled(cancel, "Altium inventory cancelled")?;
        if kind == 0 {
            match Properties::parse(body)?.num("RECORD") as u32 {
                1 => components += 1,
                27 => wires += 1,
                _ => {}
            }
        }
        Ok(())
    })?;
    out.components = Some(components);
    out.wires = Some(wires);
    Ok(())
}

impl Sheet {
    fn describe(self, out: &mut Drawing) {
        if out.name == super::DOC {
            out.title = format!("{} · {} components", out.title, self.parts.len());
            out.notes.push("Active component parts and drawing geometry. Text, ports, curves and pin styling are approximate.".into());
            if self.images {
                out.notes
                    .push("Embedded and linked images appear as outlines.".into());
            }
        }
    }
    fn visible(&self, row: &Properties<'_>) -> bool {
        if row.hidden() {
            return false;
        }
        let owner = row.num("OWNERINDEX") as usize;
        let Some(&(active, mode)) = self.parts.get(&owner) else {
            return true;
        };
        let part = row.num("OWNERPARTID") as i32;
        (part <= 0 || part == active) && row.num("OWNERPARTDISPLAYMODE") as i32 == mode
    }
    fn add(
        &mut self,
        out: &mut Drawing,
        kind: u8,
        data: &[u8],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let index = self.records;
        self.records += 1;
        if index >= 120_000 {
            return Err("Altium record budget exceeded".into());
        }
        if index.is_multiple_of(128) {
            check_cancelled(cancel, "Sheet preview cancelled")?;
        }
        if kind == 1 && data.starts_with(&2u32.to_le_bytes()) {
            return packed_pin(out, data, self.parts.get(&0).copied().unwrap_or((1, 0)));
        }
        if kind != 0 {
            return Ok(());
        }
        let r = Properties::parse(data)?;
        let kind = r.num("RECORD") as u32;
        if kind == 1 {
            self.parts.insert(
                index,
                (
                    (r.num("CURRENTPARTID") as i32).max(1),
                    r.num("DISPLAYMODE") as i32,
                ),
            );
            if out.details.len() < 2048 {
                out.details.push((
                    "Component".into(),
                    r.value("LIBREFERENCE").chars().take(128).collect(),
                ));
            }
        } else if self.visible(&r) {
            self.images |= kind == 30;
            draw_record(out, kind, &r);
        }
        Ok(())
    }
}

fn draw_record(out: &mut Drawing, kind: u32, r: &Properties<'_>) {
    let at = r.at();
    match kind {
        2 => pin(
            out,
            at,
            r.mm("PINLENGTH"),
            r.num("PINCONGLOMERATE") as u8,
            &r.value("NAME"),
            &r.value("DESIGNATOR"),
        ),
        5..=7 | 26 | 27 | 218 => polyline(out, kind, r),
        8 | 9 | 11 | 12 => arc(
            out,
            SYMBOL,
            at,
            r.mm("RADIUS"),
            r.num("STARTANGLE"),
            r.num("ENDANGLE"),
            0.,
        ),
        10 | 14 => out.rect(SYMBOL, at, r.corner()),
        13 | 37 => out.line(
            if kind == 37 { "Bus entries" } else { SYMBOL },
            at,
            r.corner(),
            0.,
        ),
        15 => out.rect(
            "Sheet blocks",
            at,
            [at[0] + r.mm("XSIZE"), at[1] - r.mm("YSIZE")],
        ),
        17 => {
            let tip = endpoint(at, r.num("ORIENTATION") as u8, STEP * 8.);
            out.line("Power ports", at, tip, 0.2);
            out.label("Power ports", tip, &r.value("TEXT"));
        }
        18 => {
            out.line("Ports", at, [at[0] + r.mm("WIDTH"), at[1]], 0.15);
            out.label("Ports", at, &r.value("NAME"));
        }
        22 => out.circle("No ERC", at, STEP * 1.5, false),
        29 => out.circle("Junctions", at, STEP * 1.7, true),
        30 => out.rect("Image frames", at, r.corner()),
        4 | 25 | 28 | 32..=34 | 41 | 43 => label(out, kind, r),
        _ => {}
    }
}

fn label(out: &mut Drawing, kind: u32, r: &Properties<'_>) {
    let layer = match kind {
        25 => "Net labels",
        32 | 33 => "Sheet names",
        34 => "Designators",
        41 => "Parameters",
        43 => "Directives",
        _ => "Text",
    };
    let value = r.value(if kind == 43 { "NAME" } else { "TEXT" });
    out.label(layer, r.at(), &value);
    if matches!(kind, 25 | 32..=34) && out.details.len() < 2048 {
        out.details
            .push((layer.into(), value.chars().take(160).collect()));
    }
}

fn polyline(out: &mut Drawing, kind: u32, r: &Properties<'_>) {
    let (layer, width) = match kind {
        26 => ("Buses", 0.50),
        27 => ("Wires", 0.19),
        218 => ("Harnesses", 0.35),
        _ => (SYMBOL, 0.),
    };
    let count = (r.num("LOCATIONCOUNT") as usize).min(r.0.len() / 2 + 1);
    let point = |i| [r.mm(&format!("X{i}")), r.mm(&format!("Y{i}"))];
    if count < 2 {
        return;
    }
    let first = point(1);
    let mut prev = first;
    for i in 2..=count {
        let next = point(i);
        out.line(layer, prev, next, width);
        prev = next;
    }
    if kind == 7 {
        out.line(layer, prev, first, width);
    }
}

fn endpoint([x, y]: Point, orientation: u8, length: f64) -> Point {
    match orientation & 3 {
        0 => [x + length, y],
        1 => [x, y + length],
        2 => [x - length, y],
        _ => [x, y - length],
    }
}

fn pin(out: &mut Drawing, base: Point, length: f64, bits: u8, name: &str, number: &str) {
    if bits & 4 != 0 {
        return;
    }
    let tip = endpoint(base, bits, length);
    out.line("Pins", base, tip, 0.20);
    if bits & 8 != 0 {
        out.label("Pin names", endpoint(base, bits, -STEP * 2.), name);
    }
    if bits & 16 != 0 {
        out.label("Pin numbers", tip, number);
    }
}

fn packed_pin(out: &mut Drawing, mut bytes: &[u8], (part, mode): (i32, i32)) -> Result<(), String> {
    let header = take(&mut bytes, 12)?;
    let owner = i16::from_le_bytes([header[5], header[6]]) as i32;
    if (owner > 0 && owner != part) || i32::from(header[7]) != mode {
        return Ok(());
    }
    let _description = short_text(&mut bytes)?;
    let data = take(&mut bytes, 13)?;
    let mm = |i: usize| f64::from(i16::from_le_bytes([data[i], data[i + 1]])) * STEP;
    let name = short_text(&mut bytes)?;
    let number = short_text(&mut bytes)?;
    pin(out, [mm(5), mm(7)], mm(3), data[2], &name, &number);
    Ok(())
}
