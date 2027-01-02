//! In-memory browser ordering. No file probing or preview readiness dependencies.
use little_clip_core::file_format::{self, Format};
use little_clip_core::file_inventory::{FormatHint, PackageKind};
pub(super) use little_clip_core::natural_sort::natural_cmp;
use std::{cmp::Ordering, path::Path};

mod category;
pub(super) use category::Category;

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
                // Keep a package in its type group. Plain folders still lead in both directions.
                let folder = if self.column == Column::Type {
                    kind.map_or(entry.directory, |group| group == Category::Folder)
                } else {
                    entry.directory
                };
                (*index, entry, entry.name.to_lowercase(), kind, ext, folder)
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
            b.5.cmp(&a.5)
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

pub(super) fn family(entry: &Entry) -> Category {
    if entry.directory {
        return directory_family(entry);
    }
    if entry.system.is_some() || !entry.regular_file {
        return Category::System;
    }
    let format = entry.document_format();
    match format {
        Some(Format::Eda) => return electronics(&entry.path),
        Some(Format::Reference) => {
            if let Some(group) = reference_family(&entry.path) {
                return group;
            }
        }
        _ => {}
    }
    format
        .and_then(document_family)
        .or_else(|| artwork_or_project(entry))
        .unwrap_or_else(|| ordinary_family(entry))
}

fn directory_family(entry: &Entry) -> Category {
    if entry.minecraft_world.is_some() {
        return Category::World;
    }
    if !entry.is_document_package() {
        return Category::Folder;
    }
    match entry.recognized_format {
        Some(FormatHint::Package {
            kind: PackageKind::Ros2,
            ..
        }) => Category::Sensor,
        Some(FormatHint::Package {
            kind: PackageKind::Dicom,
            ..
        }) => Category::Medical,
        _ if entry
            .path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("zarr")) =>
        {
            Category::Array
        }
        _ => Category::Layered,
    }
}

fn reference_family(path: &Path) -> Option<Category> {
    use Category as C;
    match file_format::artwork_probe_extension(path) {
        Some("pxd") => return Some(C::Layered),
        Some("wfm") => return Some(C::VectorDesign),
        Some("dupx") => return Some(C::Image),
        Some(_) => return Some(C::Cad),
        None => {}
    }
    match file_format::inspection_extension(path).as_deref() {
        Some("zarr-directory") => Some(C::Array),
        Some("pxd-directory" | "pxm-directory") => Some(C::Layered),
        _ if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("pgm")) =>
        {
            Some(C::Multisample)
        }
        _ => None,
    }
}

// This receives only confirmed EDA files. In particular, a .gbr brush, .raw
// photograph or .asc capture is never classified by this extension table.
fn electronics(path: &Path) -> Category {
    use Category as C;
    match file_format::lowercase_extension(path)
        .as_deref()
        .unwrap_or_default()
    {
        "gh" | "ghx" | "slvs" => C::Cad,
        "kicad_mod" | "kicad_sym" | "lbr" | "obk" | "olb" | "pcblib" | "schlib" | "sym" => {
            C::Component
        }
        "kicad_sch" | "sch" | "schdoc" | "dch" | "csa" | "dbk" => C::Schematic,
        "ger" | "pho" | "gbr" | "gbrjob" | "drl" | "xln" | "pos" | "plt" | "hpgl" | "cad"
        | "cvg" | "gcd" | "gencad" | "ipc-2581" | "ipc2581" | "odb" | "odb++" | "tar" | "gz"
        | "tgz" | "xml" | "dsn" => C::Artwork,
        "ads" | "cir" | "ckt" | "lib" | "net" | "psp" | "raw" | "sp" | "spice" | "sub" | "log" => {
            C::Circuit
        }
        "gds" | "gds2" | "gdsii" | "strm" | "oas" | "oasis" | "cif" | "lef" | "def" => C::Chip,
        "kicad_pro" | "prjpcb" | "ewprj" | "pdsprj" | "json" | "epro" | "zip" => C::EdaProject,
        ext if ext.starts_with("ms1") => C::Schematic,
        _ => C::Pcb,
    }
}

