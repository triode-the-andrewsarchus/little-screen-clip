//! File inventory observations shared by browser and background search workers.
//!
//! Snapshots preserve unavailable metadata, revisions and path bytes. A snapshot
//! or path hint does not authorize content access; readers retain their guarded
//! root/file handles and verify identity again before decoding or mutation.
use crate::{file_format, path_address::display_path};
use chrono::{DateTime, Local};
use std::{
    hash::{Hash, Hasher},
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

/// Runtime-only resolved content and any separately observed companion.
#[derive(Clone, Copy, Debug)]
pub enum FormatHint {
    Audio,
    Document(file_format::Format),
    PhaseOneCapture,
    NxPart,
    IqCapture {
        pair_revision: Option<u64>,
    },
    GameCompanion {
        revision: u64,
    },
    Colmap {
        group_revision: u64,
    },
    Package {
        kind: PackageKind,
        marker_revision: u64,
    },
}

/// Directory formats recognized by content, independent of the directory name.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageKind {
    Ros2,
    Dicom,
    /// A named directory format with an index file, such as a Zarr store.
    Indexed,
}

/// One enumeration snapshot, including metadata failures and source revision.
///
/// Display labels remain in the existing persisted representation. `identity`
/// describes the directory entry (including symlinks); it is not a content pin.
/// A missing warning is not independent permission to open the source.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    #[serde(with = "crate::path_serde")]
    pub path: PathBuf,
    pub name: String,
    pub directory: bool,
    /// Runtime-only save marker revision for directory strips.
    #[serde(skip)]
    pub minecraft_world: Option<u64>,
    pub regular_file: bool,
    pub system: Option<crate::kernel_interface::Kind>,
    pub typescript: bool,
    /// Positive content signature, populated for ordinary browser listings.
    #[serde(skip)]
    pub recognized_format: Option<FormatHint>,
    pub symlink: bool,
    pub hidden: bool,
    pub size: String,
    pub size_bytes: u64,
    pub modified: String,
    pub modified_time: Option<std::time::SystemTime>,
    pub created_time: Option<std::time::SystemTime>,
    pub warning: Option<String>,
    /// Catalog coverage or inert-file status; absent on ordinary/unrecognized sources.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_status: Option<crate::catalog_metadata::CatalogEntryStatus>,
    pub revision: u64,
    pub identity: Option<Identity>,
}

impl Entry {
    /// Content with an interactive semantic strip instead of a generic text minimap.
    pub fn has_content_strip(&self) -> bool {
        self.is_playable_media()
            || self.is_scene()
            || self.is_blend()
            || self.is_material()
            || self.is_brush()
            || self.is_photo()
            || self.document_format().is_some()
            || self.is_minecraft()
    }

