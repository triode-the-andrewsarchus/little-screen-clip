//! Cheap format hints shared by strips, row admission and studio dispatch.
//!
//! These hints do not establish content identity, readability or edit support.
//! Workers validate ordinary sources and decode them before publishing prepared
//! documents. Ambiguous sampler names require positive content identification;
//! they retain their ordinary routing until a worker supplies that evidence.
use std::{
    borrow::Cow,
    fs::File,
    io::Read,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
/// Cartridge family suggested by the filename. Header checks belong to the reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CartridgeKind {
    Nes,
    N64,
    Ds,
    Gba,
    Gb,
    Gbc,
    Snes,
    Genesis,
    MasterSystem,
    GameGear,
}

impl CartridgeKind {
    pub fn for_path(path: &Path) -> Option<Self> {
        Self::for_extension(&lowercase_extension(path)?)
    }
    fn for_extension(ext: &str) -> Option<Self> {
        Some(match ext {
            "nes" => Self::Nes,
            "n64" | "v64" | "z64" => Self::N64,
            "nds" => Self::Ds,
            "gba" => Self::Gba,
            "gb" => Self::Gb,
            "gbc" => Self::Gbc,
            "sfc" | "smc" => Self::Snes,
            "gen" => Self::Genesis,
            "sms" => Self::MasterSystem,
            "gg" => Self::GameGear,
            _ => return None,
        })
    }
}

/// Cheap semantic-document path hints; workers establish actual content support.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Font,
    Notebook,
    Book,
    Mail,
    Calendar,
    JsonCanvas,
    Reference,
    ObsidianBase,
    Cartridge,
    Database,
    Geography,
    Toolpath,
    Embroidery,
    Multisample,
    Subtitle,
    Spreadsheet,
    VcvPatch,
    Oscilloscope,
    AnalysisSession,
    PowerRecording,
    Touchstone,
    LogicCapture,
    PacketCapture,
    CanCapture,
    PulseSignals,
    TagCapture,
    OneWire,
    RadioProgramming,
    Flowgraph,
    IqCapture,
    Eda,
}
/// A ROS 2 directory has no conventional suffix. Confirm the metadata root
/// before treating its folder as a recording. Listing workers do not open any
/// segments. A standalone YAML file still uses the ordinary source reader.
pub fn ros2_metadata(root: &crate::kernel_interface::DocumentResources) -> Option<File> {
    use std::os::unix::fs::FileExt;
    let file = root.open_reference_no_links("metadata.yaml").ok()?;
    if file.metadata().ok()?.len() > 1 << 20 {
        return None;
    }
    let mut bytes = [0; 2048];
    let n = file.read_at(&mut bytes, 0).ok()?;
    let head = String::from_utf8_lossy(&bytes[..n]);
    let line = head
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .find(|s| !s.is_empty() && *s != "---" && !s.starts_with('#'))?;
    let (_, value) = line
        .split_once(':')
        .filter(|(key, _)| key.trim_matches(['"', '\'']) == "rosbag2_bagfile_information")?;
    let value = value.trim();
    (value.is_empty() || value.starts_with(['{', '#'])).then_some(file)
}

/// DICOM is Files-only. Do not advertise it via the shared clipboard and
/// Canvas inspection registry, even when the source has no patient tags.
pub fn is_dicom(path: &Path) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("dcm"))
}

/// Require a dedicated folder and two Part 10 files. A loose image among
/// unrelated downloads must never turn the enclosing folder into a viewer.
pub fn dicom_marker(root: &crate::kernel_interface::DocumentResources) -> Option<File> {
    use std::os::unix::fs::FileExt;
    let dir = root.directory_reference(".").ok()?;
    let entries = std::fs::read_dir(dir.anchor()).ok()?;
    let mut found = Vec::new();
    for entry in entries.take(32) {
        let name = entry.ok()?.file_name();
        if name.as_encoded_bytes().starts_with(b".") || name.eq_ignore_ascii_case("DICOMDIR") {
            continue;
        }
        if !is_dicom(Path::new(&name)) {
            return None;
        }
        if found.len() < 2 {
            let f = root.open_reference_no_links(name.to_str()?).ok()?;
            let mut marker = [0; 4];
            f.read_exact_at(&mut marker, 128).ok()?;
            if &marker != b"DICM" {
                return None;
            }
            found.push(f);
        }
    }
    (found.len() == 2).then(|| found.remove(0))
}

