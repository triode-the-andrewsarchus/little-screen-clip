//! Resolve overloaded design suffixes by header before claiming an attachment.
//! Directory enumeration, Canvas and Compare use the same small read as Files.
use super::{
    Document, altium, chip, fabrication, foreign, interchange, layout, legacy, projects, sheets,
    simulation, sketch,
};
use crate::file_source::ReadCheck;
use std::{
    fs::File,
    os::unix::fs::FileExt,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const PREFIX: usize = 8192;
pub fn candidate(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|v| v.eq_ignore_ascii_case("netlist.log"))
        || legacy::candidate(path)
        || projects::candidate(path)
        || foreign::candidate(path)
        || interchange::candidate(path)
        || altium::candidate(path)
        || path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "cir"
                        | "ads"
                        | "gh"
                        | "ghx"
                        | "slvs"
                        | "gds"
                        | "gds2"
                        | "gdsii"
                        | "strm"
                        | "oas"
                        | "oasis"
                        | "cif"
                        | "lef"
                        | "def"
                        | "lht"
                        | "xml"
                        | "cvg"
                        | "ipc2581"
                        | "ipc-2581"
                        | "odb"
                        | "odb++"
                        | "tar"
                        | "tgz"
                        | "gz"
                        | "sch"
                        | "lbr"
                        | "sym"
                        | "csa"
                        | "schdoc"
                        | "cad"
                        | "gcd"
                        | "dsn"
                        | "net"
                        | "ckt"
                        | "psp"
                        | "lib"
                        | "sub"
                )
            })
}

pub fn identified(path: &Path, cancel: &AtomicBool) -> bool {
    if !candidate(path) {
        return false;
    }
    let Ok((file, source)) = ReadCheck::default().open(path, None, cancel) else {
        return false;
    };
    identify_file(path, &file, cancel) && source.check_file(&file).is_ok()
}

pub fn identify_file(path: &Path, file: &File, cancel: &AtomicBool) -> bool {
    if !candidate(path) || cancel.load(Ordering::Relaxed) {
        return false;
    }
    let mut buf = [0; PREFIX];
    file.read_at(&mut buf, 0)
        .is_ok_and(|n| recognizes(path, &buf[..n]))
}

type Detect = fn(&Path, &[u8]) -> Option<&'static str>;
type ReadDrawing = fn(&Path, &[u8], &AtomicBool) -> Result<super::drawing::Drawing, String>;

// Keep registration and dispatch in one place. The board converter and
// SPICE readers produce their existing document types instead of a drawing.
const READERS: &[(Detect, ReadDrawing)] = &[
    (interchange::detect, interchange::read),
    (legacy::detect, legacy::read),
    (projects::detect, projects::read),
    (sketch::detect, sketch::read),
    (layout::detect, layout::read),
    (altium::detect, altium::read),
    (fabrication::detect, fabrication::read),
    (chip::detect, chip::read),
    (sheets::detect, sheets::read),
    (simulation::detect, simulation::read),
];

enum Reader {
    Board,
    Drawing(ReadDrawing),
    Spice,
}

fn reader(path: &Path, bytes: &[u8]) -> Option<(&'static str, Reader)> {
    let head = &bytes[..bytes.len().min(PREFIX)];
    if let Some(name) = foreign::detect(path, head) {
        return Some((name, Reader::Board));
    }
    for &(detect, read) in READERS {
        if let Some(name) = detect(path, head) {
            return Some((name, Reader::Drawing(read)));
        }
    }
    spice(path, head).then_some(("SPICE Netlist", Reader::Spice))
}

pub(super) fn name(path: &Path, bytes: &[u8]) -> Option<&'static str> {
    reader(path, bytes).map(|(label, _)| label)
}

pub fn recognizes(path: &Path, prefix: &[u8]) -> bool {
    reader(path, prefix).is_some()
}

fn spice(path: &Path, head: &[u8]) -> bool {
    if !path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
        matches!(
            s.to_ascii_lowercase().as_str(),
            "net" | "ckt" | "psp" | "lib" | "sub"
        )
    }) {
        return false;
    }
    let text = String::from_utf8_lossy(head).to_ascii_lowercase();
    text.lines().any(|l| {
        let l = l.trim();
        l.starts_with(".subckt ")
            || l.starts_with(".model ")
            || l.starts_with("* pspice")
            || l.starts_with(".tran ")
            || l.starts_with(".ac ")
            || l.starts_with(".dc ")
    })
}

pub(super) fn parse(path: &Path, bytes: &[u8], cancel: &AtomicBool) -> Result<Document, String> {
    super::check_cancelled(cancel, "Design import cancelled")?;
    if bytes.len() > super::MAX_BYTES {
        return Err("Design exceeds the 32 MiB import limit".into());
    }
    let drawing = match reader(path, bytes).ok_or("Unrecognized design header")?.1 {
        Reader::Drawing(read) => read(path, bytes, cancel)?,
        Reader::Board => return foreign::read(path, bytes, cancel),
        Reader::Spice => {
            return super::spice::SpiceNetlistDocument::parse(path, bytes, cancel)
                .map(|doc| Document::SpiceNetlist(Box::new(doc)));
        }
    };
    Ok(Document::Drawing(Box::new(drawing.finish(bytes)?)))
}
