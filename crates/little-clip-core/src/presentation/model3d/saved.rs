//! Document previews saved by CAD and BIM applications. These readers never
//! open linked models, recompute features or present the image as geometry.
mod acis;
mod compound;
mod creo;
pub use creo::creo_extension;
mod drawings;
mod package;
#[cfg(test)]
mod tests;

use crate::{
    ImageThumbnail,
    compound::{PNG, locate, u32_at, wide},
};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// Maximum admitted document snapshot, including any compressed package.
pub const MAX_BYTES: usize = 64 << 20;
const IMAGE_BYTES: usize = 8 << 20;
const ZIP: &[u8] = b"PK\x03\x04";
const OLE: &[u8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";
const SLDBLOCK: &[u8] = b"\x14\0\x06\0\x08\0";
const SKP: &[u8] = b"\xff\xfe\xff\x0eS\0k\0e\0t\0c\0h\0U\0p\0 \0M\0o\0d\0e\0l\0";

/// A saved view may be absent even when the container has useful properties.
#[derive(Default, Debug, Clone)]
pub struct Preview {
    pub title: String,
    pub image: Option<ImageThumbnail>,
    pub details: Vec<(String, String)>,
    pub notes: Vec<String>,
}

/// Collects the saved views of individual sections for a document viewer.
#[derive(Default)]
pub struct Sheets {
    /// Each image is paired with its row in [`Preview::details`]. A standalone
    /// cover has no row. The first image also supplies the strip preview.
    pub images: Vec<(Option<usize>, ImageThumbnail)>,
    /// The reader skipped one or more images that were unreadable or over budget.
    pub limited: bool,
}

impl Preview {
    fn describe_picture(&mut self) {
        if let Some(image) = &self.image {
            self.details.push((
                "Preview".into(),
                format!("{} × {} px", image.width, image.height),
            ));
        } else {
            self.notes
                .push("No supported saved picture was found.".into());
        }
        self.notes.push(
            "Saved document data only. Linked files and live geometry are unavailable.".into(),
        );
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Revit,
    Inventor,
    Edge,
    Drawing,
    Sketchup,
    Fusion,
    FusionSet,
    Dwf,
    ThreeDXml,
    Catia,
    Archicad,
    Sat,
    Sab,
    Creo,
}

fn identify(path: &Path) -> Option<(Kind, &'static str)> {
    use Kind::*;
    Some(
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "sat" => (Sat, "ACIS text model"),
            "sab" => (Sab, "ACIS binary model"),
            "rvt" => (Revit, "Revit project"),
            "rfa" => (Revit, "Revit family"),
            "ipt" => (Inventor, "Inventor part"),
            "iam" => (Inventor, "Inventor assembly"),
            "idw" => (Inventor, "Inventor drawing"),
            "par" => (Edge, "Solid Edge part"),
            "asm" => (Edge, "Solid Edge assembly"),
            "psm" => (Edge, "Solid Edge sheet metal"),
            "dft" => (Edge, "Solid Edge draft"),
            "slddrw" => (Drawing, "SolidWorks drawing"),
            "skp" => (Sketchup, "SketchUp model"),
            "f3d" => (Fusion, "Fusion design"),
            "f3z" => (FusionSet, "Fusion distributed design"),
            "dwf" | "dwfx" => (Dwf, "Design Web Format"),
            "3dxml" => (ThreeDXml, "3D XML product"),
            "catpart" => (Catia, "CATIA part"),
            "catproduct" => (Catia, "CATIA product"),
            "catdrawing" => (Catia, "CATIA drawing"),
            "pln" => (Archicad, "Archicad project"),
            "pla" => (Archicad, "Archicad archive"),
            _ => return None,
        },
    )
}

/// Cheap suffix hint. Several names, in particular .asm, have other meanings.
pub fn candidate(path: &Path) -> bool {
    identify(path).is_some() || creo_extension(path).is_some()
}

/// Check the container signature before claiming an ambiguous suffix.
pub fn detect(path: &Path, prefix: &[u8]) -> Option<&'static str> {
    classify(path, prefix).map(|(_, label)| label)
}

fn classify(path: &Path, prefix: &[u8]) -> Option<(Kind, &'static str)> {
    use Kind::*;
    if prefix.starts_with(b"#UGC:") {
        return creo::title(path, prefix).map(|label| (Creo, label));
    }
    let (kind, label) = identify(path)?;
    let valid = match kind {
        Creo => false,
        Sat | Sab => acis::detect(prefix, matches!(kind, Sab)),
        Revit | Inventor | Edge => prefix.starts_with(OLE),
        Drawing => prefix.starts_with(OLE) || locate(prefix, SLDBLOCK, 128).is_some(),
        Sketchup => prefix.starts_with(SKP),
        Fusion | FusionSet | ThreeDXml => prefix.starts_with(ZIP),
        Dwf => prefix.starts_with(b"(DWF V") || prefix.starts_with(ZIP),
        Catia => prefix.starts_with(b"V5_CFV2\0"),
        Archicad => prefix.starts_with(b"ROF FDB "),
    };
    valid.then_some((kind, label))
}

