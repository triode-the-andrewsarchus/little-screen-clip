//! Audacity project data. The caller owns the read-only database and all file guards.
//! The saved project and the recovery document are deliberately distinct.
mod allegro;
mod binary;
mod effects;
pub use effects::{Builtin, Effect, EffectChain};
mod index;
mod samples;
pub mod write;
pub use index::{Block, Index, Part, Source, index};
pub use samples::{load, load_legacy};

use rusqlite::{Connection, OptionalExtension};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub const DOCUMENT_LIMIT: usize = 24 << 20;
const MAX_NODES: usize = 200_000;
const MAX_DEPTH: usize = 64;
const MAX_ATTRS: usize = 256;
type Result<T> = std::result::Result<T, String>;

#[derive(Debug)]
pub struct Element {
    pub tag: Arc<str>,
    attrs: Vec<(Arc<str>, String)>,
    children: Vec<Element>,
}
impl Element {
    pub fn attr(&self, key: &str) -> Option<&str> {
        self.attrs
            .iter()
            // Wave tracks can emit spectrogram gain before mixer gain in AUP4.
            // The last setter wins in Audacity's streaming XML reader.
            .rfind(|(k, _)| k.as_ref() == key)
            .map(|(_, value)| value.as_str())
    }

    pub fn children(&self) -> &[Self] {
        &self.children
    }

    pub fn named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Self> {
        self.children
            .iter()
            .filter(move |child| child.tag.as_ref() == name)
    }

    fn check_root(self) -> Result<Self> {
        if self.tag.as_ref() != "project" {
            return Err("Missing Audacity project root".into());
        }
        Ok(self)
    }
}

/// Identify the project format before handing a pinned SQLite snapshot to the reader.
/// The extension alone cannot distinguish a renamed database.
pub fn format(header: &[u8]) -> Option<u8> {
    if !header.starts_with(b"SQLite format 3\0") || header.get(68..72)? != b"AUDY" {
        return None;
    }
    match header[60] {
        major @ (3 | 4) => Some(major),
        _ => None,
    }
}

/// Reads the committed document. Never substitute an autosave or a history entry.
pub fn saved(db: &Connection, cancel: &AtomicBool) -> Result<Element> {
    check(cancel)?;
    let (dict, doc) = document(db)?;
    binary(&dict, &doc, cancel)
}

/// Read only the two metadata blobs from a connection with SQLite limits enabled.
pub fn document(db: &Connection) -> Result<(Vec<u8>, Vec<u8>)> {
    db.query_row("SELECT dict, doc FROM main.project WHERE id = 1", [], |r| {
        Ok((r.get(0)?, r.get(1)?))
    })
    .optional()
    .map_err(|e| format!("Cannot read Audacity project index: {e}"))?
    .ok_or_else(|| "No saved project. Recover and save it in Audacity first.".into())
}

/// Decode the binary XML used in both AUP3 and AUP4.
pub fn binary(dict: &[u8], doc: &[u8], cancel: &AtomicBool) -> Result<Element> {
    if dict.len().saturating_add(doc.len()) > DOCUMENT_LIMIT {
        return Err("Audacity project index exceeds 24 MiB".into());
    }
    binary::read(dict, doc, cancel)?.check_root()
}

/// Parse an XML AUP index without resolving the project directory or external audio.
pub fn legacy(xml: &[u8], cancel: &AtomicBool) -> Result<Element> {
    check(cancel)?;
    if xml.len() > DOCUMENT_LIMIT {
        return Err("Audacity XML exceeds 24 MiB".into());
    }
    let text = std::str::from_utf8(xml).map_err(|_| "Invalid Audacity XML encoding")?;
    // Audacity 2 emits an external PUBLIC doctype. Leave resolution disabled
    // and reject entity declarations, including internal subsets that expand.
    if text.contains("<!ENTITY") {
        return Err("Audacity XML entities are unsupported".into());
    }
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        nodes_limit: MAX_NODES as u32,
        ..Default::default()
    };
    let doc = roxmltree::Document::parse_with_options(text, options).map_err(|e| e.to_string())?;
    legacy_element(doc.root_element(), 0, cancel)?.check_root()
}

