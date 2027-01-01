//! ODB++ step profiles, feature layers and component placements.
use super::{CANCELLED, Drawing, Placement, Point, arc, archive::Job, check_cancelled};
use std::{collections::BTreeMap, sync::atomic::AtomicBool};

pub(super) fn read(files: &Job, cancel: &AtomicBool) -> Result<Drawing, String> {
    let (prefix, name, multi) = first_step(files)?;
    let mut drawing = Drawing::new("ODB++", name.into(), "mm");
    drawing.details.push(("Step".into(), name.into()));
    if multi {
        drawing
            .notes
            .push("First matrix step only. Panel repeats are not expanded.".into());
    }
    let mut components = 0;
    for (path, data) in files {
        let Some(member) = path.strip_prefix(&prefix) else {
            continue;
        };
        let layer = if member == "profile" {
            "Board profile"
        } else if let Some(layer) = member
            .strip_prefix("layers/")
            .and_then(|name| name.split_once('/'))
        {
            layer.0
        } else {
            continue;
        };
        let text = String::from_utf8_lossy(data);
        let mut features = Features {
            drawing: &mut drawing,
            layer,
            unit: 25.4,
            apertures: BTreeMap::new(),
            last: None,
            first: None,
            components: 0,
        };
        features.parse(&text, cancel)?;
        components += features.components;
    }
    drawing
        .details
        .push(("Components".into(), components.to_string()));
    drawing.notes.push("Profile and surface contours, positive traces, standard pads and placements. Custom symbols, cutouts and negative compositing are partial. Rounded and oval pads use rectangular bounds.".into());
    if drawing.is_empty() {
        return Err("No supported ODB++ features. Internally compressed .Z layers need an uncompressed export.".into());
    }
    Ok(drawing)
}

fn matrix(files: &Job) -> Result<(&str, &str), String> {
    let mut matrices = files.iter().filter_map(|(path, data)| {
        let base = path.strip_suffix("matrix/matrix")?;
        (base.is_empty() || base.ends_with('/')).then_some((base, data))
    });
    let (base, bytes) = matrices.next().ok_or("Missing ODB++ matrix")?;
    if matrices.next().is_some() {
        return Err("Multiple ODB++ jobs in one archive".into());
    }
    let matrix = std::str::from_utf8(bytes).map_err(|_| "Invalid ODB++ matrix")?;
    Ok((base, matrix))
}

pub(super) fn metrics(files: &Job, out: &mut crate::eda::Inventory) -> Result<(), String> {
    let (_, matrix) = matrix(files)?;
    let mut layers = 0;
    let mut copper = 0;
    for block in matrix.split('}') {
        let Some((name, body)) = block.split_once('{') else {
            continue;
        };
        if name.split_whitespace().last() != Some("LAYER") {
            continue;
        }
        layers += 1;
        let kind = body
            .lines()
            .filter_map(|l| l.split_once('='))
            .find(|(k, _)| k.trim() == "TYPE");
        if matches!(
            kind.map(|(_, v)| v.trim()),
            Some("SIGNAL" | "POWER_GROUND" | "MIXED")
        ) {
            copper += 1
        }
    }
    out.layers = Some(layers);
    out.copper = Some(copper);
    out.title = first_step(files)?.1.into();
    Ok(())
}

fn first_step(files: &Job) -> Result<(String, &str, bool), String> {
    let (base, matrix) = matrix(files)?;
    let mut steps = matrix.split('}').filter_map(|block| {
        let (kind, content) = block.split_once('{')?;
        if kind.split_whitespace().last()? != "STEP" {
            return None;
        }
        content.lines().find_map(|line| {
            let (key, value) = line.split_once('=')?;
            (key.trim() == "NAME").then(|| value.trim())
        })
    });
    let name = steps.next().ok_or("Missing ODB++ step")?;
    if name.is_empty() || name.contains('/') || name.len() > 128 {
        return Err("Invalid ODB++ step name".into());
    }
    let prefix = format!("{base}steps/{}/", name.to_ascii_lowercase());
    Ok((prefix, name, steps.next().is_some()))
}

struct Features<'a> {
    drawing: &'a mut Drawing,
    layer: &'a str,
    unit: f64,
    apertures: BTreeMap<u32, Aperture>,
    first: Option<Point>,
    last: Option<Point>,
    components: usize,
}

struct Aperture {
    width: f64,
    height: f64,
    round: bool,
}