/// Read CAD document properties without decoding pictures, meshes or sheets.
///
/// # Errors
/// Returns an error for invalid, oversized or cancelled input.
pub fn properties(
    path: &Path,
    bytes: &[u8],
    cancel: &AtomicBool,
) -> Result<Vec<(String, String)>, String> {
    cancelled(cancel)?;
    if bytes.len() > 16 << 20 {
        return Err("CAD metadata exceeds the read limit".into());
    }
    let mut view = Preview::default();
    let kind = classify(path, bytes).map(|p| p.0);
    match kind {
        Some(Kind::Sat | Kind::Sab) => {
            acis::inspect(&mut view, bytes, matches!(kind, Some(Kind::Sab)), cancel)?
        }
        Some(Kind::Dwf) => {
            let at = locate(bytes, ZIP, 160).ok_or("Missing CAD package")?;
            let mut zip = package::dwf::open(&mut view, bytes, at)?;
            package::dwf::inspect(&mut view, &mut zip, cancel, None, false)?;
        }
        Some(k @ (Kind::Inventor | Kind::Revit | Kind::Edge | Kind::Drawing))
            if bytes.starts_with(OLE) =>
        {
            compound::inspect(&mut view, k, bytes, cancel, false)?
        }
        _ if bytes.starts_with(OLE) => compound::summary(&mut view, bytes)?,
        _ => (),
    }
    cancelled(cancel)?;
    Ok(view.details)
}

/// Inspect a guarded snapshot without resolving any path contained in it.
///
/// # Errors
/// Rejects cancelled, oversized, unrelated and malformed documents.
pub fn read(path: &Path, bytes: &[u8], cancel: &AtomicBool) -> Result<Preview, String> {
    inspect(path, bytes, cancel, None)
}

/// Reads a document with its available sheet thumbnails under a shared budget.
///
/// # Errors
/// Returns the same document and cancellation errors as [`read`].
pub fn read_with_sheets(
    path: &Path,
    bytes: &[u8],
    cancel: &AtomicBool,
) -> Result<(Preview, Sheets), String> {
    let mut sheets = Sheets::default();
    let view = inspect(path, bytes, cancel, Some(&mut sheets))?;
    if sheets.images.is_empty()
        && let Some(image) = &view.image
    {
        sheets.images.push((None, image.clone()));
    }
    Ok((view, sheets))
}

fn inspect(
    path: &Path,
    bytes: &[u8],
    cancel: &AtomicBool,
    sheets: Option<&mut Sheets>,
) -> Result<Preview, String> {
    use Kind::*;
    cancelled(cancel)?;
    if bytes.len() > MAX_BYTES {
        return Err("Invalid CAD container or larger than 64 MiB".into());
    }
    let (kind, name) = classify(path, bytes).ok_or("Unknown CAD document")?;
    let mut view = Preview {
        title: name.into(),
        image: None,
        details: vec![],
        notes: vec![],
    };
    match kind {
        Sat | Sab => {
            acis::inspect(&mut view, bytes, matches!(kind, Sab), cancel)?;
            cancelled(cancel)?;
            return Ok(view);
        }
        Drawing if !bytes.starts_with(OLE) => drawings::solidworks(&mut view, bytes, cancel)?,
        Revit | Inventor | Edge | Drawing => {
            compound::inspect(&mut view, kind, bytes, cancel, true)?
        }
        Creo => creo::inspect(&mut view, path, bytes, cancel)?,
        Catia => drawings::catia(&mut view, bytes)?,
        Archicad => drawings::archicad(&mut view, bytes, cancel)?,
        Sketchup | Fusion | FusionSet | Dwf | ThreeDXml => {
            package::inspect(&mut view, kind, bytes, cancel, sheets)?
        }
    }
    cancelled(cancel)?;
    view.describe_picture();
    Ok(view)
}

fn cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("CAD inspection cancelled".into())
    } else {
        Ok(())
    }
}

/// Decode only known image encodings at validated preview locations. No SVG,
/// external image converters or fallback document detection here.
fn picture(data: &[u8]) -> Option<ImageThumbnail> {
    let data = &data[..data.len().min(IMAGE_BYTES)];
    let image = crate::compound::decode_picture(data, 4096, 64 << 20)?;
    let rgba = if image.width().max(image.height()) > 1536 {
        image.thumbnail(1536, 1536).to_rgba8()
    } else {
        image.into_rgba8()
    };
    Some(ImageThumbnail::from_rgba(rgba))
}
