//! Refine ambiguous type groups in the same bounded jobs as sortable tags.
//! A negative probe must leave the ordinary image, code or spreadsheet intact.
use super::{Category, Entry, Summary};
use crate::file_manager::{multisample, reference};
use clip_file_formats::{cartridge, character_card::ImageMetadata, inspection, workflow::Graph};
use little_clip_core::{diagram, file_format, geography::trajectory::Trajectory};
use std::{fs::File, io::BufReader, os::unix::fs::FileExt, sync::atomic::AtomicBool};

#[derive(Clone, Copy)]
enum Probe {
    Image,
    Electronics,
    Cartridge,
    Sampler,
    Trajectory,
    Drawing,
    Header,
}

fn kind(entry: &Entry) -> Option<Probe> {
    let path = &entry.path;
    if entry.is_eda() {
        return matches!(
            file_format::lowercase_extension(path).as_deref(),
            Some("asc" | "txt" | "dsn" | "plt")
        )
        .then_some(Probe::Electronics);
    }
    if entry
        .document_format()
        .is_some_and(file_format::Format::is_engineering)
    {
        return None;
    }
    if inspection::boot::candidate(path).is_some() || inspection::profile::candidate(path) {
        return Some(Probe::Header);
    }
    let ext = file_format::lowercase_extension(path)?;
    Some(match ext.as_ref() {
        "png" | "webp" => Probe::Image,
        "xml" | "json" | "json5" | "yaml" | "yml" | "dsl" | "tex" | "diag" | "edn" | "bf"
        | "bob" | "mmd" | "dot" => Probe::Drawing,
        "tif" | "tiff" | "geotiff" | "geotif" | "cog" | "hgt" | "asc" | "grd" | "bt" | "scala"
        | "ase" | "img" | "nc" | "mat" | "key" | "mpd" | "pfm" | "exs" | "hex" | "dts" | "bit"
        | "sof" | "svf" | "map" => Probe::Header,
        "sfz" | "dspreset" | "sf2" | "multisample" | "dslibrary" | "xrni"
            if entry.size_bytes <= 4 << 20 =>
        {
            Probe::Sampler
        }
        _ if cartridge::Platform::for_path(path).is_some() => Probe::Cartridge,
        _ if Trajectory::is_candidate(path) => Probe::Trajectory,
        _ => return None,
    })
}

pub(in crate::file_manager) fn candidate(entry: &Entry) -> bool {
    kind(entry).is_some()
}

pub(super) fn probe(entry: &Entry, cancel: &AtomicBool) -> Result<Option<Summary>, String> {
    let Some(kind) = kind(entry) else {
        return Ok(None);
    };
    match kind {
        Probe::Cartridge => {
            let rom = cartridge::Document::read(&entry.path, cancel)?;
            return Ok(Some(Summary {
                title: rom.title,
                console: Some(cartridge::platform_name(rom.platform)),
                ..Default::default()
            }));
        }
        Probe::Sampler => {
            return multisample::inventory(&entry.path, cancel)
                .map(|(instruments, regions)| Some(mapping(instruments, regions)));
        }
        _ => {}
    }
    let (mut file, source) =
        crate::file_source::ReadCheck::default().open(&entry.path, None, cancel)?;
    let summary = match kind {
        Probe::Image => image(&file, cancel),
        Probe::Electronics => {
            let mut head = [0; 8192];
            let n = file.read_at(&mut head, 0).map_err(|e| e.to_string())?;
            let prefix = &head[..n];
            if little_clip_core::eda::is_sheet_header(&entry.path, prefix) {
                Some(group(Category::Schematic))
            } else if little_clip_core::eda::spice::looks_like_ltspice_plt(prefix) {
                Some(group(Category::Circuit))
            } else {
                None
            }
        }
        Probe::Header => header(entry, &file, cancel).map(group),
        Probe::Drawing | Probe::Trajectory => {
            if let Some(track) = Trajectory::read_open_file(&entry.path, &mut file, cancel)? {
                Some(Summary {
                    track_times: Some(track.range()),
                    positions: Some(track.positions().count() as u64),
                    ..group(Category::Orbit)
                })
            } else if matches!(kind, Probe::Drawing) {
                drawing(entry, &mut file, cancel)
            } else {
                None
            }
        }
        _ => None,
    };
    source.check_file(&file)?;
    Ok(summary)
}

