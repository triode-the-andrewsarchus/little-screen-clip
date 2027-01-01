//! Saved design declarations for sorting. No conversion, companion reads,
//! simulation, footprint layout, rasterization or renderer cache dependency.
mod boards;
mod electronics;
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
    if size > 4 << 20 {
        return Ok(info);
    }
    let data = read_held_snapshot(file, 4 << 20)
        .map_err(|e| e.to_string())?
        .0;
    match ext.as_ref() {
        "kicad_pro" => project(path, &data, &mut info, cancel)?,
        "kicad_pcb" | "kicad_sch" | "kicad_mod" | "kicad_sym" => {
            boards::kicad(&data, &mut info, cancel)?
        }
        "pcblib" | "schlib" | "schdoc" | "prjpcb" | "pcbdoc" | "cmpcbdoc" | "cspcbdoc"
        | "swpcbdoc" => altium::metrics(&ext, &data, &mut info, cancel)?,
        "json" | "zip" | "epro" | "pdsprj" => electronics::project(&ext, &data, &mut info)?,
        _ => boards::other(&ext, &data, &mut info, cancel)?,
    }
    check_cancelled(cancel, "Design inventory cancelled")?;
    Ok(info)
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