/// Markers are relative to the package root, never absolute desktop paths.
pub fn package_markers(path: &Path) -> &'static [&'static str] {
    match lowercase_extension(path).as_deref() {
        Some("zarr") => &["zarr.json", ".zarray", ".zgroup"],
        Some("pxd") => &["metadata.info"],
        Some("pxm") => &["document/info"],
        _ => &[],
    }
}

/// Ambiguous artwork and CAD names must be probed on a worker. Normalize
/// numbered Creo revisions here so hosts retain the original file identity.
pub fn artwork_probe_extension(path: &Path) -> Option<&'static str> {
    let suffix = path.extension()?;
    ["wfm", "pxd", "dupx", "par", "psm", "dft", "pla", "pln"]
        .into_iter()
        .find(|s| suffix.eq_ignore_ascii_case(s))
        .or_else(|| crate::model3d::saved::creo_extension(path))
}
/// A worker can identify these artwork names without overriding a Cython
/// declaration, an oscilloscope trace or an unrelated project file.
pub fn artwork_signature(ext: &str, bytes: &[u8]) -> Option<&'static str> {
    if let Some(name) = ["prt", "drw", "asm", "par", "psm", "dft", "pla", "pln"]
        .into_iter()
        .find(|name| *name == ext)
    {
        return crate::model3d::saved::detect(Path::new(&format!("part.{name}")), bytes)
            .map(|_| name);
    }
    match ext {
        "wfm"
            if bytes.starts_with(b"\xd7\xcd\xc6\x9a")
                || matches!(bytes.get(..6), Some([1 | 2, 0, 9, 0, 0, 1 | 3])) =>
        {
            Some("wmf")
        }
        "dupx" if matches!(bytes.get(..4), Some(b"SDPX" | b"XPDS")) => Some("dpx"),
        "pxd"
            if bytes.starts_with(b"PK\x03\x04")
                || matches!(bytes.get(..2), Some([0x78, 0x01 | 0x5e | 0x9c | 0xda])) =>
        {
            Some("pxd")
        }
        _ => None,
    }
}

