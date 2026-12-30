//! DOS Protel AutoTrax (PCB FILE 4 and 5). Geometry within a COMP record
//! is already in board coordinates, including rotated component artwork.
use super::{MAX_BYTES, check_cancelled, drawing::Drawing};
use std::{f64::consts::FRAC_PI_2, path::Path, sync::atomic::AtomicBool};

const MIL: f64 = 0.0254;
const CANCELLED: &str = "AutoTrax preview cancelled";
type Point = [f64; 2];

pub fn candidate(path: &Path) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("pcb"))
}

pub fn detect(path: &Path, prefix: &[u8]) -> Option<&'static str> {
    if !candidate(path) {
        return None;
    }
    let head = prefix.get(..prefix.len().min(8192))?.trim_ascii_start();
    match head.split(|byte| *byte == b'\n').next()?.trim_ascii_end() {
        b"PCB FILE 4" | b"PCB FILE 5" => Some("Protel AutoTrax"),
        _ => None,
    }
}

fn layer(n: i32) -> &'static str {
    match n {
        1 => "Top copper",
        2 => "Inner 1",
        3 => "Inner 2",
        4 => "Inner 3",
        5 => "Inner 4",
        6 => "Bottom copper",
        7 => "Top silk",
        8 => "Bottom silk",
        9 => "Ground plane",
        10 => "Power plane",
        11 => "Board outline",
        12 => "Keepout",
        13 => "Multilayer",
        _ => "Other",
    }
}

fn fields<const N: usize>(lines: &mut std::str::Lines<'_>) -> Result<[i32; N], String> {
    let mut values = lines
        .next()
        .ok_or("Truncated AutoTrax record")?
        .split_ascii_whitespace();
    let mut row = [0; N];
    for num in &mut row {
        *num = values
            .next()
            .and_then(|s| s.parse().ok())
            .ok_or("Invalid AutoTrax coordinates")?;
    }
    Ok(row)
}

fn point(x: i32, y: i32) -> Point {
    [f64::from(x) * MIL, f64::from(y) * MIL]
}

fn rect(out: &mut Drawing, name: &str, [x, y]: Point, [u, v]: Point) {
    out.polygon(name, &[[x, y], [u, y], [u, v], [x, v]]);
}

fn arc(out: &mut Drawing, [x, y, r, quadrants, width, id]: [i32; 6]) {
    let [x, y] = point(x, y);
    let [r, width] = point(r, width);
    if r <= 0. {
        return;
    }
    let angle = |i: i32| {
        let t = f64::from(i) * FRAC_PI_2 / 12.;
        [x + r * t.cos(), y + r * t.sin()]
    };
    for quadrant in 0..4 {
        if quadrants != 0 && quadrants & (1 << quadrant) == 0 {
            continue;
        }
        for i in quadrant * 12..(quadrant + 1) * 12 {
            out.line(layer(id), angle(i), angle(i + 1), width);
        }
    }
}

fn pad(out: &mut Drawing, [x, y, w, h, kind, drill, _, id]: [i32; 8]) {
    let [x, y] = point(x, y);
    let [w, h] = point(w, h).map(|v| v * 0.5);
    if w <= 0. || h <= 0. {
        return;
    }
    let name = layer(id);
    match kind {
        1 if w == h => out.circle(name, [x, y], w, true),
        1 => {
            let dx = (w - h).max(0.);
            let dy = (h - w).max(0.);
            out.line(name, [x - dx, y - dy], [x + dx, y + dy], 2. * w.min(h));
        }
        2 | 4 => rect(out, name, [x - w, y - h], [x + w, y + h]),
        3 => {
            let d = w.min(h) * 0.5;
            out.polygon(
                name,
                &[
                    [x - w + d, y - h],
                    [x + w - d, y - h],
                    [x + w, y - h + d],
                    [x + w, y + h - d],
                    [x + w - d, y + h],
                    [x - w + d, y + h],
                    [x - w, y + h - d],
                    [x - w, y - h + d],
                ],
            );
        }
        _ => return,
    }
    if id == 13 && drill > 0 {
        out.circle("Drills", [x, y], f64::from(drill) * MIL * 0.5, false);
    }
}

fn component(out: &mut Drawing, lines: &mut std::str::Lines<'_>) -> Result<(), String> {
    // Exactly three string fields, even when the part value is empty.
    let reference = lines.next().ok_or("Missing component name")?;
    let _footprint = lines.next();
    let value = lines.next().ok_or("Missing component value")?;
    let [vx, vy] = fields(lines)?;
    let [rx, ry] = fields(lines)?;
    let [_, _, show_ref, show_value] = fields(lines)?;
    if show_ref != 2 {
        out.label("Parts", point(rx, ry), reference);
    }
    if show_value != 2 {
        out.label("Values", point(vx, vy), value);
    }
    Ok(())
}

#[derive(Default)]
struct Inventory {
    parts: usize,
    tracks: usize,
    vias: usize,
    pads: usize,
    nets: usize,
    arcs: usize,
}

