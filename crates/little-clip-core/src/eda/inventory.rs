//! Saved design declarations for sorting. No conversion, companion reads,
//! simulation, footprint layout, rasterization or renderer cache dependency.
mod boards;
mod chips;
mod electronics;
mod engineering;
use super::{EdaFormat, altium, check_cancelled, imports, kicad, ltspice, projects, spice};
use crate::{file_format::lowercase_extension, file_source::read_held_snapshot};
use std::{
    collections::HashSet, fs::File, os::unix::fs::FileExt, path::Path, sync::atomic::AtomicBool,
};

type Result<T = ()> = std::result::Result<T, String>;

/// Counts of declarations in the current source. Missing statistics remain
/// unknown, including for formats that need a converter to reconstruct them.
#[derive(Default, Debug)]
pub struct Inventory {
    pub format: &'static str,
    pub version: String,
    pub title: String,
    pub size: Option<[f64; 2]>,
    pub thickness: Option<f64>,
    pub area_mm2: Option<f64>,
    pub smd: Option<usize>,
    pub through: Option<usize>,
    pub bom_lines: Option<usize>,
    pub blind: Option<usize>,
    pub buried: Option<usize>,
    pub trace_mm: Option<f64>,
    pub narrowest_mm: Option<f64>,
    pub width_rule_mm: Option<f64>,
    pub clearance_mm: Option<f64>,
    pub finish: String,
    pub components: Option<usize>,
    pub vias: Option<usize>,
    pub copper: Option<usize>,
    pub layers: Option<usize>,
    pub nets: Option<usize>,
    pub wires: Option<usize>,
    pub footprints: Option<usize>,
    pub symbols: Option<usize>,
    pub pads: Option<usize>,
    pub pins: Option<usize>,
    pub sheets: Option<usize>,
    pub boards: Option<usize>,
    pub files: Option<usize>,
    pub classes: Option<usize>,
    pub layer: String,
    pub units: String,
    pub apertures: Option<usize>,
    pub tools: Option<usize>,
    pub holes: Option<usize>,
    pub commands: Option<usize>,
    pub analysis: String,
    pub variables: Option<usize>,
    pub points: Option<usize>,
    pub traces: Option<usize>,
    pub nodes: Option<usize>,
    pub subcircuits: Option<usize>,
    pub models: Option<usize>,
    pub parameterized: Option<bool>,
    pub cells: Option<usize>,
}

impl Inventory {
    pub(super) fn outline(&mut self, vertices: impl IntoIterator<Item = [f64; 2]>) {
        let mut bounds = None;
        for [x, y] in vertices {
            super::update_bounds(&mut bounds, x, y);
        }
        self.size = bounds
            .filter(|[l, t, r, b]| r > l && b > t)
            .map(|[l, t, r, b]| [r - l, b - t]);
    }
}

/// Inspect only the supplied file. Use the same format probes as the full reader.
///
/// # Errors
/// Fails on invalid or excessive records, read errors and cancellation.
pub fn inventory(path: &Path, file: &mut File, cancel: &AtomicBool) -> Result<Inventory> {
    check_cancelled(cancel, "Design inventory cancelled")?;
    let mut head = [0; 8192];
    let n = file.read_at(&mut head, 0).map_err(|e| e.to_string())?;
    let ext = lowercase_extension(path).unwrap_or_default();
    let label = label(path, &ext, &head[..n]).ok_or("Unknown electronics design")?;
    let mut info = Inventory {
        format: label,
        ..Default::default()
    };
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    if ext == "raw" {
        // Read as far as the variable table even in multi-gigabyte files.
        // The waveform samples themselves are never required for sorting.
        let mut prefix = vec![0; size.min(256 << 10) as usize];
        file.read_exact_at(&mut prefix, 0)
            .map_err(|e| e.to_string())?;
        spice::raw_metrics(&prefix, &mut info)?;
        return Ok(info);
    }
    if size > 4 << 20 {
        return Ok(info);
    }
    let data = read_held_snapshot(file, 4 << 20)
        .map_err(|e| e.to_string())?
        .0;
    inspect(path, &ext, &data, &mut info, cancel)?;
    check_cancelled(cancel, "Design inventory cancelled")?;
    Ok(info)
}