// A document reader describes how to open a file. Only some readers are
// specific enough to identify the group without looking at the source name.
fn document_family(format: Format) -> Option<Category> {
    use Category as C;
    Some(match format {
        Format::Reference | Format::Eda | Format::Geography => return None,
        Format::Font => C::Font,
        Format::Multisample => C::Multisample,
        Format::Book => C::Book,
        Format::Toolpath => C::Fabrication,
        Format::Cartridge => C::Cartridge,
        Format::Embroidery => C::Embroidery,
        Format::VcvPatch => C::VcvRack,
        Format::Database => C::Database,
        Format::Spreadsheet => C::Spreadsheet,
        Format::Mail => C::Mail,
        Format::Calendar => C::Calendar,
        Format::JsonCanvas => C::Canvas,
        Format::ObsidianBase => C::Base,
        Format::Notebook => C::Notebook,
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
    if matches!(entry.recognized_format, Some(FormatHint::NxPart)) {
        return Some(Category::Cad);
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
        Some(Model::Bvh) => Category::Motion,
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
        "torrent" => C::Torrent,
        "blocks" | "sb3" => C::Workflow,
        "iso" | "squashfs" | "sqfs" | "dmg" | "chd" => C::Disk,
        "vdi" | "vmdk" | "qcow2" => C::VirtualDisk,
        "ova" | "ovf" | "vbox" => C::Vm,
        "zip" | "tar" | "gz" | "bz2" | "xz" | "zst" | "tgz" | "tbz" | "tbz2" | "txz" | "tzst"
        | "7z" | "rar" | "cab" | "cpio" | "lha" | "lzh" => C::Archive,
        "bdf" | "pcf" | "psf" | "psfu" | "pcf.gz" | "psf.gz" | "psfu.gz" | "fon" | "fnt"
        | "afm" => C::Font,
        "icc" | "icm" => C::ColorProfile,
        "cube" => C::Lut,
        "gpl" | "ase" | "act" | "pal" => C::Palette,
        "kra" | "ora" | "psd" | "psb" | "xcf" | "afphoto" | "clip" | "drm" | "pxm" => C::Layered,
        "ai" | "afdesign" | "sketch" | "cdr" | "odg" | "otg" | "cgm" | "emf" | "wmf" | "eps" => {
            C::VectorDesign
        }
        "afpub" | "idml" => C::PageLayout,
        "aseprite" => C::Sprite,
        "bpg" | "jxr" | "wdp" | "dpx" | "heics" | "heifs" | "ktx" | "ktx2" | "dds" | "vtf"
        | "lottie" | "svgz" => C::Image,
        "sat" | "sab" | "rvt" | "rfa" | "ipt" | "iam" | "idw" | "slddrw" | "skp" | "fcstd"
        | "f3d" | "f3z" | "dwf" | "dwfx" | "3dxml" | "catpart" | "catdrawing" | "catproduct"
        | "slvs" | "gh" | "ghx" => C::Cad,
        "lbrn" | "lbrn2" => C::Laser,
        "ctb" | "photon" | "pws" | "pwma" => C::Fabrication,
        "pdf" | "djv" | "djvu" | "xps" | "oxps" => C::Book,
        "gslides" => C::Presentation,
        "musicxml" | "mxl" | "abc" | "ly" | "ily" | "mscz" | "scl" => C::Notation,
        "pgn" => C::Chess,
        "gsheet" => C::Spreadsheet,
        "arrow" | "feather" | "parquet" => C::Table,
        "duckdb" | "ddb" => C::Database,
        "hdf" | "h4" | "hdf4" | "h5" | "hdf5" | "nc4" | "npy" | "npz" | "zarr" => C::Array,
        "grib" | "grib2" | "grb" | "grb2" => C::Weather,
        "fits" | "xisf" => C::Astronomy,
        "lscbench" | "lsccapture" | "lscfield" | "lsclight" | "lscmask" | "lscstokes" => C::Optical,
        "bag" | "mcap" => C::Sensor,
        "dcm" | "nii" | "nii.gz" | "nrrd" => C::Medical,
        "gguf" | "onnx" | "safetensors" => C::Model,
        "vcf" | "vcard" => C::Contact,
        "mbox" => C::Mail,
        "m3u" | "m3u8" | "pls" | "xspf" | "asx" | "cue" | "m4s" => C::Playlist,
        "rpp" | "bwproject" | "dawproject" | "als" | "aup" | "aup3" | "aup4" | "lscdaw" => C::Daw,
        "maxpat" | "pd" => C::AudioPatch,
        "vcvs" | "vcvm" | "sysx" | "vstpreset" => C::Preset,
        "wt" => C::Wavetable,
        "gpx" | "fit" | "tcx" | "rctrk" => C::Gps,
        "geojson" | "shp" | "shx" | "dbf" | "prj" | "kml" | "kmz" | "gpkg" | "osm" | "poi" => {
            C::VectorMap
        }
        "cog" | "geotiff" | "geotif" | "hgt" | "grd" | "bt" => C::RasterMap,
        "eph" | "horizons" | "oem" | "kvn" => C::Orbit,
        "url" | "webloc" | "html" | "htm" | "xhtml" | "mht" | "mhtml" | "gdraw" | "gform" => C::Web,
        "gdoc" | "wpd" | "pages" => C::Document,
        "bib" | "ris" => C::Bibliography,
        "ged" => C::Genealogy,
        "xmind" | "vsd" | "vdx" | "vsdx" => C::Diagram,
        "xmp" | "cpg" | "aae" | "cos" | "pp3" => C::Sidecar,
        "har" => C::PacketCapture,
        "dbc" => C::CanCapture,
        "mcr" | "mcworld" | "mctemplate" => C::World,
        "schematic" | "schem" | "litematic" | "tscn" | "vmf" | "bsp" => C::Level,
        "nbt" | "mcpack" | "mcaddon" | "godot" | "tres" | "wad" | "pk3" | "pk4" | "vpk" | "vmt" => {
            C::GameResource
        }
        _ => return None,
    })
}

fn ordinary_family(entry: &Entry) -> Category {
    let path = &entry.path;
    if entry.is_audio() {
        Category::Audio
    } else if entry.is_photo() {
        Category::Image
    } else if entry.is_video() {
        Category::Video
    } else if entry.is_blend() {
        Category::Scene
    } else if entry.is_material() {
        Category::Material
    } else if entry.is_minecraft() {
        Category::World
    } else if little_clip_core::notebook::is_candidate_path(path) {
        Category::Handwriting
    } else if little_clip_core::document::is_office_document(path) {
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
            (C::Layered, "clip afphoto psd xcf ora pxm kra"),
            (
                C::VectorDesign,
                "ai afdesign sketch cdr odg cgm emf wmf eps",
            ),
            (C::PageLayout, "afpub idml"),
            (C::Sprite, "aseprite"),
            (C::Image, "bpg JXR wdp png heifs"),
            (
                C::Cad,
                "CATPart CATProduct iam ipt ifc scad stp 3dm sldasm dwg",
            ),
            (C::Scene, "obj fbx stl 3mf urdf sdf"),
            (C::Fabrication, "ctb photon gcode gco"),
            (C::Laser, "lbrn lbrn2"),
            (C::Motion, "bvh"),
            (C::Material, "mtl"),
            (C::Notation, "musicxml mxl abc mscz ly scl mid"),
            (
                C::Presentation,
                "pps ppsm ppsx ppt pptm pptx potx potm odp otp gslides",
            ),
            (C::ColorProfile, "icc icm"),
            (C::Lut, "cube"),
            (C::Palette, "ase pal gpl act"),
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
            (C::Table, "parquet arrow feather"),
            (C::Database, "sqlite db3 duckdb ddb"),
            (C::Array, "hdf5 h4 h5 npy npz nc4"),
            (C::Weather, "grib grib2 grb grb2"),
            (C::Astronomy, "fits xisf"),
            (
                C::Optical,
                "lscfield lscbench lsccapture lsclight lscmask lscstokes",
            ),
            (C::Sensor, "mcap bag"),
            (C::Medical, "dcm nii nii.gz nrrd"),
            (C::Document, "doc docx odt wpd pages"),
            (C::Notebook, "ipynb"),
            (C::Handwriting, "note xopp rmdoc"),
            (C::Canvas, "canvas"),
            (C::Base, "base"),
            (C::Contact, "vcf vcard"),
            (C::Mail, "eml msg mbox oft"),
            (C::Calendar, "ics"),
            (C::Daw, "als rpp bwproject dawproject aup aup3 aup4 lscdaw"),
            (C::AudioPatch, "maxpat pd"),
            (C::Preset, "vstpreset vcvm vcvs sysx"),
            (C::Wavetable, "wt"),
            (C::Disk, "iso dmg chd"),
            (C::VirtualDisk, "vdi vmdk qcow2"),
            (C::Vm, "ova ovf vbox"),
            (C::World, "mcr mca mcworld"),
            (C::Level, "vmf bsp tscn schem"),
            (C::GameResource, "pk3 vpk mcaddon"),
            (C::Gps, "gpx tcx fit rctrk"),
            (C::VectorMap, "geojson shp osm poi kml kmz"),
            (C::RasterMap, "geotiff cog hgt"),
            (C::Orbit, "horizons eph oem kvn"),
            (C::Artwork, "ger pho drl xln pos plt hpgl gbrjob"),
            (C::Schematic, "kicad_sch"),
            (C::Pcb, "kicad_pcb"),
            (C::EdaProject, "kicad_pro"),
            (C::Component, "kicad_mod kicad_sym"),
            (C::Circuit, "cir sp spice"),
            (C::Archive, "tar.xz zip gz cpio lha LZH"),
            (C::Torrent, "torrent"),
        ];
        for (group, extensions) in examples {
            for ext in extensions.split_whitespace() {
                let mut entry = file_entry(&format!("example.{ext}"));
                assert_eq!(family(&entry), group, "{ext}");
                entry.directory = true;
                assert_eq!(
                    family(&entry),
                    if ext == "pxm" { C::Layered } else { C::Folder },
                    "{ext}"
                );
                entry.directory = false;
                entry.regular_file = false;
                assert_eq!(family(&entry), C::System, "{ext}");
            }
        }
    }

    #[test]
    fn packages_do_not_split_a_type_group_or_change_plain_folder_order() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("one.zarr")).unwrap();
        std::fs::create_dir(folder.path().join("ordinary")).unwrap();
        std::fs::write(folder.path().join("two.npy"), []).unwrap();
        std::fs::write(folder.path().join("three.png"), []).unwrap();
        let dir = super::super::filesystem::read_directory(folder.path(), &false.into()).unwrap();
        let families: Vec<_> = dir.entries.iter().map(family).collect();
        let mut visible: Vec<_> = (0..families.len()).collect();
        for descending in [false, true] {
            Sort {
                column: Column::Type,
                descending,
            }
            .apply(&dir, &mut visible, Some(&families));
            assert_eq!(families[visible[0]], Category::Folder);
            assert_eq!(
                visible
                    .chunk_by(|&a, &b| families[a] == families[b])
                    .count(),
                3
            );
            assert_eq!(
                families.iter().filter(|&&f| f == Category::Array).count(),
                2
            );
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
            Category::VcvRack.fields(),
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

    // Compare every filename-only route with the tracker. The probe tests
    // exercise signatures that a made-up filename alone cannot establish.
    fn named_sample(format: &str, suffix: &str) -> Option<Entry> {
        let mut entry = match suffix {
            ".gitignore" | ".gitattributes" | ".zarray" | ".zgroup" | "zarr.json" => {
                file_entry(suffix)
            }
            ".sNp" => file_entry("sample.s16p"),
            ".so.*" => file_entry("libsample.so.3"),
            ext if ext.starts_with('.') => file_entry(&format!("sample{ext}")),
            _ => return None,
        };
        match format {
            "PCB" | "Schematic" | "PCB manufacturing" | "EDA library" | "EDA project"
            | "IC layout" | "Circuit simulation" => {
                entry.recognized_format = Some(FormatHint::Document(Format::Eda))
            }
            "Audio" => entry.recognized_format = Some(FormatHint::Audio),
            "Code" => entry.typescript = true,
            "Camera RAW" if suffix == ".cap" => {
                entry.recognized_format = Some(FormatHint::PhaseOneCapture)
            }
            "Sampler program" | "MIDI program" => {
                entry.recognized_format = Some(FormatHint::Document(Format::Reference))
            }
            _ => {}
        }
        let path = &entry.path;
        if file_format::ambiguous_engineering_path(path)
            || super::super::metadata::can_refine(&entry)
        {
            return None;
        }
        Some(entry)
    }

    #[test]
    fn tracker_and_files_share_group_names_for_supported_formats() {
        let mut csv = csv::Reader::from_path(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/file_types-dev.csv"),
        )
        .unwrap();
        let mut groups = std::collections::HashSet::new();
        for row in csv.records() {
            let row = row.unwrap();
            if row.iter().skip(2).take(4).any(|flag| flag == "TRUE") {
                groups.insert(row[0].to_owned());
                if let Some(entry) = named_sample(&row[11], &row[1]) {
                    assert_eq!(
                        family(&entry).label(),
                        &row[0],
                        "{} {}",
                        row.get(11).unwrap(),
                        entry.name
                    );
                }
            }
        }
        for category in Category::ALL {
            if *category != Category::Other {
                assert!(
                    groups.remove(category.label()),
                    "missing or duplicate category {category:?}"
                );
            }
            let unique: std::collections::HashSet<_> = category.fields().iter().collect();
            assert_eq!(unique.len(), category.fields().len());
        }
        assert!(groups.is_empty(), "unknown tracker categories {groups:?}");
    }
}