fn group(family: Category) -> Summary {
    Summary {
        family: Some(family),
        ..Default::default()
    }
}

fn mapping(instruments: usize, regions: usize) -> Summary {
    Summary {
        instruments: Some(instruments as u64),
        regions: Some(regions as u64),
        ..group(Category::Multisample)
    }
}

fn workflow(graph: &Graph) -> Summary {
    Summary {
        nodes: Some(graph.nodes.len() as u64),
        links: Some(graph.edges.len() as u64),
        ..group(Category::Workflow)
    }
}

fn image(file: &File, cancel: &AtomicBool) -> Option<Summary> {
    let data = ImageMetadata::read(&mut BufReader::new(file), cancel);
    if let Some(card) = data.card {
        return Some(Summary {
            title: card.name,
            author: card.creator,
            greetings: Some(card.greetings as u64),
            lore: Some(card.lore as u64),
            ..group(Category::CharacterCard)
        });
    }
    data.workflow.as_deref().map(workflow)
}

fn header(entry: &Entry, file: &File, cancel: &AtomicBool) -> Option<Category> {
    let path = &entry.path;
    match file_format::lowercase_extension(path)
        .as_deref()
        .unwrap_or_default()
    {
        "ase" | "exs" => {
            let mut head = [0; 6];
            file.read_exact_at(&mut head, 0).ok()?;
            match (path.extension()?, head) {
                (ext, [_, _, _, _, 0xe0, 0xa5]) if ext.eq_ignore_ascii_case("ase") => {
                    Some(Category::Sprite)
                }
                (ext, [0 | 1, 1, 0, ..]) if ext.eq_ignore_ascii_case("exs") => {
                    Some(Category::Multisample)
                }
                _ => None,
            }
        }
        _ => match reference::probe::recognize(file, path, cancel)? {
            "geotiff" | "srtm" | "arcgrid" => Some(Category::RasterMap),
            tag if tag.starts_with("gdal-") => Some(Category::RasterMap),
            "pfm" => Some(Category::Font),
            "key" => Some(Category::Presentation),
            "img" => Some(Category::Disk),
            "mat" | "nc" => Some(Category::Array),
            "mpd" => Some(Category::Playlist),
            "scala" => Some(Category::Notation),
            "hex" | "dts" | "bit" | "sof" | "svf" => Some(Category::Firmware),
            "map" => Some(Category::Firmware),
            tag if tag.starts_with("boot-") => Some(Category::Firmware),
            tag if tag.starts_with("capture-") => Some(Category::Diagnostics),
            _ => None,
        },
    }
}

fn drawing(entry: &Entry, file: &mut File, cancel: &AtomicBool) -> Option<Summary> {
    let mut head = vec![0; entry.size_bytes.min(65536) as usize];
    file.read_exact_at(&mut head, 0).ok()?;
    let path = &entry.path;
    let text = String::from_utf8_lossy(&head);
    if diagram::Format::from_source_path(path, &text).is_some() {
        return Some(group(Category::Diagram));
    }
    if path.extension()?.eq_ignore_ascii_case("xml")
        && (text.contains("<DecentSampler") || text.contains("<multisample"))
    {
        let (instruments, regions) = multisample::inventory(path, cancel).ok()?;
        return (regions > 0).then(|| mapping(instruments, regions));
    }
    if !path.extension()?.eq_ignore_ascii_case("json") {
        return None;
    }
    if let Some(program) = visual_program(file, &text, cancel) {
        return Some(program);
    }
    Graph::read_json(path, file, entry.size_bytes, cancel)
        .as_ref()
        .map(workflow)
}