/// Formats whose readers can inspect one already-open file, including large
/// weights and packages that should not be copied to a Canvas workspace.
pub fn inspection_extension(path: &Path) -> Option<Cow<'_, str>> {
    if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
        if matches!(name, "zarr.json" | ".zarray" | ".zgroup") {
            return Some(Cow::Borrowed("zarr-directory"));
        }
        let parent = path.parent();
        if name == "metadata.info"
            && parent.is_some_and(|p| package_markers(p).contains(&"metadata.info"))
        {
            return Some(Cow::Borrowed("pxd-directory"));
        }
        if path.ends_with("document/info")
            && parent
                .and_then(Path::parent)
                .is_some_and(|p| package_markers(p).contains(&"document/info"))
        {
            return Some(Cow::Borrowed("pxm-directory"));
        }
        for ext in [
            "pkg.tar.zst",
            "pkg.tar.xz",
            "psf.gz",
            "psfu.gz",
            "pcf.gz",
            "nii.gz",
        ] {
            if name
                .get(name.len().saturating_sub(ext.len() + 1)..)
                .is_some_and(|s| {
                    s.strip_prefix('.')
                        .is_some_and(|tail| tail.eq_ignore_ascii_case(ext))
                })
            {
                return Some(Cow::Borrowed(ext));
            }
        }
    }
    lowercase_extension(path).filter(|ext| is_inspection(ext))
}
fn is_inspection(ext: &str) -> bool {
    matches!(
        ext,
        "ktx"
            | "ktx2"
            | "vtf"
            | "dds"
            | "icc"
            | "icm"
            | "psf"
            | "psfu"
            | "bdf"
            | "pcf"
            | "afm"
            | "fon"
            | "lottie"
            | "djvu"
            | "djv"
            | "xps"
            | "oxps"
            | "bib"
            | "ris"
            | "vstpreset"
            | "vcvs"
            | "vcvm"
            | "bpg"
            | "jxr"
            | "wdp"
            | "sysx"
            | "wt"
            | "wad"
            | "pk3"
            | "pk4"
            | "xmind"
            | "pd"
            | "tscn"
            | "tres"
            | "godot"
            | "deb"
            | "rpm"
            | "appimage"
            | "msi"
            | "appx"
            | "msix"
            | "cab"
            | "ova"
            | "ovf"
            | "vbox"
            | "vdi"
            | "vmdk"
            | "qcow2"
            | "chd"
            | "torrent"
            | "srec"
            | "s19"
            | "s28"
            | "s37"
            | "uf2"
            | "dtb"
            | "dtsi"
            | "svd"
            | "dmg"
            | "wpd"
            | "pages"
            | "m4s"
            | "pkg.tar.zst"
            | "pkg.tar.xz"
            | "dbc"
            | "har"
            | "mbox"
            | "mht"
            | "mhtml"
            | "fcstd"
            | "mscz"
            | "ged"
            | "pgn"
            | "safetensors"
            | "gguf"
            | "onnx"
            | "als"
            | "rpp"
            | "dawproject"
            | "bwproject"
            | "aup"
            | "aup3"
            | "aup4"
            | "lscdaw"
            | "fits"
            | "xisf"
            | "arrow"
            | "feather"
            | "parquet"
            | "duckdb"
            | "ddb"
            | "apk"
            | "jar"
            | "war"
            | "ear"
            | "crx"
            | "xpi"
            | "iso"
            | "squashfs"
            | "sqfs"
            | "clip"
            | "sketch"
            | "ai"
            | "cdr"
            | "eps"
            | "emf"
            | "wmf"
            | "cgm"
            | "sat"
            | "sab"
            | "rvt"
            | "rfa"
            | "ipt"
            | "iam"
            | "idw"
            | "slddrw"
            | "skp"
            | "f3d"
            | "f3z"
            | "dwf"
            | "dwfx"
            | "3dxml"
            | "catpart"
            | "catdrawing"
            | "catproduct"
            | "afphoto"
            | "afdesign"
            | "afpub"
            | "pxm"
            | "dpx"
            | "drm"
            | "heics"
            | "heifs"
            | "idml"
            | "vmf"
            | "vpk"
            | "vmt"
            | "bsp"
            | "ctb"
            | "photon"
            | "pws"
            | "pwma"
            | "maxpat"
            | "sb3"
            | "blocks"
            | "hdf"
            | "h4"
            | "hdf4"
            | "h5"
            | "hdf5"
            | "nc4"
            | "xmp"
            | "aae"
            | "cos"
            | "lbrn"
            | "lbrn2"
            | "bag"
            | "mcap"
            | "nii"
            | "nrrd"
            | "npy"
            | "npz"
            | "zarr"
            | "grib"
            | "grib2"
            | "grb"
            | "grb2"
            | "nbt"
            | "mcr"
            | "schematic"
            | "schem"
            | "litematic"
            | "mcworld"
            | "mctemplate"
            | "mcpack"
            | "mcaddon"
    )
}

/// Saved messages share a viewer but have independent container checks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MailKind {
    Mime,
    Message,
    Template,
    Tnef,
}

impl MailKind {
    /// Identify the conventional TNEF name without claiming unrelated .dat files.
    pub fn for_path(path: &Path) -> Option<Self> {
        match lowercase_extension(path)?.as_ref() {
            "eml" => Some(Self::Mime),
            "msg" => Some(Self::Message),
            "oft" => Some(Self::Template),
            "dat"
                if path
                    .file_name()?
                    .to_str()?
                    .eq_ignore_ascii_case("winmail.dat") =>
            {
                Some(Self::Tnef)
            }
            _ => None,
        }
    }
}