impl Inventory {
    fn record(
        &mut self,
        out: &mut Drawing,
        tag: &str,
        lines: &mut std::str::Lines<'_>,
    ) -> Result<(), String> {
        match tag {
            "COMP" => {
                component(out, lines)?;
                self.parts += 1;
            }
            "FT" | "CT" => {
                let [x, y, u, v, w, id] = fields(lines)?;
                out.line(layer(id), point(x, y), point(u, v), f64::from(w) * MIL);
                self.tracks += 1;
            }
            "FP" | "CP" => {
                pad(out, fields(lines)?);
                lines.next().ok_or("Missing AutoTrax pad number")?;
                self.pads += 1;
            }
            "FA" | "CA" => {
                arc(out, fields(lines)?);
                self.arcs += 1;
            }
            "FV" | "CV" => {
                let [x, y, size, drill] = fields(lines)?;
                out.circle("Vias", point(x, y), f64::from(size) * MIL * 0.5, true);
                out.circle("Drills", point(x, y), f64::from(drill) * MIL * 0.5, false);
                self.vias += 1;
            }
            "FF" | "CF" => {
                let [x, y, u, v, id] = fields(lines)?;
                rect(out, layer(id), point(x, y), point(u, v));
            }
            "FS" | "CS" => {
                let [x, y, _, _, _, id] = fields(lines)?;
                out.label(
                    layer(id),
                    point(x, y),
                    lines.next().ok_or("Missing AutoTrax string")?,
                );
            }
            _ => {}
        }
        Ok(())
    }

    fn finish(self, out: &mut Drawing) {
        out.details.extend([
            ("Components".into(), self.parts.to_string()),
            ("Nets".into(), self.nets.to_string()),
            ("Line segments".into(), self.tracks.to_string()),
            ("Arcs".into(), self.arcs.to_string()),
            ("Pad records".into(), self.pads.to_string()),
            ("Vias".into(), self.vias.to_string()),
        ]);
        out.notes.push("AutoTrax board coordinates converted from mils. Rounded rectangles, text orientation and plane connections are approximate. Alignment targets are omitted.".into());
    }
}

pub fn read(path: &Path, bytes: &[u8], cancel: &AtomicBool) -> Result<Drawing, String> {
    check_cancelled(cancel, CANCELLED)?;
    let name = detect(path, bytes).ok_or("Not a Protel AutoTrax board")?;
    if bytes.len() > MAX_BYTES || bytes.contains(&0) {
        return Err("Expected a bounded ASCII AutoTrax file".into());
    }
    let title = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut out = Drawing::new(name, title, "mm");
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.lines();
    let mut inventory = Inventory::default();
    let mut net = false;
    for i in 0..400_000 {
        if i % 256 == 0 {
            check_cancelled(cancel, CANCELLED)?;
        }
        let tag = lines
            .next()
            .ok_or("AutoTrax file lacks ENDPCB")?
            .trim()
            .trim_end_matches('\x1a');
        if tag == "ENDPCB" {
            if out.is_empty() {
                return Err("No supported AutoTrax geometry".into());
            }
            inventory.finish(&mut out);
            return Ok(out);
        }
        if tag == "NETDEF" {
            inventory.nets += 1;
            lines.next();
            net = true;
        } else if net {
            net = tag != ")";
        } else {
            inventory.record(&mut out, tag, &mut lines)?;
        }
    }
    Err("AutoTrax record limit exceeded".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions_and_collision_guards() {
        let p = Path::new("board.PCB");
        assert!(detect(p, b"PCB FILE 5\r\n").is_some());
        for foreign in [
            "PCB FILE 6 VERSION 2.80",
            "PCB FILE 40",
            "PCB[board]",
            "ACCEL_ASCII",
        ] {
            assert!(detect(p, foreign.as_bytes()).is_none());
        }
        assert!(detect(Path::new("text.txt"), b"PCB FILE 4").is_none());
        assert!(
            read(
                p,
                b"PCB FILE 4\nFT\n0 0 100 100 10 1",
                &AtomicBool::new(false)
            )
            .is_err()
        );
    }
    #[test]
    fn absolute_positions_keep_empty_component_values_and_split_arcs() {
        let b=b"PCB FILE 4\nCOMP\nR1\nAxial\n\n0 0 60 1 10 7\n10 10 60 1 10 7\n100 100 1 2 2\nCP\n100 100 60 60 1 30 1 13\nFT\nCA\n200 200 50 5 10 7\nENDCOMP\nFT\n0 0 500 500 10 6 1\nENDPCB\n";
        let out = read(Path::new("demo.pcb"), b, &AtomicBool::new(false)).unwrap();
        assert_eq!(out.layers.get("Top silk"), Some(&24));
        assert_eq!(out.layers.get("Drills"), Some(&1));
        assert_eq!(out.layers.get("Bottom copper"), Some(&1));
    }
}