fn visual_program(file: &mut File, text: &str, cancel: &AtomicBool) -> Option<Summary> {
    use std::io::Seek;
    if !["\"wires\"", "\"connections\"", "\"blocks\""]
        .iter()
        .any(|key| text.contains(key))
    {
        return None;
    }
    file.rewind().ok()?;
    let report = inspection::read_strip(file, "blocks", cancel).ok()?.report;
    let mut result = group(Category::Workflow);
    if let inspection::Visual::Graph(graph) = report.visual {
        result.nodes = Some(graph.nodes.len() as u64);
        result.links = Some(graph.edges.len() as u64);
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_manager::{
        filesystem::read_directory,
        metadata::{self, Field, Metadata},
        sorting,
    };
    use std::fs;

    fn tagged_png(chunk: &[u8]) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend((chunk.len() as u32).to_be_bytes());
        let mut crc = flate2::Crc::new();
        crc.update(b"tEXt");
        crc.update(chunk);
        bytes.extend(b"tEXt");
        bytes.extend(chunk);
        bytes.extend(crc.sum().to_be_bytes());
        bytes
    }

    #[test]
    fn matching_headers_refine_only_the_current_revision_and_sort_as_one_group() {
        let root = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        for (name, data) in [
            ("scale.scala", "Just intervals\n2\n3/2\n2/1\n"),
            ("code.scala", "object Test extends App { println(42) }"),
            (
                "track.csv",
                "# Sun-centered J2000 ecliptic\nutc,x_au,y_au,z_au\n2024-01-01T00:00:00Z,1,0,0\n2024-01-02T00:00:00Z,1,1,0",
            ),
            ("data.csv", "utc,x,y\n10,20,30\n"),
            (
                "graph.json",
                r#"{"nodes":[{"id":1,"type":"Resize","pos":[20,30]}],"links":[]}"#,
            ),
            (
                "vector.xml",
                r#"<mxfile><diagram><mxGraphModel/></diagram></mxfile>"#,
            ),
        ] {
            fs::write(root.path().join(name), data).unwrap();
        }
        for (file, count) in [("first.png", 11), ("second.png", 2)] {
            let body = serde_json::json!({
                "name":"Test", "first_mes":"Hello", "creator":"Studio", "description":"A sample",
                "alternate_greetings":vec!["Hello again"; count-1],
                "character_book":{"entries":[{}, {}, {}]}
            });
            fs::write(
                root.path().join(file),
                tagged_png(format!("chara\0{body}").as_bytes()),
            )
            .unwrap();
        }
        let mut dir = read_directory(root.path(), &cancel).unwrap();
        let mut meta = Metadata::default();
        meta.configure(&dir.path, &Default::default());
        for entry in &dir.entries {
            assert!(metadata::eligible(entry));
            meta.values
                .insert(metadata::key(entry), metadata::read::load(entry, &cancel));
        }
        meta.classify(&dir);
        let id = |name: &str| dir.entries.iter().position(|e| e.name == name).unwrap();
        for (name, group) in [
            ("first.png", Category::CharacterCard),
            ("scale.scala", Category::Notation),
            ("code.scala", Category::Text),
            ("graph.json", Category::Workflow),
            ("track.csv", Category::Orbit),
            ("data.csv", Category::Spreadsheet),
            ("vector.xml", Category::Diagram),
        ] {
            assert_eq!(meta.families[id(name)], group, "{name}");
        }
        let card = id("first.png");
        assert_eq!(meta.cell(&dir.entries[card], Field::Creator), "Studio");
        assert_eq!(meta.cell(&dir.entries[card], Field::Greetings), "11");
        assert_eq!(meta.cell(&dir.entries[card], Field::Lore), "3");
        assert_eq!(meta.cell(&dir.entries[id("graph.json")], Field::Nodes), "1");
        assert_eq!(
            meta.cell(&dir.entries[id("track.csv")], Field::Positions),
            "2"
        );
        let mut visible = (0..dir.entries.len()).collect::<Vec<_>>();
        sorting::Sort {
            column: sorting::Column::Type,
            descending: false,
        }
        .apply(&dir, &mut visible, Some(&meta.families));
        meta.toggle_sort(Category::CharacterCard, Field::Greetings);
        meta.order(&dir, &mut visible);
        assert!(
            visible
                .windows(2)
                .any(|pair| pair == [id("second.png"), card])
        );
        dir.entries[card].revision = dir.entries[card].revision.wrapping_add(1);
        meta.classify(&dir);
        assert_eq!(meta.families[card], Category::Image);
    }
}