impl Format {
    /// Returns the shared filename hint without reading or admitting the source.
    pub fn for_path(path: &Path) -> Option<Self> {
        if inspection_extension(path).is_some() {
            return Some(Self::Reference);
        }
        match lowercase_extension(path)?.as_ref() {
            "ttf" | "ttc" | "otf" | "otc" | "woff" | "woff2" | "eot" | "pfa" | "pfb" | "sfd" => {
                Some(Self::Font)
            }
            "ipynb" => Some(Self::Notebook),
            "epub" | "cbz" | "cbt" | "cb7" | "cbr" | "fb2" => Some(Self::Book),
            _ if MailKind::for_path(path).is_some() => Some(Self::Mail),
            "ics" => Some(Self::Calendar),
            "musicxml" | "mxl" | "abc" | "ly" | "ily" | "gpl" | "ase" | "act" | "pal" | "cube"
            | "aseprite" | "vcf" | "vcard" | "url" | "webloc" | "m3u" | "m3u8" | "pls" | "xspf"
            | "asx" | "cue" | "gdoc" | "gsheet" | "gslides" | "gdraw" | "gform" | "html"
            | "htm" | "xhtml" | "lscfield" | "lscstokes" | "lsclight" | "lscmask"
            | "lsccapture" | "lscbench" => Some(Self::Reference),
            "canvas" => Some(Self::JsonCanvas),
            "base" => Some(Self::ObsidianBase),
            ext if CartridgeKind::for_extension(ext).is_some() => Some(Self::Cartridge),
            "sqlite" | "sqlite3" | "db" | "db3" => Some(Self::Database),
            "gpx" | "geojson" | "kml" | "kmz" | "tcx" | "fit" | "shp" | "shx" | "dbf" | "prj"
            | "gpkg" | "osm" | "rctrk" | "poi" => Some(Self::Geography),
            "gcode" | "gco" => Some(Self::Toolpath),
            "wfm" => Some(Self::Oscilloscope),
            "clip-analysis" => Some(Self::AnalysisSession),
            "jls" => Some(Self::PowerRecording),
            "sr" | "sal" | "vcd" => Some(Self::LogicCapture),
            "pcap" | "pcapng" => Some(Self::PacketCapture),
            "ir" => Some(Self::PulseSignals),
            "ndef" => Some(Self::TagCapture),
            "chirp" => Some(Self::RadioProgramming),
            "grc" => Some(Self::Flowgraph),
            "sigmf-meta" | "sigmf-data" => Some(Self::IqCapture),
            ext if crate::engineering::iq::Encoding::raw_extension(ext).is_some() => {
                Some(Self::IqCapture)
            }
            _ if crate::engineering::touchstone::extension_ports(path).is_some() => {
                Some(Self::Touchstone)
            }
            ext if crate::embroidery::supports_extension(ext) => Some(Self::Embroidery),
            "sfz" | "sf2" | "nki" | "dspreset" | "dslibrary" | "multisample" | "xrni" => {
                Some(Self::Multisample)
            }
            "vcv" | "vcvss" => Some(Self::VcvPatch),
            ext if crate::eda::supports_extension(ext) => Some(Self::Eda),
            "csv" | "tsv" | "xlsx" | "xls" | "xlsb" | "xlsm" | "xltx" | "xltm" | "xlam" | "ods"
            | "ots" => Some(Self::Spreadsheet),
            _ => crate::subtitles::is_subtitle_path(path).then_some(Self::Subtitle),
        }
    }
    /// Types whose previews show instrument or engineering data.
    pub fn is_engineering(self) -> bool {
        matches!(
            self,
            Self::Oscilloscope
                | Self::AnalysisSession
                | Self::PowerRecording
                | Self::Touchstone
                | Self::LogicCapture
                | Self::PacketCapture
                | Self::CanCapture
                | Self::PulseSignals
                | Self::TagCapture
                | Self::OneWire
                | Self::RadioProgramming
                | Self::Flowgraph
                | Self::IqCapture
        )
    }
}

pub fn lowercase_extension(path: &Path) -> Option<Cow<'_, str>> {
    let extension = path.extension()?.to_str()?;
    Some(if extension.bytes().any(|byte| byte.is_ascii_uppercase()) {
        Cow::Owned(extension.to_ascii_lowercase())
    } else {
        Cow::Borrowed(extension)
    })
}