    pub fn document_format(&self) -> Option<file_format::Format> {
        if self.is_document_package() || self.regular_file && file_format::is_dicom(&self.path) {
            return Some(file_format::Format::Reference);
        }
        self.regular_file
            .then(|| match self.recognized_format {
                Some(FormatHint::Document(format)) => Some(format),
                Some(FormatHint::IqCapture { .. }) => Some(file_format::Format::IqCapture),
                Some(
                    FormatHint::Audio
                    | FormatHint::Package { .. }
                    | FormatHint::Colmap { .. }
                    | FormatHint::NxPart
                    | FormatHint::PhaseOneCapture,
                ) => None,
                None | Some(FormatHint::GameCompanion { .. }) => {
                    file_format::Format::for_path(&self.path)
                }
            })
            .flatten()
    }
    /// Only exact local siblings from the same directory enumeration qualify.
    /// No paths named inside a project or a map participate in this lookup.
    fn game_companion(&self) -> Option<(PathBuf, usize)> {
        if self.path.file_name().is_some_and(|n| n == "project.godot") {
            Some((self.path.with_file_name("export_presets.cfg"), 512 << 10))
        } else if self
            .path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("bsp"))
        {
            Some((self.path.with_extension("nav"), 4 << 20))
        } else {
            None
        }
    }

    pub fn game_companion_revision(&self) -> Option<u64> {
        if let Some(FormatHint::GameCompanion { revision }) = self.recognized_format {
            Some(revision)
        } else {
            None
        }
    }

    /// Small, optional game metadata. A replaced, inaccessible or oversize
    /// companion must never prevent inspection of the primary document.
    pub fn game_companion_bytes(&self) -> Option<Vec<u8>> {
        let expected = self.game_companion_revision()?;
        let (path, limit) = self.game_companion()?;
        let mut file = crate::kernel_interface::open_content(&path, false).ok()?;
        if index_revision(&file)? != expected {
            return None;
        }
        let (bytes, _) = crate::file_source::read_held_snapshot(&mut file, limit).ok()?;
        (index_revision(&file)? == expected).then_some(bytes)
    }

    pub fn sigmf_pair_revision(&self) -> Option<u64> {
        match self.recognized_format? {
            FormatHint::IqCapture { pair_revision } => pair_revision,
            _ => None,
        }
    }

    pub fn is_subtitles(&self) -> bool {
        self.regular_file && crate::subtitles::is_subtitle_path(&self.path)
    }
    pub fn is_vcv_patch(&self) -> bool {
        self.regular_file
            && file_format::Format::for_path(&self.path) == Some(file_format::Format::VcvPatch)
    }
    pub fn is_multisample(&self) -> bool {
        self.regular_file
            && file_format::Format::for_path(&self.path) == Some(file_format::Format::Multisample)
    }
    pub fn is_toolpath(&self) -> bool {
        self.regular_file
            && file_format::Format::for_path(&self.path) == Some(file_format::Format::Toolpath)
    }
    pub fn is_eda(&self) -> bool {
        self.document_format() == Some(file_format::Format::Eda)
    }
    pub fn is_document_package(&self) -> bool {
        self.directory
            && self.system.is_none()
            && !self.symlink
            && (!file_format::package_markers(&self.path).is_empty()
                || self.package_revision().is_some())
    }
    pub fn package_revision(&self) -> Option<u64> {
        match self.recognized_format {
            Some(FormatHint::Package {
                marker_revision, ..
            }) => Some(marker_revision),
            _ => None,
        }
    }
    /// Pins the enumerated directory and checks its observed index before use.
    /// Readers may resolve package members only through the returned root.
    pub fn open_package(
        &self,
    ) -> Result<(crate::kernel_interface::DocumentResources, std::fs::File), String> {
        let Some(FormatHint::Package {
            kind,
            marker_revision,
        }) = self.recognized_format
        else {
            return Err("No observed package index".into());
        };
        check_revision(&self.path, self.revision)?;
        let root = crate::kernel_interface::DocumentResources::in_directory(&self.path)
            .map_err(|e| e.to_string())?;
        let (actual, marker) = package_marker(&self.path, &root).ok_or("Missing package index")?;
        if kind != actual || Some(marker_revision) != index_revision(&marker) {
            return Err("Package index changed since enumeration".into());
        }
        Ok((root, marker))
    }
    /// Return only the save marker seen by this listing. The world directory
    /// itself remains browsable and retains its normal folder identity.
    pub fn open_world_marker(&self) -> Result<std::fs::File, String> {
        let revision = self.minecraft_world.ok_or("No observed world marker")?;
        check_revision(&self.path, self.revision)?;
        let root = crate::kernel_interface::DocumentResources::in_directory(&self.path)
            .map_err(|e| e.to_string())?;
        let marker = ["level.dat", "level.dat_old"]
            .iter()
            .find_map(|name| root.open_reference_no_links(name).ok())
            .ok_or("Missing world metadata")?;
        if index_revision(&marker) != Some(revision) {
            return Err("World changed since enumeration".into());
        }
        Ok(marker)
    }

    pub fn is_minecraft(&self) -> bool {
        self.minecraft_world.is_some()
            || (self.regular_file && crate::minecraft::is_map_file(&self.path))
    }
    pub fn is_geography(&self) -> bool {
        self.regular_file
            && file_format::Format::for_path(&self.path) == Some(file_format::Format::Geography)
    }
    pub fn is_database(&self) -> bool {
        self.regular_file
            && file_format::Format::for_path(&self.path) == Some(file_format::Format::Database)
    }
    pub fn is_calendar(&self) -> bool {
        self.regular_file
            && file_format::Format::for_path(&self.path) == Some(file_format::Format::Calendar)
    }
    pub fn is_mail(&self) -> bool {
        self.regular_file
            && file_format::Format::for_path(&self.path) == Some(file_format::Format::Mail)
    }
    pub fn is_book(&self) -> bool {
        self.regular_file
            && file_format::Format::for_path(&self.path) == Some(file_format::Format::Book)
    }
    pub fn is_notebook(&self) -> bool {
        self.regular_file
            && file_format::Format::for_path(&self.path) == Some(file_format::Format::Notebook)
    }
    pub fn is_spreadsheet(&self) -> bool {
        self.document_format() == Some(file_format::Format::Spreadsheet)
    }
    pub fn is_paged_document(&self) -> bool {
        self.regular_file
            && (crate::pdf::is_pdf_path(&self.path)
                || crate::document::is_office_document(&self.path))
    }
    pub fn is_blend(&self) -> bool {
        self.regular_file
            && self
                .path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("blend"))
    }
    pub fn is_material(&self) -> bool {
        self.regular_file && crate::model3d::materials::is_material_file(&self.path)
    }
    pub fn is_brush(&self) -> bool {
        self.regular_file && crate::brushes::is_brush_file(&self.path) && !self.is_eda()
    }
    pub fn is_video(&self) -> bool {
        self.regular_file && !self.typescript && crate::animation::is_video_path(&self.path)
    }
    pub fn is_audio(&self) -> bool {
        self.regular_file
            && (matches!(self.recognized_format, Some(FormatHint::Audio))
                || crate::audio::is_audio_path(&self.path))
    }
    pub fn is_playable_media(&self) -> bool {
        self.regular_file
            && (self.is_video() || file_format::is_midi(&self.path) || self.is_audio())
    }
    /// Key for preview reuse. Source identity checks still use `revision`.
    pub fn scene_revision(&self) -> u64 {
        match self.recognized_format {
            Some(FormatHint::Colmap { group_revision }) => group_revision,
            _ => self.revision,
        }
    }
    pub fn is_scene(&self) -> bool {
        self.regular_file
            && (file_format::is_splat_file(&self.path)
                || crate::presentation::model3d::is_3d_model_file(&self.path)
                || matches!(
                    self.recognized_format,
                    Some(FormatHint::Colmap { .. } | FormatHint::NxPart)
                ))
    }
    pub fn is_photo(&self) -> bool {
        if self
            .path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("cap"))
        {
            return self.regular_file
                && matches!(self.recognized_format, Some(FormatHint::PhaseOneCapture));
        }
        self.regular_file
            && !matches!(
                self.recognized_format,
                Some(FormatHint::Document(
                    file_format::Format::Reference | file_format::Format::Eda
                ))
            )
            && (crate::item::is_image_path(&self.path)
                || crate::raw_image::is_raw_image_path(&self.path))
    }
}

