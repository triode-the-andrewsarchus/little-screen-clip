//! In-memory browser ordering. No file probing or preview readiness dependencies.
use little_clip_core::file_format::{self, Format};
pub(super) use little_clip_core::natural_sort::natural_cmp;
use std::cmp::Ordering;

use super::{
    FileManager,
    filesystem::{Directory, Entry},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum Column {
    Type,
    #[default]
    Name,
    Size,
    Modified,
    Created,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Sort {
    pub column: Column,
    pub descending: bool,
}

fn extension_key(entry: &Entry) -> String {
    if entry.directory {
        return String::new();
    }
    entry
        .path
        .extension()
        .map(|v| v.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub(super) fn default_group_sort(family: Category) -> Sort {
    if family == Category::Folder {
        Sort {
            column: Column::Name,
            descending: false,
        }
    } else {
        Sort {
            column: Column::Type,
            descending: false,
        }
    }
}

impl Sort {
    /// Use the same classification snapshot for the whole list. Within a
    /// group (None), Type means extension order and never changes the group.
    pub fn apply(
        self,
        directory: &Directory,
        visible: &mut [usize],
        families: Option<&[Category]>,
    ) {
        // Normalize once per entry, rather than allocating inside O(n log n)
        // comparisons. Type categories reuse the browser's path classifiers.
        let mut keys: Vec<_> = visible
            .iter()
            .map(|index| {
                let entry = &directory.entries[*index];
                let kind = families.map(|groups| groups[*index]);
                let ext = (self.column == Column::Type).then(|| extension_key(entry));
                (*index, entry, entry.name.to_lowercase(), kind, ext)
            })
            .collect();
        keys.sort_by(|a, b| {
            let primary = match self.column {
                Column::Name => directed(natural_cmp(&a.2, &b.2), self.descending),
                Column::Type if families.is_none() => directed(a.4.cmp(&b.4), self.descending),
                Column::Type => {
                    directed(a.3.cmp(&b.3), self.descending).then_with(|| a.4.cmp(&b.4))
                }
                Column::Size => available(
                    (!a.1.directory && a.1.warning.is_none()).then_some(a.1.size_bytes),
                    (!b.1.directory && b.1.warning.is_none()).then_some(b.1.size_bytes),
                    self.descending,
                ),
                Column::Created => available(a.1.created_time, b.1.created_time, self.descending),
                Column::Modified => {
                    available(a.1.modified_time, b.1.modified_time, self.descending)
                }
            };
            b.1.directory
                .cmp(&a.1.directory)
                .then(primary)
                .then_with(|| natural_cmp(&a.2, &b.2))
                .then_with(|| a.1.path.cmp(&b.1.path))
        });
        for (slot, (index, ..)) in visible.iter_mut().zip(keys) {
            *slot = index;
        }
    }
}

/// Applies per-family file-column sort overrides inside an already Type-grouped slice.
pub(super) fn apply_group_sorts(
    group_sorts: &std::collections::HashMap<Category, Sort>,
    directory: &Directory,
    visible: &mut [usize],
    families: &[Category],
) {
    if group_sorts.is_empty() {
        return;
    }
    for group in visible.chunk_by_mut(|&a, &b| families[a] == families[b]) {
        let group_family = families[group[0]];
        if let Some(&sort) = group_sorts.get(&group_family) {
            sort.apply(directory, group, None);
        }
    }
}

fn directed(order: Ordering, descending: bool) -> Ordering {
    if descending { order.reverse() } else { order }
}

pub(super) fn available<T: Ord>(a: Option<T>, b: Option<T>, descending: bool) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => directed(a.cmp(&b), descending),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

// Families group related formats; within each non-folder family, members default
// to case-insensitive extension order with natural-name tie-breaking unless overridden.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Category {
    Folder,
    Audio,
    Multisample,
    Notation,
    AudioProject,
    Playlist,
    VcvRack,
    Image,
    CharacterCard,
    Workflow,
    Design,
    Color,
    Brushes,
    Embroidery,
    AnalysisSession,
    Oscilloscope,
    PowerRecording,
    RfSweep,
    LogicCapture,
    PacketCapture,
    CanCapture,
    PulseSignals,
    TagCapture,
    OneWire,
    RadioProgramming,
    Flowgraph,
    IqCapture,
    Video,
    Subtitle,
    Scene,
    Cad,
    Font,
    Geography,
    Eda,
    Scientific,
    Spreadsheet,
    Table,
    Model,
    Diagram,
    Book,
    Presentation,
    Correspondence,
    Sidecar,
    Document,
    Text,
    Chess,
    Cartridge,
    GameData,
    Application,
    Firmware,
    Diagnostics,
    Disk,
    Archive,
    Binary,
    Other,
    System,
}

pub(super) fn family(entry: &Entry) -> Category {
    if entry.directory {
        return Category::Folder;
    }
    if entry.system.is_some() || !entry.regular_file {
        return Category::System;
    }
    let format = entry.document_format();
    if format == Some(Format::Eda)
        && matches!(
            file_format::lowercase_extension(&entry.path).as_deref(),
            Some("gh" | "ghx" | "slvs")
        )
    {
        return Category::Cad;
    }
    if format == Some(Format::Reference) {
        match file_format::artwork_probe_extension(&entry.path) {
            Some("pxd") => return Category::Design,
            Some("wfm" | "dupx") => return Category::Image,
            Some(_) => return Category::Cad,
            None => {}
        }
        if entry
            .path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("pgm"))
        {
            return Category::Multisample;
        }
    }
    format
        .and_then(document_family)
        .or_else(|| artwork_or_project(entry))
        .unwrap_or_else(|| ordinary_family(entry, format))
}

// A document reader describes how to open a file. Only some readers are
// specific enough to identify the group without looking at the source name.
fn document_family(format: Format) -> Option<Category> {
    use Category as C;
    Some(match format {
        Format::Reference => return None,
        Format::Font => C::Font,
        Format::Multisample => C::Multisample,
        Format::Book => C::Book,
        Format::Toolpath => C::Scene,
        Format::Cartridge => C::Cartridge,
        Format::Embroidery => C::Embroidery,
        Format::VcvPatch => C::VcvRack,
        Format::Database => C::Table,
        Format::Spreadsheet => C::Spreadsheet,
        Format::Geography => C::Geography,
        Format::Eda => C::Eda,
        Format::Mail | Format::Calendar => C::Correspondence,
        Format::JsonCanvas | Format::ObsidianBase | Format::Notebook => C::Document,
        Format::Subtitle => C::Subtitle,
        Format::AnalysisSession => C::AnalysisSession,
        Format::Oscilloscope => C::Oscilloscope,
        Format::PowerRecording => C::PowerRecording,
        Format::Touchstone => C::RfSweep,
        Format::LogicCapture => C::LogicCapture,
        Format::PacketCapture => C::PacketCapture,
        Format::CanCapture => C::CanCapture,
        Format::PulseSignals => C::PulseSignals,
        Format::TagCapture => C::TagCapture,
        Format::OneWire => C::OneWire,
        Format::RadioProgramming => C::RadioProgramming,
        Format::Flowgraph => C::Flowgraph,
        Format::IqCapture => C::IqCapture,
    })
}

fn artwork_or_project(entry: &Entry) -> Option<Category> {
    let path = &entry.path;
    if entry.is_brush() {
        return Some(Category::Brushes);
    }
    if entry.is_scene() {
        return Some(scene_family(path));
    }
    if little_clip_core::diagram::Format::from_path(path).is_some()
        || path
            .file_stem()
            .and_then(|stem| std::path::Path::new(stem).extension())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("drawio"))
            && path.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("png") || ext.eq_ignore_ascii_case("svg")
            })
    {
        return Some(Category::Diagram);
    }
    if little_clip_core::document::is_presentation(path) {
        return Some(Category::Presentation);
    }
    if file_format::is_midi(path) {
        return Some(Category::Notation);
    }
    let extension = file_format::lowercase_extension(path)?;
    let ext = match extension.as_ref() {
        "gz" | "xz" | "zst" => file_format::inspection_extension(path).unwrap_or(extension),
        _ => extension,
    };
    named_family(&ext)
}