/// Distinguishes MPC and MIDI program files from portable graymaps.
/// The inventory and the preview worker use the same bounded signature.
pub fn program_header(bytes: &[u8]) -> bool {
    bytes.get(4..20) == Some(b"MPC1000 PGM 1.00")
        || bytes.starts_with(b"MThd\0\0\0\x06")
        || (bytes.len() >= 2
            && bytes.len().is_multiple_of(2)
            && bytes
                .as_chunks::<2>()
                .0
                .iter()
                .all(|&[status, program]| status >> 4 == 12 && program < 128))
}

/// Whether an extension requires positive content evidence to override routing.
pub fn ambiguous_engineering_path(path: &Path) -> bool {
    EngineeringProbe::for_path(path).is_some()
}

/// Check a bounded, identity-verified prefix on a content worker.
///
/// No hint leaves existing routing in place. The successful decoder must still
/// validate its own pinned input, including any format-specific offsets.
pub fn recognize_engineering(path: &Path, cancel: &AtomicBool) -> Option<Format> {
    let probe = EngineeringProbe::for_path(path)?;
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let (file, source) = crate::file_source::ReadCheck::default()
        .open(path, None, cancel)
        .ok()?;
    let length = file.metadata().ok()?.len();
    let mut bytes = Vec::new();
    (&file)
        .take(probe.byte_limit() as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let format = probe.identify(path, &file, &bytes, length)?;
    source.check_file(&file).ok()?;
    Some(format)
}

enum EngineeringProbe {
    Artwork,
    Csv,
    Binary,
    Touchstone,
    DsView,
    FlipperRadio,
    Icom,
    NetworkCapture,
    Can,
    Trc,
    Trace,
    Tag(Format),
}

impl EngineeringProbe {
    fn for_path(path: &Path) -> Option<Self> {
        use crate::engineering::{packets, tags};

        Some(match lowercase_extension(path)?.as_ref() {
            _ if artwork_probe_extension(path).is_some() => Self::Artwork,
            "csv" => Self::Csv,
            "bin" => Self::Binary,
            "ts" => Self::Touchstone,
            "dsl" => Self::DsView,
            "sub" => Self::FlipperRadio,
            "icf" => Self::Icom,
            "pcap" | "pcapng" => return None,
            "ndef" => return None,
            _ if packets::is_candidate_path(path) => Self::NetworkCapture,
            "asc" | "blf" | "log" | "candump" => Self::Can,
            "trc" => Self::Trc,
            "trace" => Self::Trace,
            "ibtn" => Self::Tag(Format::OneWire),
            _ if tags::is_candidate_path(path) => Self::Tag(Format::TagCapture),
            _ => return None,
        })
    }

    fn byte_limit(&self) -> usize {
        use crate::engineering::{can, pulses, scope};

        match self {
            Self::Csv | Self::Binary => scope::HEADER_BYTES,
            Self::Touchstone | Self::NetworkCapture => 64 * 1024,
            Self::Artwork => 8192,
            Self::DsView => 4,
            Self::FlipperRadio => pulses::HEADER_BYTES,
            Self::Icom | Self::Can => can::HEADER_BYTES,
            Self::Trc => can::HEADER_BYTES.max(scope::HEADER_BYTES),
            Self::Trace | Self::Tag(_) => 32 * 1024,
        }
    }

    fn identify(&self, path: &Path, file: &File, bytes: &[u8], length: u64) -> Option<Format> {
        use crate::engineering::{can, logic, packets, pulses, radio, scope, tags, touchstone};

        let scope_format =
            || scope::matches_header_with_len(bytes, length).then_some(Format::Oscilloscope);
        let can_format = || can::identify(bytes).map(|_| Format::CanCapture);
        let tag_format =
            |format| tags::recognizes_with_length(bytes, path, length).then_some(format);
        match self {
            Self::Artwork => {
                artwork_signature(artwork_probe_extension(path)?, bytes).map(|_| Format::Reference)
            }
            Self::Csv => radio::is_chirp_csv(bytes)
                .then_some(Format::RadioProgramming)
                .or_else(scope_format),
            Self::Binary => logic::matches_binary_header(bytes)
                .then_some(Format::LogicCapture)
                .or_else(scope_format),
            Self::Touchstone => touchstone::recognizes(bytes, path).then_some(Format::Touchstone),
            Self::DsView => (bytes.starts_with(b"PK\x03\x04") && logic::probe(file, path))
                .then_some(Format::LogicCapture),
            Self::FlipperRadio => matches!(
                pulses::identify(bytes),
                Some(pulses::Format::RadioRaw | pulses::Format::RadioDecoded)
            )
            .then_some(Format::PulseSignals),
            Self::Icom => radio::is_icf(bytes).then_some(Format::RadioProgramming),
            Self::NetworkCapture => packets::recognizes(bytes, path)
                .then_some(Format::PacketCapture)
                .or_else(|| {
                    let log = path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("log"));
                    log.then(|| can::identify(&bytes[..bytes.len().min(can::HEADER_BYTES)]))
                        .flatten()
                        .map(|_| Format::CanCapture)
                }),
            Self::Can => can_format(),
            Self::Trc => scope_format().or_else(can_format),
            Self::Trace => can_format().or_else(|| tag_format(Format::TagCapture)),
            Self::Tag(format) => tag_format(*format),
        }
    }
}