fn inspect(
    path: &Path,
    ext: &str,
    data: &[u8],
    info: &mut Inventory,
    cancel: &AtomicBool,
) -> Result {
    match info.format {
        "IPC-2581" | "ODB++" => super::fabrication::metrics(path, data, info, cancel),
        "Gerber" | "Excellon Drill" => super::gerber::metrics(path, data, info, cancel),
        "Gerber Job" | "Pick & Place" | "HPGL Plot" | "GenCAD" | "Specctra DSN" => {
            engineering::artwork(path, data, info, cancel)
        }
        "LTspice Plot Settings" | "Micro-Cap" | "Keysight ADS netlist" | "SPICE Netlist" => {
            engineering::circuit(path, data, info, cancel)
        }
        "GDSII" | "OASIS" | "Caltech CIF" | "LEF" | "DEF" => chips::read(data, info, cancel),
        _ => design(path, ext, data, info, cancel),
    }
}

fn design(
    path: &Path,
    ext: &str,
    data: &[u8],
    info: &mut Inventory,
    cancel: &AtomicBool,
) -> Result {
    match ext {
        "kicad_pro" => project(path, data, info, cancel)?,
        "kicad_pcb" | "kicad_sch" | "kicad_mod" | "kicad_sym" => boards::kicad(data, info, cancel)?,
        "pcblib" | "schlib" | "schdoc" | "prjpcb" | "pcbdoc" | "cmpcbdoc" | "cspcbdoc"
        | "swpcbdoc" => altium::metrics(ext, data, info, cancel)?,
        "json" | "zip" | "epro" | "pdsprj" => electronics::project(ext, data, info)?,
        _ => boards::other(ext, data, info, cancel)?,
    }
    Ok(())
}

fn label(path: &Path, ext: &str, head: &[u8]) -> Option<&'static str> {
    if let Some(name) = imports::name(path, head) {
        return Some(name);
    }
    let kind = match ext {
        "asc" if ltspice::is_schematic_bytes(head) => EdaFormat::LtspiceSchematic,
        "gbr" => EdaFormat::Gerber,
        "raw" => EdaFormat::SpiceRaw,
        "plt" if spice::looks_like_ltspice_plt(head) => EdaFormat::LtspicePlot,
        _ => EdaFormat::extension_hint(path)?,
    };
    Some(kind.label())
}