fn scene_family(path: &std::path::Path) -> Category {
    use little_clip_core::model3d::{ModelFormat as Model, SceneFormat as Scene};
    match Model::from_path(path) {
        Some(
            Model::Dxf
            | Model::Dwg
            | Model::Step
            | Model::StepZip
            | Model::Brep
            | Model::Scad
            | Model::Iges
            | Model::Parasolid
            | Model::Scene(
                Scene::Ifc
                | Scene::IfcZip
                | Scene::Jt
                | Scene::Dgn
                | Scene::Rhino
                | Scene::SolidPart
                | Scene::SolidAssembly,
            ),
        ) => Category::Cad,
        _ => Category::Scene,
    }
}

fn named_family(ext: &str) -> Option<Category> {
    use Category as C;
    Some(match ext {
        "apk" | "appimage" | "appx" | "msix" | "msi" | "deb" | "rpm" | "pkg.tar.zst"
        | "pkg.tar.xz" | "jar" | "war" | "ear" | "crx" | "xpi" => C::Application,
        "s19" | "s28" | "s37" | "srec" | "uf2" | "dtsi" | "dtb" | "svd" => C::Firmware,
        "buildinfo" | "pkginfo" | "install" => C::Application,
        "sfzi" => C::Multisample,
        "torrent" => C::Archive,
        "blocks" | "sb3" => C::Workflow,
        "iso" | "squashfs" | "sqfs" | "dmg" | "chd" | "ova" | "ovf" | "vbox" | "vdi" | "vmdk"
        | "qcow2" => C::Disk,
        "zip" | "tar" | "gz" | "bz2" | "xz" | "zst" | "tgz" | "tbz" | "tbz2" | "txz" | "tzst"
        | "7z" | "rar" | "cab" | "cpio" | "lha" | "lzh" => C::Archive,
        "bdf" | "pcf" | "psf" | "psfu" | "pcf.gz" | "psf.gz" | "psfu.gz" | "fon" | "fnt"
        | "afm" => C::Font,
        "icc" | "icm" | "cube" | "gpl" | "ase" | "act" | "pal" => C::Color,
        "kra" | "ora" | "psd" | "psb" | "xcf" | "ai" | "afdesign" | "afphoto" | "afpub"
        | "clip" | "drm" | "sketch" | "pxm" | "idml" | "aseprite" => C::Design,
        "bpg" | "jxr" | "wdp" | "cdr" | "cgm" | "emf" | "wmf" | "eps" | "dpx" | "heics"
        | "heifs" | "ktx" | "ktx2" | "dds" | "vtf" | "lottie" | "svgz" => C::Image,
        "sat" | "sab" | "rvt" | "rfa" | "ipt" | "iam" | "idw" | "slddrw" | "skp" | "fcstd"
        | "f3d" | "f3z" | "dwf" | "dwfx" | "3dxml" | "catpart" | "catdrawing" | "catproduct"
        | "slvs" | "gh" | "ghx" => C::Cad,
        "lbrn" | "lbrn2" | "ctb" | "photon" | "pws" | "pwma" => C::Scene,
        "pdf" | "djv" | "djvu" | "xps" | "oxps" => C::Book,
        "gslides" => C::Presentation,
        "musicxml" | "mxl" | "abc" | "ly" | "ily" | "mscz" | "scl" => C::Notation,
        "pgn" => C::Chess,
        "gsheet" => C::Spreadsheet,
        "arrow" | "feather" | "parquet" | "duckdb" | "ddb" => C::Table,
        "hdf" | "h4" | "hdf4" | "h5" | "hdf5" | "nc4" | "npy" | "npz" | "zarr" | "grib"
        | "grib2" | "grb" | "grb2" | "fits" | "xisf" | "lscbench" | "lsccapture" | "lscfield"
        | "lsclight" | "lscmask" | "lscstokes" | "bag" | "mcap" | "dcm" | "nii" | "nii.gz"
        | "nrrd" => C::Scientific,
        "gguf" | "onnx" | "safetensors" => C::Model,
        "vcf" | "vcard" | "mbox" => C::Correspondence,
        "m3u" | "m3u8" | "pls" | "xspf" | "asx" | "cue" | "m4s" => C::Playlist,
        "rpp" | "bwproject" | "dawproject" | "als" | "maxpat" | "pd" | "vcvs" | "vcvm" | "sysx"
        | "vstpreset" | "wt" => C::AudioProject,
        "eph" | "horizons" | "oem" | "kvn" => C::Geography,
        "xmind" | "vsd" | "vdx" | "vsdx" => C::Diagram,
        "xmp" | "cpg" | "aae" | "cos" | "pp3" => C::Sidecar,
        "har" => C::PacketCapture,
        "dbc" => C::CanCapture,
        "nbt" | "mcr" | "schematic" | "schem" | "litematic" | "mcworld" | "mctemplate"
        | "mcpack" | "mcaddon" | "godot" | "tres" | "tscn" | "wad" | "pk3" | "pk4" | "vmf"
        | "bsp" | "vpk" | "vmt" => C::GameData,
        _ => return None,
    })
}

