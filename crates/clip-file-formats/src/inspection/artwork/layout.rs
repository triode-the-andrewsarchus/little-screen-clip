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

pub(super) fn read(file: &File, ext: &str, cancel: &AtomicBool) -> Result<Inspection> {
    let zip = zip_content::package_archive(file.try_clone().map_err(|e| e.to_string())?, 0)?;
    if zip.len() > 20_000 {
        return Err("Too many layout package entries".into());
    }
    let keys = zip
        .file_names()
        .map(|name| name.map(|s| s.into_owned()).map_err(|e| e.to_string()))
        .collect::<Result<BTreeSet<_>>>()?;
    let mut source = Package {
        zip,
        keys,
        remaining: 32 << 20,
        cancel,
    };
    let mut resources = Resources::default();
    let mut doc = match ext {
        "idml" => idml::read(&mut source, &mut resources)?,
        _ => sketch::read(&mut source, &mut resources)?,
    };
    resources.emit(&mut doc);
    doc.finish()
}