fn project(path: &Path, bytes: &[u8], out: &mut Inventory, cancel: &AtomicBool) -> Result {
    let p = kicad::KicadProjectDocument::parse(path, bytes, cancel)?;
    out.title = p.project_name;
    out.version = p.meta_version.map(|v| v.to_string()).unwrap_or_default();
    out.sheets = Some(p.sheets.len());
    out.classes = Some(p.net_classes.len());
    out.width_rule_mm = p.min_track_width_mm;
    out.clearance_mm = p.min_clearance_mm;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Seek, Write};

    fn read(name: &str, data: &[u8]) -> Inventory {
        let mut f = tempfile::tempfile().unwrap();
        f.write_all(data).unwrap();
        f.rewind().unwrap();
        inventory(Path::new(name), &mut f, &false.into()).unwrap()
    }

    #[test]
    fn board_counts_do_not_require_package_geometry() {
        let eagle = read(
            "demo.brd",
            br#"<eagle version="7"><drawing><board><plain>
        <wire x1="-4" y1="1" x2="8" y2="5" layer="20"/>
        <wire x1="0" y1="0" x2="100" y2="200" layer="21"/></plain>
        <elements><element name="R1"/></elements>
        <signals><signal name="S"><via/></signal></signals></board></drawing></eagle>"#,
        );
        assert_eq!(eagle.size, Some([12., 4.]));
        assert_eq!(
            (eagle.components, eagle.nets, eagle.vias),
            (Some(1), Some(1), Some(1))
        );
        let pads=read("demo.ASC",b"!PADS-POWERPCB-V10.0\nMAXIMUMLAYER 4\n*PART* ITEMS\n*REMARK* name\nU1 QFN 20 20 0 U N\nVALUE 0 0 0 0 0\n*NET*\n*SIGNAL* GND\n*SIGNAL* GND\n");
        assert_eq!(
            (pads.components, pads.nets, pads.copper),
            (Some(1), Some(1), Some(4))
        );
    }

    #[test]
    fn simulation_inventory_handles_large_sparse_files_and_keeps_includes_inert() {
        let mut f = tempfile::tempfile().unwrap();
        f.write_all(b"Title: Example\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\nNo. Points: 50000000\nVariables:\n0 time time\n1 V(out) voltage\nBinary:\n").unwrap();
        f.set_len(600_000_000).unwrap();
        f.rewind().unwrap();
        let h = inventory(Path::new("large.raw"), &mut f, &false.into()).unwrap();
        assert_eq!((h.points, h.variables), (Some(50_000_000), Some(2)));
        assert_eq!(h.analysis, "Transient Analysis");
        let net=read("divider.cir",b"Voltage divider\n.include missing.lib\n.param r=1k\nV1 i 0 3\nR1 i o r\nR2 o 0 r\n.op\n.end");
        assert_eq!(net.components, Some(3));
        assert_eq!(net.parameterized, Some(true));
    }

    #[test]
    fn mask_inventory_requires_complete_records_and_counts_distinct_layers() {
        let mut stream = b"\0\x06\0\x02\x02X\0\x1c\x01\x02".to_vec();
        stream.extend_from_slice(&[0; 24]);
        stream.extend_from_slice(b"\0\x08\x02\x06demo\0\x1c\x05\x02");
        stream.extend_from_slice(&[0; 24]);
        stream
            .extend_from_slice(b"\0\x06\x0d\x02\0\x03\0\x06\x0d\x02\0\x03\0\x04\x07\0\0\x04\x04\0");
        let layout = read("chip.gds", &stream);
        assert_eq!(layout.title, "demo");
        assert_eq!((layout.cells, layout.layers), (Some(1), Some(1)));
        stream.pop();
        assert!(
            chips::read(
                &stream,
                &mut Inventory {
                    format: "GDSII",
                    ..Default::default()
                },
                &false.into()
            )
            .is_err()
        );
        let cif = read(
            "layout.cif",
            b"(test; DS 9;); DS 1; L FOO; B 10 20 0 0; DF; E",
        );
        assert_eq!((cif.cells, cif.layers), (Some(1), Some(1)));
        let lef = read(
            "logic.lef",
            b"VERSION 5.8 ;\nMACRO inv\n CLASS CORE ;\n LAYER M1 ;\nEND inv\n",
        );
        assert_eq!((lef.cells, lef.layers), (Some(1), Some(1)));
        let def = read(
            "logic.def",
            b"DESIGN logic ;\nCOMPONENTS 42 ;\nNETS 72 ;\nPINS 6 ;\nEND DESIGN",
        );
        assert_eq!(
            (def.components, def.nets, def.pins),
            (Some(42), Some(72), Some(6))
        );
        let oas = read("test.oas", b"%SEMI-OASIS\r\n\x01\x031.0");
        assert_eq!(oas.version, "1.0");
        assert!(oas.cells.is_none());
    }

    #[test]
    fn bounded_project_inventory_does_not_extrapolate_from_partial_inputs() {
        let project=read("board.json",br#"{"head":{"docType":"3","editorVersion":"6.0"},"shape":["VIA~10","LIB~A","LIB~B","TRACK~1"]}"#);
        assert_eq!((project.components, project.vias), (Some(2), Some(1)));
        let mut f = tempfile::tempfile().unwrap();
        f.set_len(32 << 20).unwrap();
        let path = Path::new("big.kicad_pcb");
        let info = inventory(path, &mut f, &false.into()).unwrap();
        assert_eq!(info.components, None);
        assert!(inventory(path, &mut f, &true.into()).is_err());
    }
}