fn ordinary_family(entry: &Entry, format: Option<Format>) -> Category {
    let path = &entry.path;
    if entry.is_audio() {
        Category::Audio
    } else if entry.is_photo() {
        Category::Image
    } else if entry.is_video() {
        Category::Video
    } else if entry.is_blend() || entry.is_material() {
        Category::Scene
    } else if entry.is_minecraft() {
        Category::GameData
    } else if format == Some(Format::Reference)
        || little_clip_core::document::is_office_document(path)
        || little_clip_core::notebook::is_candidate_path(path)
    {
        Category::Document
    } else if super::text_strip::known_text(path) {
        Category::Text
    } else if super::binary_strip::known(path) {
        Category::Binary
    } else {
        Category::Other
    }
}

// Evaluated when the visible inventory changes, rather than scanning it on
// every frame. Empty lists have no family header.
pub(super) fn single_family(families: &[Category], visible: &[usize]) -> Option<Category> {
    let first = *families.get(*visible.first()?)?;
    visible
        .iter()
        .all(|&index| families[index] == first)
        .then_some(first)
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Self::Folder => "Folders",
            Self::Audio => "Audio",
            Self::Multisample => "Multisamples",
            Self::Notation => "Music notation & tuning",
            Self::AudioProject => "Audio projects & patches",
            Self::Playlist => "Playlists & streaming",
            Self::VcvRack => "VCV Rack",
            Self::Image => "Images",
            Self::CharacterCard => "Character cards",
            Self::Workflow => "Workflows",
            Self::Design => "Creative projects",
            Self::Color => "Color profiles & palettes",
            Self::Brushes => "Brushes",
            Self::Embroidery => "Embroidery",
            Self::AnalysisSession => "Analysis sessions",
            Self::Oscilloscope => "Oscilloscope captures",
            Self::PowerRecording => "Power recordings",
            Self::RfSweep => "RF measurements",
            Self::LogicCapture => "Logic captures",
            Self::PacketCapture => "Packet captures",
            Self::CanCapture => "CAN logs",
            Self::PulseSignals => "Infrared and Sub-GHz captures",
            Self::TagCapture => "NFC and RFID",
            Self::OneWire => "1-Wire",
            Self::RadioProgramming => "Radio programming",
            Self::Flowgraph => "Signal flowgraphs",
            Self::IqCapture => "SDR recordings",
            Self::Video => "Video",
            Self::Subtitle => "Subtitles",
            Self::Scene => "3D & materials",
            Self::Cad => "CAD",
            Self::Font => "Fonts",
            Self::Geography => "Geography",
            Self::Eda => "Electronics & PCB",
            Self::Scientific => "Scientific data",
            Self::Spreadsheet => "Spreadsheets",
            Self::Table => "Tables & databases",
            Self::Model => "AI models",
            Self::Diagram => "Diagrams",
            Self::Book => "Books, comics & PDFs",
            Self::Presentation => "Presentations",
            Self::Correspondence => "Mail, contacts & calendars",
            Self::Sidecar => "Metadata sidecars",
            Self::Document => "Documents",
            Self::Text => "Text & code",
            Self::Chess => "Chess",
            Self::Cartridge => "Game ROMs",
            Self::GameData => "Game assets & saves",
            Self::Application => "Applications & packages",
            Self::Firmware => "Firmware & boot files",
            Self::Diagnostics => "Profiles & crash dumps",
            Self::Disk => "Disk images & VMs",
            Self::Archive => "Archives",
            Self::Binary => "Binary files",
            Self::Other => "Other files",
            Self::System => "System interfaces",
        }
    }
}