/// A directory snapshot with partial enumeration and observed mount identity.
///
/// `skipped` retains known incomplete coverage; missing object/mount metadata
/// remains unknown and must not authorize cache reuse or content reads.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Directory {
    pub system: bool,
    #[serde(with = "crate::path_serde")]
    pub path: PathBuf,
    pub entries: Vec<Entry>,
    pub skipped: usize,
    pub signature: u64,
    pub object: Option<(u64, u64)>,
    #[serde(default)]
    pub mount: Option<u64>,
}

/// Enumerates a canonical directory on a background worker.
///
/// Canonical locations make navigation and ancestor revelation agree. Entry
/// metadata failures remain in the snapshot rather than hiding those entries.
///
/// # Errors
/// Returns cancellation, directory I/O or observed replacement/mount changes.
pub fn read_directory(path: &Path, cancelled: &AtomicBool) -> Result<Directory, String> {
    let path = path.canonicalize().map_err(|error| error.to_string())?;
    let reader = std::fs::read_dir(&path).map_err(|error| directory_read_error(&path, error))?;
    collect_directory(path, reader, cancelled, usize::MAX, None)
}

/// Enumerates at most `limit` entries through a retained directory handle.
///
/// Metadata uses descriptor-relative paths, remapped only after observation.
/// Callers retain source admission and validate the requested root separately.
///
/// # Errors
/// Returns cancellation, directory I/O or observed replacement/mount changes.
pub fn read_pinned_directory(
    path: &Path,
    directory: &std::fs::File,
    cancelled: &AtomicBool,
    limit: usize,
) -> Result<Directory, String> {
    use std::os::fd::AsRawFd;
    let held = PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()));
    let reader = std::fs::read_dir(&held).map_err(|error| directory_read_error(&held, error))?;
    collect_directory(path.into(), reader, cancelled, limit, Some(&held))
}

