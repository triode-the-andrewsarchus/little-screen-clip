//! Read only documented, plaintext layouts. Do not guess encoded BoardView variants.
use super::{Drawing, OUTLINE, Point, check_cancelled, detail, number, point};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::AtomicBool,
};

#[derive(Default)]
struct Summary<'a> {
    names: BTreeSet<&'a str>,
    nets: BTreeSet<&'a str>,
    pins: usize,
}

impl<'a> Summary<'a> {
    fn pin(
        &mut self,
        out: &mut Drawing,
        reference: &'a str,
        net: &'a str,
        at: Point,
        bottom: bool,
        radius: f64,
    ) {
        out.circle(
            if bottom { "Bottom pins" } else { "Top pins" },
            at,
            radius,
            true,
        );
        self.pins += 1;
        if !reference.is_empty() && self.names.insert(reference) {
            out.label("Reference", at, reference);
        }
        if !net.is_empty() && net != "0" {
            self.nets.insert(net);
        }
        detail(out, reference, net);
    }
}

pub(super) fn parse(out: &mut Drawing, text: &str, cancel: &AtomicBool) -> Result<(), String> {
    let mut summary = Summary::default();
    match text.lines().next() {
        Some("BVRAW_FORMAT_3") => bvr3(out, &mut summary, text, cancel)?,
        Some("BVRAW_FORMAT_1") => bvr1(out, &mut summary, text, cancel)?,
        _ => brd(out, &mut summary, text, cancel)?,
    }
    out.title = format!(
        "{} · {} parts · {} pins · {} nets",
        out.title,
        summary.names.len(),
        summary.pins,
        summary.nets.len()
    );
    out.notes.push("Saved board coordinates. Pin sizes may be illustrative. Compare checks visible geometry and labels, excluding pin-to-net assignments.".into());
    Ok(())
}

fn line_budget(index: usize, cancel: &AtomicBool) -> Result<(), String> {
    if index > 600_000 {
        return Err("BoardView exceeds line limit".into());
    }
    if index.is_multiple_of(256) {
        check_cancelled(cancel, "BoardView cancelled")?;
    }
    Ok(())
}

fn outline(out: &mut Drawing, points: &[Point]) {
    if points.len() < 2 {
        return;
    }
    for p in points.windows(2) {
        out.line(OUTLINE, p[0], p[1], 0.);
    }
    if points.first() != points.last() {
        out.line(OUTLINE, points[0], points[points.len() - 1], 0.);
    }
}

fn bvr1<'a>(
    out: &mut Drawing,
    summary: &mut Summary<'a>,
    text: &'a str,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut section = "";
    let mut points = Vec::new();
    for (i, line) in text.lines().enumerate() {
        line_budget(i, cancel)?;
        if line.starts_with("<<") {
            section = line.trim();
            continue;
        }
        let words: Vec<_> = line.split_ascii_whitespace().take(8).collect();
        match (section, words.as_slice()) {
            ("<<Layout>>", [x, _]) if *x != "LOC_X" => points.push(point(&words, 0, 1.)?),
            ("<<Pin>>", [reference, side, _, _, _, _, _, net]) if *reference != "PART_NAME" => {
                summary.pin(
                    out,
                    reference,
                    net,
                    point(&words, 4, 1.)?,
                    *side == "(B)",
                    0.035,
                );
            }
            ("<<Nail>>", [id, _, _, _, _, _, _, _]) if *id != "PROBE" => {
                out.circle("Test points", point(&words, 1, 1.)?, 0.055, false)
            }
            _ => {}
        }
    }
    outline(out, &points);
    Ok(())
}

fn bvr3<'a>(
    out: &mut Drawing,
    summary: &mut Summary<'a>,
    text: &'a str,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let (mut part, mut net, mut bottom, mut radius, mut at) = ("", "", false, 10., None);
    for (i, line) in text.lines().enumerate() {
        line_budget(i, cancel)?;
        let mut fields = line.split_ascii_whitespace();
        let Some(key) = fields.next() else { continue };
        let value = fields.next().unwrap_or_default();
        match key {
            "PART_NAME" => part = value,
            "PIN_ID" => {
                at = None;
                net = "";
                radius = 10.;
                bottom = false;
            }
            "PIN_SIDE" => bottom = value == "B",
            "PIN_RADIUS" => radius = number(value)?.abs().max(1.),
            "PIN_NET" => net = value,
            "PIN_ORIGIN" => {
                at = Some([
                    number(value)?,
                    -number(fields.next().ok_or("Missing pin Y")?)?,
                ])
            }
            "PIN_END" => {
                if let Some(p) = at.take() {
                    summary.pin(out, part, net, p, bottom, radius);
                }
            }
            "OUTLINE_POINTS" => {
                let mut pairs = std::iter::once(value).chain(fields);
                let mut points = Vec::new();
                while let Some(x) = pairs.next() {
                    if points.len() >= 50_000 {
                        return Err("Board outline exceeds limit".into());
                    }
                    points.push([
                        number(x)?,
                        -number(pairs.next().ok_or("Missing outline Y")?)?,
                    ]);
                }
                outline(out, &points);
            }
            _ => {}
        }
    }
    Ok(())
}

fn brd_position(words: &[&str], index: usize, side: &str, height: f64) -> Result<Point, String> {
    let [x, y] = point(words, index, 1.)?;
    Ok([x, if side == "2" { y - height } else { -y }])
}

// Bottom-side BRDOUT rows are mirrored about the header's full height, not
// the extent of the top outline. Pins are assigned by component start index.
fn brd<'a>(
    out: &mut Drawing,
    summary: &mut Summary<'a>,
    text: &'a str,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let (mut height, mut pin_index) = (0., 0usize);
    let mut section = "";
    let mut boundary = Vec::new();
    let mut names = BTreeMap::new();
    let mut parts = BTreeMap::new();
    for (i, line) in text.lines().enumerate() {
        line_budget(i, cancel)?;
        let w: Vec<_> = line.split_ascii_whitespace().take(8).collect();
        let Some(&key) = w.first() else { continue };
        if key.ends_with(':') {
            section = key;
            if section == "BRDOUT:" {
                height = number(w.get(3).ok_or("Missing board height")?)?;
            }
            continue;
        }
        let at = |index, side: &str| brd_position(&w, index, side, height);
        match (section, w.len()) {
            ("BRDOUT:", 2) => boundary.push(at(0, "1")?),
            ("NETS:", 2) => {
                names.insert(key, w[1]);
            }
            ("PARTS:", 7) => {
                let start = w[5]
                    .parse::<usize>()
                    .map_err(|_| "Invalid part pin index")?;
                parts.insert(start, key);
                out.rect(
                    if w[6] == "2" {
                        "Bottom parts"
                    } else {
                        "Top parts"
                    },
                    at(1, w[6])?,
                    at(3, w[6])?,
                );
            }
            ("PINS:", 4) => {
                let reference = parts
                    .range(..=pin_index)
                    .next_back()
                    .map(|(_, v)| *v)
                    .unwrap_or("");
                let net = names.get(w[2]).copied().unwrap_or(w[2]);
                summary.pin(out, reference, net, at(0, w[3])?, w[3] == "2", 9.);
                pin_index += 1;
            }
            ("NAILS:", 5) => out.circle("Test points", at(1, w[4])?, 15., false),
            _ => {}
        }
    }
    outline(out, &boundary);
    Ok(())
}