impl Sort {
    pub fn group_at(
        self,
        families: &[Category],
        visible: &[usize],
        index: usize,
    ) -> Option<Category> {
        if self.column != Column::Type {
            return None;
        }
        let current = *families.get(*visible.get(index)?)?;
        let previous = index.checked_sub(1).map(|index| families[visible[index]]);
        (previous != Some(current)).then_some(current)
    }
}

impl FileManager {
    pub(super) fn grouped_by_type(&self) -> bool {
        self.single_family.is_none()
            && self
                .list_sort()
                .is_some_and(|sort| sort.column == Column::Type)
    }
    pub(super) fn list_sort(&self) -> Option<Sort> {
        (self
            .search
            .answers
            .current()
            .is_none_or(|folder| folder.sort.is_none())
            && !self
                .search
                .applied
                .as_ref()
                .is_some_and(|query| for_query(query).is_none()))
        .then_some(self.sort)
    }
    pub(super) fn sort_by(&mut self, column: Column) {
        let active = self.list_sort().is_some()
            && self
                .single_family
                .is_none_or(|family| self.metadata.sort(family).is_none());
        if let Some(family) = self.single_family {
            self.metadata
                .toggle_sort(family, super::metadata::Field::Filename);
        }
        self.group_sorts.clear();
        if let Some(folder) = self.search.answers.current_mut() {
            folder.sort = None;
        }
        self.sort = Sort {
            column,
            descending: if active && self.sort.column == column {
                !self.sort.descending
            } else {
                matches!(column, Column::Modified | Column::Created)
            },
        };
        if let Some(query) = &mut self.search.applied {
            query.sort = Some(super::search::query::Sort {
                field: match column {
                    Column::Name => super::search::query::SortField::Name,
                    Column::Type => super::search::query::SortField::Type,
                    Column::Size => super::search::query::SortField::Size,
                    Column::Modified => super::search::query::SortField::Modified,
                    Column::Created => super::search::query::SortField::Created,
                },
                descending: self.sort.descending,
            });
        }
        self.finish_sort();
    }