fn collect_directory(
    path: PathBuf,
    reader: std::fs::ReadDir,
    cancelled: &AtomicBool,
    limit: usize,
    held: Option<&Path>,
) -> Result<Directory, String> {
    let catalog = crate::catalog_metadata::CatalogMount::detect(held.unwrap_or(&path));
    let object = std::fs::metadata(held.unwrap_or(&path))
        .ok()
        .map(|metadata| (metadata.dev(), metadata.ino()));
    let mount = crate::kernel_interface::MountIdentity::directory(held.unwrap_or(&path))
        .ok()
        .map(|identity| identity.mount);
    let mut entries = Vec::new();
    let mut skipped = 0;
    for child in reader {
        if cancelled.load(Ordering::Relaxed) {
            return Err("Directory read cancelled".into());
        }
        if entries.len() >= limit {
            skipped += 1;
            break;
        }
        match child {
            Ok(child) => {
                entries.push(read_child(child, &path, held, catalog.as_ref(), cancelled)?);
            }
            Err(error) => {
                if catalog.is_some() && entries.is_empty() {
                    return Err(directory_read_error(held.unwrap_or(&path), error));
                }
                skipped += 1;
            }
        }
    }
    entries.sort_by(|a, b| {
        b.directory
            .cmp(&a.directory)
            .then_with(|| a.path.file_name().cmp(&b.path.file_name()))
    });
    colmap_revisions(&mut entries);
    if held.is_none() && catalog.is_none() {
        game_companions(&mut entries);
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for entry in &entries {
        entry.path.hash(&mut hasher);
        entry.revision.hash(&mut hasher);
        for revision in [
            entry.sigmf_pair_revision(),
            entry.package_revision(),
            entry.minecraft_world,
        ]
        .into_iter()
        .flatten()
        {
            revision.hash(&mut hasher);
        }
    }
    skipped.hash(&mut hasher);
    object.hash(&mut hasher);
    mount.hash(&mut hasher);
    if mount
        != crate::kernel_interface::MountIdentity::directory(held.unwrap_or(&path))
            .ok()
            .map(|identity| identity.mount)
    {
        return Err("Directory mount changed while reading".into());
    }
    if object
        != std::fs::metadata(held.unwrap_or(&path))
            .ok()
            .map(|metadata| (metadata.dev(), metadata.ino()))
    {
        return Err("Directory was replaced while reading".into());
    }
    let system = !crate::kernel_interface::classify(held.unwrap_or(&path))
        .is_ok_and(|kind| !kind.protected());
    Ok(Directory {
        system,
        signature: hasher.finish(),
        path,
        entries,
        skipped,
        object,
        mount,
    })
}

// Only inspect names already enumerated and sorted above. In particular,
// no extra open/stat calls during the directory scan.
fn game_companions(entries: &mut [Entry]) {
    let start = entries.partition_point(|entry| entry.directory);
    let files = &mut entries[start..];
    let ordinary = |e: &Entry| e.regular_file && e.system.is_none() && !e.symlink;
    for i in 0..files.len() {
        let entry = &files[i];
        if entry.recognized_format.is_some() || !ordinary(entry) {
            continue;
        }
        let Some((sidecar, _)) = entry.game_companion() else {
            continue;
        };
        let Ok(j) =
            files.binary_search_by(|other| other.path.file_name().cmp(&sidecar.file_name()))
        else {
            continue;
        };
        if ordinary(&files[j])
            && let Some(id) = files[j].identity
        {
            files[i].recognized_format = Some(FormatHint::GameCompanion {
                revision: identity_revision(id),
            });
        }
    }
}

// A change to any camera, pose or point file invalidates all three previews.
// Use only this enumeration's observations, with separate text and binary sets.
fn colmap_revisions(entries: &mut [Entry]) {
    let mut members = [Vec::new(), Vec::new()];
    for (index, entry) in entries.iter().enumerate() {
        if matches!(entry.recognized_format, Some(FormatHint::Colmap { .. })) {
            members[usize::from(entry.path.extension().is_some_and(|s| s == "bin"))].push(index);
        }
    }
    for group in members {
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        for &index in &group {
            entries[index].path.hash(&mut hash);
            entries[index].revision.hash(&mut hash);
        }
        for index in group {
            entries[index].recognized_format = Some(FormatHint::Colmap {
                group_revision: hash.finish(),
            });
        }
    }
}
fn format_hint(path: &Path, cancelled: &AtomicBool) -> Option<FormatHint> {
    use crate::file_format::Format;

    if crate::audio::is_ambiguous_audio_path(path) && crate::audio::is_audio_file(path, cancelled) {
        return Some(FormatHint::Audio);
    }
    if crate::model3d::recognize_colmap(path) {
        return Some(FormatHint::Colmap { group_revision: 0 });
    }
    if crate::model3d::recognize_nx(path) {
        return Some(FormatHint::NxPart);
    }
    if crate::engineering::iq::is_sigmf_path(path) {
        return Some(FormatHint::IqCapture {
            pair_revision: crate::engineering::iq::pair_revision(path, cancelled).ok(),
        });
    }
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pgm"))
        && crate::file_source::read_file_bytes(path, 20, false, true)
            .is_ok_and(|head| file_format::program_header(&head))
    {
        return Some(FormatHint::Document(Format::Reference));
    }
    if crate::raw_image::phase_one_capture(path, cancelled) {
        return Some(FormatHint::PhaseOneCapture);
    }
    let format = file_format::recognize_engineering(path, cancelled).or_else(|| {
        (crate::eda::ltspice::is_schematic_path(path)
            || crate::eda::is_gerber_gbr_path(path)
            || crate::eda::is_spice_raw_path(path)
            || crate::eda::is_import_path(path, cancelled))
        .then_some(Format::Eda)
    })?;
    Some(FormatHint::Document(format))
}

/// Adapts one worker-side observation to the logical directory address.
fn read_child(
    child: std::fs::DirEntry,
    path: &Path,
    held: Option<&Path>,
    catalog: Option<&crate::catalog_metadata::CatalogMount>,
    cancelled: &AtomicBool,
) -> Result<Entry, String> {
    let mut entry = read_entry(child, held.is_none() && catalog.is_none());
    if held.is_none() && catalog.is_none() && entry.regular_file {
        entry.recognized_format = format_hint(&entry.path, cancelled);
    }
    if let Some(status) = catalog.and_then(|view| view.status(&entry.path)) {
        if matches!(
            status,
            crate::catalog_metadata::CatalogEntryStatus::MetadataOnly(_)
        ) {
            entry.regular_file = false;
            entry.typescript = false;
        }
        if entry.directory || !entry.regular_file {
            entry.size = status.label().into();
        }
        entry.catalog_status = Some(status);
    }
    if let Some(held) = held {
        entry.path = path.join(
            entry
                .path
                .strip_prefix(held)
                .map_err(|error| error.to_string())?,
        );
    }
    Ok(entry)
}

fn directory_read_error(path: &Path, error: std::io::Error) -> String {
    if let Some(status) =
        crate::catalog_metadata::CatalogMount::detect(path).and_then(|view| view.status(path))
    {
        match status {
            crate::catalog_metadata::CatalogEntryStatus::NotCatalogued => format!(
                "{}: this folder's contents were excluded from the saved catalog",
                status.label()
            ),
            _ => {
                format!("{}: {}", status.label(), status.explanation())
            }
        }
    } else {
        error.to_string()
    }
}

fn package_marker(
    path: &Path,
    root: &crate::kernel_interface::DocumentResources,
) -> Option<(PackageKind, std::fs::File)> {
    file_format::package_markers(path)
        .iter()
        .find_map(|name| root.open_reference_no_links(name).ok())
        .map(|file| (PackageKind::Indexed, file))
        .or_else(|| file_format::ros2_metadata(root).map(|file| (PackageKind::Ros2, file)))
        .or_else(|| file_format::dicom_marker(root).map(|file| (PackageKind::Dicom, file)))
}

fn index_revision(file: &std::fs::File) -> Option<u64> {
    Some(identity_revision(identity(&file.metadata().ok()?)))
}

fn identity_revision(id: Identity) -> u64 {
    let mut revision = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut revision);
    revision.finish()
}