fn legacy_element(
    node: roxmltree::Node<'_, '_>,
    depth: usize,
    cancel: &AtomicBool,
) -> Result<Element> {
    check(cancel)?;
    if depth >= MAX_DEPTH || node.attributes().len() > MAX_ATTRS {
        return Err("Audacity XML structure exceeds limits".into());
    }
    Ok(Element {
        tag: node.tag_name().name().into(),
        attrs: node
            .attributes()
            .map(|a| (a.name().into(), a.value().into()))
            .collect(),
        children: node
            .children()
            .filter(|c| c.is_element())
            .map(|c| legacy_element(c, depth + 1, cancel))
            .collect::<Result<_>>()?,
    })
}

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err("Audacity load cancelled".into())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_project_versions_without_sql() {
        let mut h = [0; 100];
        h[..16].copy_from_slice(b"SQLite format 3\0");
        for v in [3, 4] {
            h[60] = v;
            h[68..72].copy_from_slice(b"AUDY");
            assert_eq!(format(&h), Some(v));
            assert_eq!(format(&h[..71]), None);
            h[70] = 0;
            assert_eq!(format(&h), None);
        }
    }

    #[test]
    fn xml_with_historical_doctype_and_namespace() {
        let project=legacy(br#"<?xml version="1.0"?>
<!DOCTYPE project PUBLIC "-//audacityproject-1.3.0//DTD//EN" "http://audacity.sourceforge.net/xml/audacityproject-1.3.0.dtd">
<project xmlns="http://audacity.sourceforge.net/xml/" rate="44100"><wavetrack name="a&amp;b"/></project>"#,&false.into()).unwrap();
        assert_eq!(project.children()[0].attr("name"), Some("a&b"));
        assert!(
            legacy(
                br#"<!DOCTYPE project [<!ENTITY x "y">]><project a="&x;"/>"#,
                &false.into()
            )
            .is_err()
        );
        assert!(legacy(b"<wat/>", &false.into()).is_err());
        assert!(legacy(b"<project/>", &true.into()).is_err());
    }

    #[test]
    fn missing_save_does_not_guess_from_recovery() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("create table project (id,dict,doc); create table autosave(id,dict,doc); insert into autosave values(1,null,null);").unwrap();
        assert!(saved(&db, &false.into()).unwrap_err().contains("Recover"));
    }

    #[test]
    #[ignore = "Set LITTLE_CLIP_TEST_AUDACITY to a private directory of checkpointed fixtures"]
    fn read_real_saved_projects() {
        let root = std::env::var_os("LITTLE_CLIP_TEST_AUDACITY").unwrap();
        let mut n = 0;
        for entry in std::fs::read_dir(root).unwrap() {
            let path = entry.unwrap().path();
            if !matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("aup3" | "aup4")
            ) {
                continue;
            }
            let mut h = [0; 100];
            std::io::Read::read_exact(&mut std::fs::File::open(&path).unwrap(), &mut h).unwrap();
            assert!(format(&h).is_some(), "{path:?}");
            let db = Connection::open_with_flags(
                format!("file:{}?mode=ro&immutable=1", path.display()),
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
            )
            .unwrap();
            db.set_limit(
                rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH,
                DOCUMENT_LIMIT as i32,
            )
            .unwrap();
            let project = saved(&db, &false.into()).unwrap();
            let i = index(&project, "Test", &false.into()).unwrap();
            println!(
                "{path:?}: {} tracks, {} distinct sources, {} s",
                i.project.tracks.len(),
                i.sources.len(),
                i.project.end()
            );
            let session = load(db, "Test", &false.into()).unwrap();
            for source in session.media.values() {
                let mut pcm = vec![0.; usize::try_from(source.frames().min(256_000)).unwrap()];
                for channel in 0..source.channels() {
                    source.read(channel, 0, &mut pcm).unwrap();
                    assert!(pcm.iter().all(|x| x.is_finite()));
                }
            }
            n += 1;
        }
        assert!(n > 0);
    }

    #[test]
    #[ignore = "Set LITTLE_CLIP_TEST_AUDACITY to the private timewarp-3 and timewarp-4 fixtures"]
    fn real_time_track_matches_stock_audacity_reference() {
        let folder = std::path::PathBuf::from(
            std::env::var_os("LITTLE_CLIP_TEST_AUDACITY").expect("Set the fixture directory"),
        );
        let open = |name: &str| {
            Connection::open_with_flags(
                format!("file:{}?mode=ro&immutable=1", folder.join(name).display()),
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
            )
            .unwrap()
        };
        let cancel = false.into();
        let aup3 = load(open("timewarp-3.aup3"), "Time track", &cancel).unwrap();
        let aup4 = saved(&open("timewarp-4-retained.aup4"), &cancel).unwrap();
        let aup4 = index(&aup4, "Retained draft", &cancel).unwrap();
        assert_eq!(aup3.project.time_warp, aup4.project.time_warp);
        assert_eq!(aup3.project.time_warp.as_ref().unwrap().points().len(), 3);
        let rate = aup3.project.rate;
        let mut renderer = crate::mix::Renderer::new(aup3, rate, 0.).unwrap();
        let mut output = std::io::Cursor::new(Vec::new());
        let frames = renderer.end_frame() as u64;
        crate::wave::export_file(
            &mut renderer,
            frames,
            crate::wave::Depth::Float32,
            &mut output,
            &cancel,
            |_| {},
        )
        .unwrap();
        assert_eq!(output.position(), output.get_ref().len() as u64);
        let pcm = wave_data(output.get_ref());
        let wav = std::fs::read(folder.join("timewarp-3-ref.wav")).unwrap();
        let reference = wave_data(&wav);
        assert_eq!(pcm.len(), reference.len());
        assert!(
            pcm == reference,
            "Rendered samples differ from Audacity 3.7.9"
        );
    }

    fn wave_data(wave: &[u8]) -> &[u8] {
        assert_eq!(&wave[..4], b"RIFF");
        assert_eq!(&wave[8..12], b"WAVE");
        let mut chunk = &wave[12..];
        while chunk.len() >= 8 {
            let size = u32::from_le_bytes(chunk[4..8].try_into().unwrap()) as usize;
            if &chunk[..4] == b"data" {
                return &chunk[8..8 + size];
            }
            chunk = &chunk[8 + size + size % 2..];
        }
        panic!("Reference WAV has no PCM data");
    }
}