    pub(super) fn sort_group_by(&mut self, family: Category, column: Column) {
        let default = default_group_sort(family);
        let previous_file_sort = self
            .metadata
            .sort(family)
            .is_none()
            .then(|| self.group_sorts.get(&family).copied().unwrap_or(default));
        self.metadata
            .toggle_sort(family, super::metadata::Field::Filename);
        let descending = if let Some(prev) = previous_file_sort
            && prev.column == column
        {
            !prev.descending
        } else {
            matches!(column, Column::Modified | Column::Created)
        };
        if column == default.column && descending == default.descending {
            self.group_sorts.remove(&family);
        } else {
            self.group_sorts.insert(family, Sort { column, descending });
        }
        self.finish_sort();
    }
    pub(super) fn finish_sort(&mut self) {
        self.type_navigation.clear();
        self.rebuild_visible();
        self.reveal_selection = self.selection_count() > 0;
        if let Some(location) = self.location_mut() {
            location.scroll = 0.0;
        }
        self.restore_scroll = true;
    }
}

pub(super) fn for_query(query: &clip_search::query::Query) -> Option<Sort> {
    use clip_search::query::SortField;
    let sort = query.sort?;
    let column = match sort.field {
        SortField::Name => Column::Name,
        SortField::Type => Column::Type,
        SortField::Size => Column::Size,
        SortField::Modified => Column::Modified,
        SortField::Created => Column::Created,
        _ => return None,
    };
    Some(Sort {
        column,
        descending: sort.descending,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_names_order_numeric_runs_without_integer_overflow() {
        let mut names: Vec<_> = (1..=20).rev().map(|n| format!("foo_{n}.jpg")).collect();
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            (1..=20).map(|n| format!("foo_{n}.jpg")).collect::<Vec<_>>()
        );
        assert!(natural_cmp("foo_2.jpg", "foo_02.jpg").is_lt());
        assert!(natural_cmp("v2_part9", "v2_part10").is_lt());
        assert!(
            natural_cmp(
                &format!("file{}", "9".repeat(100)),
                &format!("file1{}", "0".repeat(100))
            )
            .is_lt()
        );
        assert!(natural_cmp("file", "file1").is_lt());
        assert!(natural_cmp("é2", "é10").is_lt());
    }

    fn file_entry(name: &str) -> Entry {
        Entry {
            path: std::path::PathBuf::from(name),
            name: name.to_owned(),
            directory: false,
            regular_file: true,
            minecraft_world: None,
            system: None,
            typescript: false,
            recognized_format: None,
            symlink: false,
            hidden: false,
            size: String::new(),
            size_bytes: 0,
            modified: String::new(),
            modified_time: None,
            created_time: None,
            warning: None,
            revision: 0,
            identity: None,
            catalog_status: None,
        }
    }

    #[test]
    fn grouped_list_uses_the_domain_instead_of_the_generic_reader() {
        use Category as C;
        let examples = [
            (
                C::Multisample,
                "sfz SF2 nki dspreset dslibrary multisample xrni",
            ),
            (
                C::Cartridge,
                "nes v64 n64 z64 gba gbc nds sfc smc gen sms gg",
            ),
            (
                C::Application,
                "apk appimage APPX msix msi deb rpm pkg.tar.zst pkg.tar.xz xpi",
            ),
            (
                C::Font,
                "bdf fon pcf psf psfu PCF.GZ psf.gz PsFu.Gz fnt ttf eot pfb",
            ),
            (C::Book, "pdf epub fb2 cbz cbr cb7 cbt xps djvu"),
            (
                C::Design,
                "clip ai afdesign afphoto afpub psd xcf ora pxm kra",
            ),
            (C::Image, "bpg JXR wdp cdr cgm png heifs"),
            (
                C::Cad,
                "CATPart CATProduct iam ipt ifc scad stp 3dm sldasm dwg",
            ),
            (C::Scene, "obj fbx lbrn lbrn2 ctb photon gcode gco stl 3mf"),
            (C::Notation, "musicxml mxl abc mscz ly scl mid"),
            (
                C::Presentation,
                "pps ppsm ppsx ppt pptm pptx potx potm odp otp gslides",
            ),
            (C::Color, "icc icm cube ase pal"),
            (C::Chess, "pgn"),
            (
                C::Diagram,
                "mErMaId puml drawio drawio.xml vl.json wire.yaml seqdiag vsd VDX vsdx",
            ),
            (C::Embroidery, "jef dst pes vp3 10o tap xxx"),
            (
                C::Spreadsheet,
                "csv tsv ods ots xls xlsx xlsb xlsm xltx xltm xlam gsheet",
            ),
            (C::Table, "sqlite db3 duckdb ddb parquet arrow feather"),
            (
                C::Scientific,
                "hdf5 h4 h5 fits grib2 mcap bag dcm nii nii.gz nrrd",
            ),
            (C::Document, "doc docx odt ipynb"),
            (C::Archive, "tar.xz zip gz cpio lha LZH"),
        ];
        for (group, extensions) in examples {
            for ext in extensions.split_whitespace() {
                let mut entry = file_entry(&format!("example.{ext}"));
                assert_eq!(family(&entry), group, "{ext}");
                entry.directory = true;
                assert_eq!(family(&entry), C::Folder, "{ext}");
                entry.directory = false;
                entry.regular_file = false;
                assert_eq!(family(&entry), C::System, "{ext}");
            }
        }
    }

    #[test]
    fn poi_files_sort_with_map_documents() {
        for name in ["places.POI", "survey.RCTRK", "route.gpx", "map.geojson"] {
            assert_eq!(family(&file_entry(name)), Category::Geography);
        }
    }

    #[test]
    fn ndef_messages_sort_with_saved_nfc_data() {
        assert_eq!(family(&file_entry("records.NDEF")), Category::TagCapture);
    }

    #[test]
    fn vcv_patches_sort_as_dedicated_vcv_rack_category_with_vcv_metadata() {
        let patch = file_entry("ambient.vcv");
        let uppercase_patch = file_entry("AMBIENT.VCV");
        let strip = file_entry("chain.vcvss");
        let uppercase_strip = file_entry("CHAIN.VCVSS");
        let wav = file_entry("loop.wav");

        assert_eq!(family(&patch), Category::VcvRack);
        assert_eq!(family(&uppercase_patch), Category::VcvRack);
        assert_eq!(family(&strip), Category::VcvRack);
        assert_eq!(family(&uppercase_strip), Category::VcvRack);
        assert_eq!(Category::VcvRack.label(), "VCV Rack");
        assert_eq!(family(&wav), Category::Audio);
        assert_eq!(Category::Audio.label(), "Audio");
        assert_eq!(
            super::super::metadata::Field::for_family(Category::VcvRack),
            [
                super::super::metadata::Field::Modules,
                super::super::metadata::Field::Cables,
                super::super::metadata::Field::Rows,
            ]
        );

        let mut categories = [
            Category::Image,
            family(&patch),
            family(&wav),
            Category::Document,
        ];
        categories.sort();
        assert_eq!(
            categories,
            [
                Category::Audio,
                Category::VcvRack,
                Category::Image,
                Category::Document,
            ]
        );
    }

    #[test]
    fn eda_files_sort_as_dedicated_electronics_and_pcb_category() {
        for name in [
            "copper.ger",
            "COPPER.GER",
            "drill.drl",
            "drill.xln",
            "parts.pos",
            "plot.plt",
            "plot.hpgl",
            "board.kicad_pcb",
            "sheet.kicad_sch",
            "proj.kicad_pro",
            "pad.kicad_mod",
            "lib.kicad_sym",
            "fab.gbrjob",
            "net.cir",
            "ckt.sp",
            "sim.spice",
        ] {
            let entry = file_entry(name);
            assert_eq!(family(&entry), Category::Eda, "expected Eda for {name}");
        }
        assert_eq!(Category::Eda.label(), "Electronics & PCB");
    }
}
