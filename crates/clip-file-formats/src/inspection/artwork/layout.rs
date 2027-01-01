//! Read only layout metadata and saved artwork. Asset names are reported as
//! references; no item in a package can cause an external file to be opened.
mod idml;
mod sketch;

use super::{AtomicBool, Drawing, Element, File, Inspection};
use little_clip_core::zip_content;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::Ordering,
};

type Result<T> = std::result::Result<T, String>;
type Color = [u8; 3];

struct Package<'a> {
    zip: zip::ZipArchive<File>,
    keys: BTreeSet<String>,
    remaining: usize,
    cancel: &'a AtomicBool,
}

impl Package<'_> {
    fn read(&mut self, path: &str) -> Result<Vec<u8>> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err("Layout preview cancelled".into());
        }
        let data = zip_content::entry(&mut self.zip, path, self.remaining.min(16 << 20))?;
        self.remaining -= data.len();
        Ok(data)
    }
}

#[derive(Default)]
struct Resources {
    fonts: BTreeSet<String>,
    swatches: BTreeMap<String, Color>,
}

impl Resources {
    fn emit(self, doc: &mut Drawing) {
        for (name, rgb) in self.swatches {
            if !doc.element(
                name,
                "Swatch",
                format!("{rgb:?}"),
                Element {
                    sheet: None,
                    bounds: None,
                    color: Some(rgb),
                },
            ) {
                break;
            }
        }
        for font in self.fonts {
            if !doc.row(font, "Font", "", None) {
                break;
            }
        }
    }
}

fn open<'a>(file: &File, cancel: &'a AtomicBool, budget: usize) -> Result<Package<'a>> {
    let zip = zip_content::package_archive(file.try_clone().map_err(|e| e.to_string())?, 0)?;
    if zip.len() > 20_000 {
        return Err("Too many layout package entries".into());
    }
    let keys = zip
        .file_names()
        .map(|name| name.map(|s| s.into_owned()).map_err(|e| e.to_string()))
        .collect::<Result<BTreeSet<_>>>()?;
    Ok(Package {
        zip,
        keys,
        remaining: budget,
        cancel,
    })
}

#[derive(Default)]
pub struct LayoutInfo {
    pub pages: Option<usize>,
    pub layers: Option<usize>,
    pub artboards: Option<usize>,
    pub records: Option<usize>,
    pub paths: Option<usize>,
    pub objects: Option<usize>,
    pub links: Option<usize>,
    pub components: Option<usize>,
    pub spreads: Option<usize>,
    pub frames: Option<usize>,
    pub fonts: Option<usize>,
    pub swatches: Option<usize>,
    pub styles: Option<usize>,
    pub title: String,
    pub version: String,
    pub paper_points: Option<[f64; 2]>,
}

pub fn layout_info(file: &File, ext: &str, cancel: &AtomicBool) -> Result<LayoutInfo> {
    match ext {
        "cdr" | "ai" | "wmf" | "emf" | "cgm" | "eps" => super::vector::inventory(file, ext, cancel),
        "wfm" => super::vector::inventory(file, "wmf", cancel),
        "idml" => idml::info(&mut open(file, cancel, 6 << 20)?),
        "sketch" => sketch::info(&mut open(file, cancel, 6 << 20)?),
        "odg" | "otg" => open_document(&mut open(file, cancel, 6 << 20)?),
        _ => Err("Unknown layout".into()),
    }
}

fn open_document(source: &mut Package) -> Result<LayoutInfo> {
    let bytes = source.read("content.xml")?;
    let doc = crate::xml(&bytes)?;
    let mut pages = 0;
    let mut frames = 0;
    let mut paths = 0;
    let mut objects = 0;
    for node in doc.descendants().filter(roxmltree::Node::is_element) {
        match node.tag_name().name() {
            "page" => pages += 1,
            "path" | "polygon" | "polyline" => {
                paths += 1;
                objects += 1
            }
            "frame" => {
                frames += 1;
                objects += 1
            }
            "rect" | "ellipse" | "circle" | "line" | "custom-shape" | "connector" => objects += 1,
            _ => {}
        }
    }
    Ok(LayoutInfo {
        pages: Some(pages),
        frames: Some(frames),
        paths: Some(paths),
        objects: Some(objects),
        ..Default::default()
    })
}

pub(super) fn read(file: &File, ext: &str, cancel: &AtomicBool) -> Result<Inspection> {
    let mut source = open(file, cancel, 32 << 20)?;
    let mut resources = Resources::default();
    let mut doc = match ext {
        "idml" => idml::read(&mut source, &mut resources)?,
        _ => sketch::read(&mut source, &mut resources)?,
    };
    resources.emit(&mut doc);
    doc.finish()
}
