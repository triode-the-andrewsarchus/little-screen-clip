//! Offline mask-layout import. Only the admitted snapshot reaches KLayout.
//! This deliberately excludes neighboring LEF technology files and PDK scripts.

use super::{MAX_BYTES, check_cancelled, drawing::Drawing};
use serde::Deserialize;
use std::{path::Path, sync::atomic::AtomicBool};

const CANCELLED: &str = "Chip layout preview cancelled";

/// Require an actual stream header or layout syntax. CIF and DEF also occur
/// as crystallographic data and Windows module definitions, respectively.
pub fn detect(path: &Path, prefix: &[u8]) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let prefix = &prefix[..prefix.len().min(8192)];
    match ext.as_str() {
        // HEADER including record length and type, followed by BGNLIB.
        "gds" | "gds2" | "gdsii" | "strm"
            if prefix.starts_with(b"\0\x06\0\x02") && prefix.get(6..10)? == b"\0\x1c\x01\x02" =>
        {
            Some("GDSII")
        }
        "oas" | "oasis" if prefix.starts_with(b"%SEMI-OASIS\r\n") => Some("OASIS"),
        "cif" if caltech_syntax(prefix) => Some("Caltech CIF"),
        "lef" if exchange_syntax(prefix, false) => Some("LEF"),
        "def" if exchange_syntax(prefix, true) => Some("DEF"),
        _ => None,
    }
}

fn caltech_syntax(prefix: &[u8]) -> bool {
    use regex::bytes::Regex;
    use std::sync::LazyLock;

    static START: LazyLock<Regex> = LazyLock::new(|| {
        // A symbol definition, or a layer selection followed by geometry.
        Regex::new(r"(?-u)(?:^|[;)])\s*(?:DS\s*[0-9]+(?:\s+[0-9]+\s+[0-9]+)?\s*;|L\s*[A-Z0-9_]+\s*;\s*[BPWR]\s*-?[0-9])").unwrap()
    });
    START.is_match(prefix)
}

fn exchange_syntax(prefix: &[u8], design: bool) -> bool {
    let text = String::from_utf8_lossy(prefix);
    let mut words = text.lines().flat_map(|line| {
        line.split('#')
            .next()
            .unwrap_or_default()
            .split_ascii_whitespace()
    });
    if design {
        words.any(|word| word.eq_ignore_ascii_case("DESIGN"))
            && words.next().is_some_and(|name| !name.starts_with(';'))
            && words.next() == Some(";")
    } else {
        words.any(|word| {
            matches!(
                word,
                "MACRO" | "LAYER" | "SITE" | "VIARULE" | "NONDEFAULTRULE"
            )
        })
    }
}

/// Import a bounded, hierarchy-expanded view in physical micrometers.
///
/// # Errors
/// Returns an error for unknown, empty or invalid layouts, unavailable tools,
/// exceeded resource budgets or cancellation.
pub fn read(path: &Path, bytes: &[u8], cancel: &AtomicBool) -> Result<Drawing, String> {
    check_cancelled(cancel, CANCELLED)?;
    if bytes.len() > MAX_BYTES {
        return Err("Chip layout exceeds the EDA input limit".into());
    }
    let format = detect(path, bytes).ok_or("Unrecognized chip layout header")?;
    // Use fixed names even for aliased extensions. No host filename or parent
    // enters the interpreter or participates in KLayout's library search.
    let asset = match format {
        "GDSII" => "/tmp/input.gds",
        "OASIS" => "/tmp/input.oas",
        "Caltech CIF" => "/tmp/input.cif",
        "LEF" => "/tmp/input.lef",
        "DEF" => "/tmp/input.def",
        _ => return Err("Unsupported chip layout".into()),
    };
    let mut request = crate::model3d::conversion_sandbox("/tmp")?.args([
        "--ro-bind",
        "/usr/bin/python3",
        "/usr/bin/python3",
    ]);
    if let Some(dir) = crate::process::build_resource("klayout-tools") {
        request = request.arg("--ro-bind").arg(dir).arg("/packages");
    }
    let output = request
        .args([
            "--ro-bind-data",
            "0",
            asset,
            "--",
            "/usr/bin/python3",
            "-IB",
            "-c",
            include_str!("chip/layout.py"),
            asset,
        ])
        .stdin_bytes(bytes)
        .max_output_bytes(12 << 20)
        .run_cancellable(cancel)
        .map_err(|error| format!("Isolated chip layout import failed: {error}"))?;
    if !output.status.success() || output.stdout_truncated {
        return Err(format!(
            "Could not import {format}. {}",
            output.stderr_lossy().trim()
        ));
    }
    let layout: Layout = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("Invalid layout preview: {error}"))?;
    layout.drawing(format, cancel)
}

#[derive(Deserialize)]
struct Layout {
    title: String,
    dbu: f64,
    cells: u32,
    roots: u32,
    layers: u32,
    size: [u32; 2],
    groups: Vec<Layer>,
    truncated: bool,
}

type Point = [i32; 2];