fn directory_hint(path: &Path) -> Option<FormatHint> {
    let root = crate::kernel_interface::DocumentResources::in_directory(path).ok()?;
    let (kind, marker) = package_marker(path, &root)?;
    Some(FormatHint::Package {
        kind,
        marker_revision: index_revision(&marker)?,
    })
}

/// Observes an entry, optionally probing content hints on the listing worker.
///
/// Protected/nonregular sources never enter that payload probe. Failed metadata
/// remains a warning or unavailable observation in the returned snapshot.
pub fn read_entry(child: std::fs::DirEntry, inspect_content_hints: bool) -> Entry {
    let path = child.path();
    let symlink = child.file_type().is_ok_and(|kind| kind.is_symlink());
    let metadata = std::fs::metadata(&path);
    let directory = metadata.as_ref().is_ok_and(|data| data.is_dir());
    let route = crate::kernel_interface::classify(&path).ok();
    let system = route.filter(|kind| kind.semantic());
    let regular_file = route == Some(crate::kernel_interface::Kind::Content)
        && metadata.as_ref().is_ok_and(|data| data.is_file());
    let modified = metadata.as_ref().ok().and_then(|data| data.modified().ok());
    let warning = metadata.as_ref().err().map(|error| error.to_string());
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    if let Ok(data) = &metadata {
        identity(data).hash(&mut hasher);
    }
    let link_metadata = std::fs::symlink_metadata(&path);
    let entry_identity = link_metadata.as_ref().ok().map(identity);
    entry_identity.hash(&mut hasher);
    let inspect_directory = inspect_content_hints
        && directory
        && !symlink
        && route == Some(crate::kernel_interface::Kind::Content);
    Entry {
        recognized_format: inspect_directory.then(|| directory_hint(&path)).flatten(),
        typescript: inspect_content_hints
            && regular_file
            && crate::text_format::is_typescript_source(&path),
        revision: hasher.finish(),
        identity: entry_identity,
        hidden: child.file_name().as_bytes().starts_with(b"."),
        name: display_path(Path::new(&child.file_name())),
        minecraft_world: (inspect_content_hints
            && directory
            && route == Some(crate::kernel_interface::Kind::Content))
        .then(|| crate::minecraft::directory_hint(&path))
        .flatten()
        .map(|marker| {
            let mut revision = std::collections::hash_map::DefaultHasher::new();
            marker.hash(&mut revision);
            revision.finish()
        }),
        path,
        directory,
        regular_file,
        system,
        symlink,
        size_bytes: metadata.as_ref().map_or(0, |data| data.len()),
        size: if directory {
            "—".into()
        } else {
            metadata
                .as_ref()
                .map(|data| format_size(data.len()))
                .unwrap_or_else(|_| "—".into())
        },
        modified: modified
            .map(|time| {
                DateTime::<Local>::from(time)
                    .format("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_else(|| "—".into()),
        modified_time: modified,
        created_time: metadata.as_ref().ok().and_then(|data| data.created().ok()),
        warning,
        catalog_status: None,
    }
}

/// Formats the existing inventory byte-size label in binary units.
pub fn format_size(bytes: u64) -> String {
    format_binary_size(bytes, &[("KiB", 1), ("MiB", 1), ("GiB", 1), ("TiB", 1)])
}

pub(crate) fn format_binary_size(bytes: u64, units: &[(&str, usize)]) -> String {
    if bytes < 1024 || units.is_empty() {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < units.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let (label, precision) = units[unit];
    format!("{value:.precision$} {label}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
/// Metadata fingerprint preserving object, size, mtime, ctime and mode.
///
/// Its tuple serialization is retained for existing inventories and indexes.
pub struct Identity(u64, u64, u64, i64, i64, i64, i64, u32);

/// Captures the existing full metadata fingerprint.
pub fn identity(data: &std::fs::Metadata) -> Identity {
    Identity(
        data.dev(),
        data.ino(),
        data.len(),
        data.mtime(),
        data.mtime_nsec(),
        data.ctime(),
        data.ctime_nsec(),
        data.mode(),
    )
}

impl Identity {
    /// Returns the observed device and inode pair.
    pub fn object(self) -> (u64, u64) {
        (self.0, self.1)
    }
    /// Checks identity after rename, allowing only the expected ctime change.
    ///
    /// Object identity, contents, mode and mtime must match before removing a
    /// quarantined move source; the caller still owns ordinary-source admission.
    pub fn after_rename_matches(self, actual: Self) -> bool {
        (self.0, self.1, self.2, self.3, self.4, self.7)
            == (actual.0, actual.1, actual.2, actual.3, actual.4, actual.7)
    }
}

/// Rechecks the existing enumeration revision against current metadata.
///
/// # Errors
/// Returns metadata failures or a changed file/directory-entry fingerprint.
pub fn check_revision(path: &Path, revision: u64) -> Result<(), String> {
    if current_revision(path)? != revision {
        return Err("File changed since enumeration".into());
    }
    Ok(())
}

/// Capture the revision used by file readers when a path did not come from
/// a directory listing. This is a cache key, not permission to open the file.
///
/// # Errors
/// Reports a missing or inaccessible path or link target.
pub fn current_revision(path: &Path) -> Result<u64, String> {
    let mut version = std::collections::hash_map::DefaultHasher::new();
    identity(&std::fs::metadata(path).map_err(|e| e.to_string())?).hash(&mut version);
    Some(identity(
        &std::fs::symlink_metadata(path).map_err(|e| e.to_string())?,
    ))
    .hash(&mut version);
    Ok(version.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_and_waveform_signatures_take_precedence_over_brush_and_photo_suffixes() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let waveform =
            "Title: * filter\r\nPlotname: Transient Analysis\r\nNo. Variables: 3\r\nBinary:\r\n";
        let utf16: Vec<u8> = waveform.encode_utf16().flat_map(u16::to_le_bytes).collect();
        std::fs::write(folder.join("filter.RAW"), utf16).unwrap();
        std::fs::write(folder.join("board.GBR"), b"%FSLAX24Y24*%\n%MOMM*%\nM02*").unwrap();
        std::fs::write(folder.join("camera.raw"), b"II*\0").unwrap();
        std::fs::write(folder.join("brush.gbr"), b"unrecognized").unwrap();
        let directory = read_directory(folder, &AtomicBool::new(false)).unwrap();
        assert_eq!(directory.entries.len(), 4);
        for entry in directory.entries {
            assert_eq!(
                entry.is_eda(),
                matches!(entry.name.as_str(), "filter.RAW" | "board.GBR"),
                "{}",
                entry.name
            );
            assert_eq!(entry.is_photo(), entry.name == "camera.raw");
            assert_eq!(entry.is_brush(), entry.name == "brush.gbr");
        }
    }

    #[test]
    fn phase_one_cap_is_a_photo_only_with_a_camera_header() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let token = AtomicBool::new(false);
        for (name, header) in [("big.cap", b"MMMMRawT"), ("little.CAP", b"IIIITwaR")] {
            std::fs::write(folder.join(name), header).unwrap();
        }
        std::fs::write(folder.join("unknown.cap"), b"not a raw camera").unwrap();
        std::fs::write(
            folder.join("wire.cap"),
            [
                0xd4, 0xc3, 0xb2, 0xa1, 2, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0, 0, 1, 0,
                0, 0,
            ],
        )
        .unwrap();
        let snapshot = read_directory(folder, &token).unwrap();
        assert_eq!(snapshot.entries.len(), 4);
        for entry in snapshot.entries {
            assert_eq!(
                entry.is_photo(),
                matches!(entry.name.as_str(), "big.cap" | "little.CAP")
            );
            assert_eq!(
                entry.document_format(),
                (entry.name == "wire.cap").then_some(file_format::Format::PacketCapture)
            );
        }
    }

    #[test]
    fn pinned_directory_classification_uses_its_original_mount() {
        let scratch = tempfile::tempdir().unwrap();
        let original = scratch.path().join("content");
        std::fs::create_dir(&original).unwrap();
        std::fs::write(original.join("original.txt"), "fixture").unwrap();
        let pinned = std::fs::File::open(&original).unwrap();
        std::fs::rename(&original, scratch.path().join("moved")).unwrap();
        std::os::unix::fs::symlink("/proc", &original).unwrap();
        let observed =
            read_pinned_directory(&original, &pinned, &AtomicBool::new(false), 10).unwrap();
        assert!(!observed.system);
        assert_eq!(observed.entries.len(), 1);
        assert_eq!(observed.entries[0].path, original.join("original.txt"));
    }

    #[test]
    fn dicom_folder_detection_requires_two_regular_images_and_no_unrelated_files() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("scans");
        std::fs::create_dir(&folder).unwrap();
        let package =
            || read_directory(tmp.path(), &false.into()).unwrap().entries[0].is_document_package();
        let mut prefix = [0; 132];
        prefix[128..].copy_from_slice(b"DICM");
        std::fs::write(folder.join("a.DCM"), prefix).unwrap();
        assert!(!package());
        std::os::unix::fs::symlink("a.DCM", folder.join("b.dcm")).unwrap();
        assert!(!package());
        std::fs::remove_file(folder.join("b.dcm")).unwrap();
        std::fs::write(folder.join("b.dcm"), b"legacy schematic library").unwrap();
        assert!(!package());
        std::fs::write(folder.join("b.dcm"), prefix).unwrap();
        assert!(package());
        let list = read_directory(&folder, &false.into()).unwrap();
        for entry in list.entries {
            assert_eq!(
                entry.document_format(),
                Some(file_format::Format::Reference)
            );
            assert_eq!(file_format::inspection_extension(&entry.path), None);
        }
        std::fs::write(folder.join("notes.txt"), "mixed folder").unwrap();
        assert!(!package());
    }

    #[test]
    fn changing_sigmf_dataset_changes_listing_pair_but_not_metadata_revision() {
        let folder = tempfile::tempdir().unwrap();
        let metadata = folder.path().join("radio.sigmf-meta");
        let data = folder.path().join("radio.sigmf-data");
        std::fs::write(
            &metadata,
            r#"{"global":{"core:version":"1.2.0","core:datatype":"ci8","core:sample_rate":1000},"captures":[],"annotations":[]}"#,
        )
        .unwrap();
        std::fs::write(&data, [0; 16]).unwrap();
        let cancel = AtomicBool::new(false);
        let before = read_directory(folder.path(), &cancel).unwrap();
        std::fs::write(&data, [0; 32]).unwrap();
        let after = read_directory(folder.path(), &cancel).unwrap();
        let a = before
            .entries
            .iter()
            .find(|entry| entry.path == metadata)
            .unwrap();
        let b = after
            .entries
            .iter()
            .find(|entry| entry.path == metadata)
            .unwrap();
        assert_eq!(a.revision, b.revision);
        assert!(a.sigmf_pair_revision().is_some());
        assert!(b.sigmf_pair_revision().is_some());
        assert_ne!(a.sigmf_pair_revision(), b.sigmf_pair_revision());
        assert_ne!(before.signature, after.signature);
    }
}