/// Returns whether a path uses a Gaussian-capable scene container extension.
///
/// GLB may instead contain meshes; loading classifies it on the worker thread.
pub fn is_splat_file(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|value| value.to_str())
        .is_some_and(|extension| {
            ["ply", "splat", "sog", "spz", "glb"]
                .iter()
                .any(|candidate| extension.eq_ignore_ascii_case(candidate))
        })
}

/// Recognizes Standard MIDI, karaoke MIDI and RIFF-wrapped MIDI file names.
pub fn is_midi(path: &Path) -> bool {
    matches!(
        lowercase_extension(path).as_deref(),
        Some("mid" | "midi" | "kar" | "rmi")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn art_suffix_collisions_need_positive_evidence() {
        assert_eq!(artwork_signature("pxd", b"cdef int i"), None);
        assert_eq!(artwork_signature("pxd", b"PK\x03\x04"), Some("pxd"));
        assert_eq!(artwork_signature("wfm", b":WFM#003"), None);
        assert_eq!(artwork_signature("wfm", b"\xd7\xcd\xc6\x9a"), Some("wmf"));
        assert_eq!(artwork_signature("dupx", b"XPDS"), Some("dpx"));
        assert_eq!(artwork_signature("dupx", b"<?xml"), None);
        for ext in [
            "ai", "eps", "cdr", "emf", "wmf", "cgm", "afdesign", "afphoto", "afpub", "pxm", "dpx",
            "drm", "heics", "heifs",
        ] {
            assert_eq!(
                Format::for_path(Path::new(&format!("harbor.{ext}"))),
                Some(Format::Reference)
            );
        }
        for (marker, ext) in [
            ("a.PXD/metadata.info", "pxd-directory"),
            ("b.pxm/document/info", "pxm-directory"),
        ] {
            assert_eq!(
                inspection_extension(Path::new(marker)).as_deref(),
                Some(ext)
            );
        }
        assert_eq!(inspection_extension(Path::new("a.txt/metadata.info")), None);
    }

    #[test]
    fn snort_capture_names_require_a_valid_packet_header() {
        let directory = tempfile::tempdir().unwrap();
        let header = [
            0xd4, 0xc3, 0xb2, 0xa1, 2, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0, 0, 1, 0, 0,
            0,
        ];
        let cancel = AtomicBool::new(false);
        for name in ["snort.log", "snort.log.1427587208"] {
            let path = directory.path().join(name);
            std::fs::write(&path, header).unwrap();
            assert_eq!(
                recognize_engineering(&path, &cancel),
                Some(Format::PacketCapture)
            );
            std::fs::write(&path, b"Text rule messages").unwrap();
            assert_eq!(recognize_engineering(&path, &cancel), None);
        }
        let log = directory.path().join("snort.log");
        std::fs::write(&log, b"(1700000000.000000) can0 123#0102\n").unwrap();
        assert_eq!(
            recognize_engineering(&log, &cancel),
            Some(Format::CanCapture)
        );
    }

    #[test]
    fn shared_suffixes_route_to_engineering_only_after_content_checks() {
        let directory = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let ordinary = directory.path().join("letter.eml");
        std::fs::write(
            &ordinary,
            "From: a@example.invalid\nSubject: Test\n\nOrdinary email\n",
        )
        .unwrap();
        assert_eq!(recognize_engineering(&ordinary, &cancel), None);
        assert_eq!(Format::for_path(&ordinary), Some(Format::Mail));

        let memory = directory.path().join("blocks.eml");
        std::fs::write(&memory, format!("{}\n", "00".repeat(16)).repeat(64)).unwrap();
        assert_eq!(
            recognize_engineering(&memory, &cancel),
            Some(Format::TagCapture)
        );

        let rf_trace = directory.path().join("rf.trace");
        let mut bytes = Vec::new();
        for time in [100_u32, 120] {
            bytes.extend(time.to_le_bytes());
            bytes.extend(5_u16.to_le_bytes());
            bytes.extend(1_u16.to_le_bytes());
            bytes.extend([0, 0]);
        }
        std::fs::write(&rf_trace, bytes).unwrap();
        assert_eq!(
            recognize_engineering(&rf_trace, &cancel),
            Some(Format::TagCapture)
        );

        let subtitles = directory.path().join("movie.sub");
        std::fs::write(&subtitles, "{20}{40}Subtitles\n").unwrap();
        assert_eq!(recognize_engineering(&subtitles, &cancel), None);
        let signals = directory.path().join("timing.sub");
        std::fs::write(
            &signals,
            "Filetype: Flipper SubGhz RAW File\nVersion: 1\nProtocol: RAW\nRAW_Data: 40 -20\n",
        )
        .unwrap();
        assert_eq!(
            recognize_engineering(&signals, &cancel),
            Some(Format::PulseSignals)
        );
    }

    #[test]
    fn touchstone_detection_leaves_typescript_sources_routed_as_text() {
        let directory = tempfile::tempdir().unwrap();
        let sweep = directory.path().join("sweep.ts");
        std::fs::write(
            &sweep,
            "[Version] 2.0\n# Hz S RI R 50\n[Number of Ports] 1\n[Number of Frequencies] 1\n[Network Data]\n1000000 0.5 0\n[End]\n",
        )
        .unwrap();
        let script = directory.path().join("script.ts");
        std::fs::write(&script, "export const sweeps = [1, 2, 3];\n").unwrap();
        let cancel = AtomicBool::new(false);
        assert_eq!(
            recognize_engineering(&sweep, &cancel),
            Some(Format::Touchstone)
        );
        assert_eq!(recognize_engineering(&script, &cancel), None);
        assert!(crate::text_format::is_typescript_source(&script));
    }

    #[test]
    fn recognized_scope_csv_changes_browser_routing_without_claiming_other_csv_or_binary() {
        let directory = tempfile::tempdir().unwrap();
        let waveform = directory.path().join("waveform.csv");
        std::fs::write(
            &waveform,
            "X,CH1,Start,Increment,\nSequence,Volt,-1e-3,1e-6\n0,1.5\n1,0.5\n",
        )
        .unwrap();
        let spreadsheet = directory.path().join("measurements.csv");
        std::fs::write(&spreadsheet, "X,Start,Increment\n1,2,3\n").unwrap();
        let binary = directory.path().join("ordinary.bin");
        std::fs::write(&binary, [0; 1024]).unwrap();

        let cancel = AtomicBool::new(false);
        let inventory = crate::file_inventory::read_directory(directory.path(), &cancel).unwrap();
        for (path, expected) in [
            (waveform, Some(Format::Oscilloscope)),
            (spreadsheet, Some(Format::Spreadsheet)),
            (binary, None),
        ] {
            let entry = inventory
                .entries
                .iter()
                .find(|entry| entry.path == path)
                .unwrap();
            assert_eq!(entry.document_format(), expected);
        }
    }

    #[test]
    fn classification_and_preview_source_share_the_same_format_inventory() {
        for (name, format) in [
            ("font.OTC", Format::Font),
            ("a.IPYNB", Format::Notebook),
            ("a.EPUB", Format::Book),
            ("a.CBZ", Format::Book),
            ("a.EML", Format::Mail),
            ("A.msg", Format::Mail),
            ("A.OFT", Format::Mail),
            ("WINMAIL.Dat", Format::Mail),
            ("a.ICS", Format::Calendar),
            ("Board.CANVAS", Format::JsonCanvas),
            ("Books.base", Format::ObsidianBase),
            ("Space.GBC", Format::Cartridge),
            ("Adventure.z64", Format::Cartridge),
            ("a.DB3", Format::Database),
            ("disk.ISO", Format::Reference),
            ("sky.DDS", Format::Reference),
            ("map.bsp", Format::Reference),
            ("art.clip", Format::Reference),
            ("archive.JAR", Format::Reference),
            ("store.zarr", Format::Reference),
            ("zarr.json", Format::Reference),
            ("shader.vmt", Format::Reference),
            ("a.GPX", Format::Geography),
            ("a.GEOJSON", Format::Geography),
            ("a.KML", Format::Geography),
            ("a.KMZ", Format::Geography),
            ("a.TCX", Format::Geography),
            ("a.RCTRK", Format::Geography),
            ("a.POI", Format::Geography),
            ("a.GCODE", Format::Toolpath),
            ("a.GCO", Format::Toolpath),
            ("a.PES", Format::Embroidery),
            ("a.VIP", Format::Embroidery),
            ("a.SF2", Format::Multisample),
            ("a.SFZ", Format::Multisample),
            ("a.NKI", Format::Multisample),
            ("a.DSPRESET", Format::Multisample),
            ("a.DSLIBRARY", Format::Multisample),
            ("a.MULTISAMPLE", Format::Multisample),
            ("a.VTT", Format::Subtitle),
            ("a.VCV", Format::VcvPatch),
            ("a.VCVSS", Format::VcvPatch),
            ("layer.GER", Format::Eda),
            ("layer.PHO", Format::Eda),
            ("drill.DRL", Format::Eda),
            ("drill.XLN", Format::Eda),
            ("pick.POS", Format::Eda),
            ("plot.PLT", Format::Eda),
            ("plot.HPGL", Format::Eda),
            ("board.KICAD_PCB", Format::Eda),
            ("sheet.KICAD_SCH", Format::Eda),
            ("proj.KICAD_PRO", Format::Eda),
            ("pad.KICAD_MOD", Format::Eda),
            ("lib.KICAD_SYM", Format::Eda),
            ("fab.GBRJOB", Format::Eda),
            ("net.CIR", Format::Eda),
            ("ckt.SP", Format::Eda),
            ("sim.SPICE", Format::Eda),
            ("budget.CSV", Format::Spreadsheet),
            ("budget.TSV", Format::Spreadsheet),
            ("budget.XLS", Format::Spreadsheet),
            ("budget.XLSX", Format::Spreadsheet),
            ("budget.XLSB", Format::Spreadsheet),
            ("budget.XLSM", Format::Spreadsheet),
            ("budget.XLTX", Format::Spreadsheet),
            ("budget.XLTM", Format::Spreadsheet),
            ("budget.XLAM", Format::Spreadsheet),
            ("budget.ODS", Format::Spreadsheet),
            ("budget.OTS", Format::Spreadsheet),
        ] {
            assert_eq!(Format::for_path(Path::new(name)), Some(format));
        }
        assert_eq!(Format::for_path(Path::new("ordinary.txt")), None);
        assert_eq!(Format::for_path(Path::new("ordinary.wav")), None);
        for path in [
            "ordinary.xml",
            "ordinary.exs",
            "ordinary.xpm",
            "ordinary.preset",
            "ordinary.json",
            "ordinary.nc",
            "ordinary.mat",
        ] {
            assert_eq!(Format::for_path(Path::new(path)), None);
        }
    }
}