#[derive(Deserialize)]
struct Layer {
    name: String,
    polygons: Vec<Vec<Point>>,
    routes: Vec<Vec<Point>>,
    labels: Vec<(Point, String)>,
}

impl Layout {
    fn drawing(self, format: &'static str, cancel: &AtomicBool) -> Result<Drawing, String> {
        if !(self.dbu > 0.0 && self.dbu <= 1e6) || self.groups.len() > 256 {
            return Err("Invalid layout scale or layer count".into());
        }
        let mut drawing = Drawing::new(format, self.title, "µm");
        let [w, h] = self.size.map(|v| f64::from(v) * self.dbu);
        drawing.details.extend([
            ("Cells".into(), self.cells.to_string()),
            ("Top cells".into(), self.roots.to_string()),
            ("Layers".into(), self.layers.to_string()),
            ("Database unit".into(), format!("{} µm", self.dbu)),
            ("Top cell bounds".into(), format!("{w:.4} × {h:.4} µm")),
        ]);
        if self.roots > 1 {
            drawing
                .notes
                .push("Showing the top cell with the largest bounding box.".into());
        }
        if format == "DEF" {
            drawing.notes.push("Standalone DEF. Placement labels mark component origins. Routes without LEF widths use centerlines.".into());
        }
        if self.truncated {
            drawing
                .notes
                .push("Partial layout. Geometry, layer or label preview limit reached.".into());
        }
        for group in self.groups {
            group.append(&mut drawing, self.dbu, cancel)?;
        }
        if drawing.is_empty() {
            return Err("No drawable geometry in this layout".into());
        }
        Ok(drawing)
    }
}

impl Layer {
    fn append(self, drawing: &mut Drawing, dbu: f64, cancel: &AtomicBool) -> Result<(), String> {
        let world = |p: Point| p.map(|value| f64::from(value) * dbu);
        check_cancelled(cancel, CANCELLED)?;
        for polygon in self.polygons {
            check_cancelled(cancel, CANCELLED)?;
            let points: Vec<_> = polygon.into_iter().map(world).collect();
            drawing.polygon(&self.name, &points);
        }
        for route in self.routes {
            check_cancelled(cancel, CANCELLED)?;
            for pair in route.windows(2) {
                drawing.line(&self.name, world(pair[0]), world(pair[1]), 0.);
            }
        }
        for (point, label) in self.labels {
            drawing.label(&self.name, world(point), &label);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CIF: &[u8] = b"(mask);DS1 1 10;9 CORE;L M1;B 4000 2000 0,0;DF;E\n";

    #[test]
    fn probe_distinguishes_layout_headers_from_other_def_and_cif_files() {
        for (file, data, name) in [
            (
                "a.GDSII",
                b"\0\x06\0\x02\x02X\0\x1c\x01\x02".as_slice(),
                "GDSII",
            ),
            ("a.oas", b"%SEMI-OASIS\r\n", "OASIS"),
            ("a.cif", CIF, "Caltech CIF"),
            ("a.lef", b"MACRO inverter\n CLASS CORE ;", "LEF"),
            (
                "a.Def",
                b"# generated\nVERSION 5.8 ;\nDESIGN inverter ;",
                "DEF",
            ),
        ] {
            assert_eq!(detect(Path::new(file), data), Some(name));
        }
        assert_eq!(
            detect(Path::new("a.def"), b"LIBRARY data\nEXPORTS foo"),
            None
        );
        assert_eq!(
            detect(
                Path::new("salt.cif"),
                b"data_salt\n_cell_length_a 4.1\nloop_"
            ),
            None
        );
        assert_eq!(detect(Path::new("a.gds"), b"\0\x06\0\x02"), None);
        assert_eq!(detect(Path::new("a.lef"), b"# MACRO cell\n"), None);
        assert!(read(Path::new("a.cif"), CIF, &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn geometry_keeps_centerlines_and_placement_labels_and_marks_truncation() {
        let layout: Layout = serde_json::from_str(
            r#"{
            "title":"top","dbu":0.001,"cells":2,"roots":1,"layers":1,
            "size":[3000,2000],"truncated":true,
            "groups":[{"name":"M1","polygons":[[[0,0],[0,2000],[3000,0]]],
                "routes":[[[100,100],[150,100],[150,200]]],"labels":[[[100,100],"A"]]}]
        }"#,
        )
        .unwrap();
        let drawing = layout.drawing("DEF", &AtomicBool::new(false)).unwrap();
        assert_eq!(drawing.layers["M1"], 4);
        assert!(
            drawing
                .details
                .iter()
                .any(|(_, v)| v == "3.0000 × 2.0000 µm")
        );
        assert!(drawing.notes.iter().any(|v| v.contains("Partial")));
    }

    #[test]
    #[ignore = "requires bubblewrap and scripts/prepare_klayout.sh"]
    fn isolated_caltech_import_reads_hierarchy_in_database_units() {
        let drawing = read(Path::new("in.cif"), CIF, &AtomicBool::new(false)).unwrap();
        assert_eq!(drawing.title, "CORE");
        assert_eq!(drawing.layers["M1"], 1);
    }
}