impl Aperture {
    fn parse(name: &str, scale: f64) -> Option<Self> {
        let pair = name
            .strip_prefix("rect")
            .or_else(|| name.strip_prefix("oval"));
        let (width, height) = if let Some(pair) = pair {
            let mut values = pair.split('x');
            (values.next()?, values.next()?)
        } else {
            let size = name.strip_prefix(['r', 's'])?;
            (size, size)
        };
        Some(Self {
            width: width.parse::<f64>().ok()? * scale,
            height: height.parse::<f64>().ok()? * scale,
            round: name.starts_with('r') && pair.is_none(),
        })
    }
}

impl Features<'_> {
    fn parse(&mut self, text: &str, cancel: &AtomicBool) -> Result<(), String> {
        for (i, line) in text.lines().enumerate() {
            if i % 1024 == 0 {
                check_cancelled(cancel, CANCELLED)?;
            }
            if i >= 500_000 {
                return Err("ODB++ layer record limit exceeded".into());
            }
            let mut words = line.split_ascii_whitespace();
            let Some(tag) = words.next() else { continue };
            if let Some(unit) = tag.strip_prefix("UNITS=") {
                self.unit = match unit {
                    "MM" => 1.0,
                    "INCH" | "IN" => 25.4,
                    _ => return Err("Unsupported ODB++ units".into()),
                };
            } else if let Some(symbol) = tag.strip_prefix('$') {
                if let (Ok(index), Some(name)) = (symbol.parse(), words.next())
                    && let Some(aperture) = Aperture::parse(name, self.unit / 1000.)
                {
                    if self.apertures.len() >= 65536 {
                        return Err("Too many ODB++ apertures".into());
                    }
                    self.apertures.insert(index, aperture);
                }
            } else if !tag.starts_with('#') {
                self.feature(tag, &words.take(12).collect::<Vec<_>>());
            }
        }
        Ok(())
    }

    fn feature(&mut self, tag: &str, values: &[&str]) -> Option<()> {
        let point = |i: usize| location(values, i, self.unit);
        match tag {
            "L" | "A" | "P" => self.positive_feature(tag, values, point(0)?)?,
            "CMP" => {
                self.drawing.label(self.layer, point(1)?, values.get(5)?);
                self.components += 1;
            }
            "OB" => {
                self.first = point(0);
                self.last = self.first;
            }
            "OS" | "OC" | "OE" => {
                let from = self.last?;
                let to = if tag == "OE" { self.first? } else { point(0)? };
                if tag == "OC" {
                    arc(
                        self.drawing,
                        self.layer,
                        [from, to, point(2)?],
                        *values.get(4)? == "Y",
                        0.,
                    );
                } else if from != to {
                    self.drawing.line(self.layer, from, to, 0.);
                }
                self.last = Some(to);
            }
            _ => {}
        }
        Some(())
    }

    fn positive_feature(&mut self, tag: &str, values: &[&str], origin: Point) -> Option<()> {
        let i = match tag {
            "L" => 4,
            "A" => 6,
            _ => 2,
        };
        if values.get(i + 1) != Some(&"P") {
            return None;
        }
        let aperture = self.apertures.get(&values[i].parse::<u32>().ok()?);
        if tag == "P" {
            return aperture?.flash(self.drawing, self.layer, origin, values);
        }
        let width = aperture.map_or(0., |s| s.width);
        let end = location(values, 2, self.unit)?;
        if tag == "A" {
            let center = location(values, 4, self.unit)?;
            arc(
                self.drawing,
                self.layer,
                [origin, end, center],
                *values.get(9)? == "Y",
                width,
            );
        } else {
            self.drawing.line(self.layer, origin, end, width);
        }
        Some(())
    }
}

impl Aperture {
    fn flash(
        &self,
        drawing: &mut Drawing,
        layer: &str,
        origin: Point,
        values: &[&str],
    ) -> Option<()> {
        if self.round {
            drawing.circle(layer, origin, self.width / 2., true);
        } else {
            let code = values.get(5)?.parse::<u8>().ok()?;
            let angle = if code >= 8 {
                values.get(6)?.parse::<f64>().ok()?
            } else {
                f64::from(code % 4) * 90.
            };
            Placement {
                origin,
                angle: -angle,
                mirror: false,
            }
            .rectangle(drawing, layer, self.width, self.height);
        }
        Some(())
    }
}

fn location(values: &[&str], i: usize, unit: f64) -> Option<Point> {
    Some([
        values.get(i)?.parse::<f64>().ok()? * unit,
        values.get(i + 1)?.parse::<f64>().ok()? * unit,
    ])
}
