//! Disposable source-reader process. No source payload is read on the UI thread.
mod documents;
mod inventory;
mod media;
mod svg;
pub mod verification;
mod video;
use super::policy::{self, Root};
use crate::SearchError;
use base64::Engine;
#[cfg(not(any(
    target_arch = "x86_64",
    all(target_arch = "aarch64", target_feature = "neon")
)))]
use base64::engine::general_purpose::STANDARD;
use little_clip_core::file_inventory::{self as filesystem, Directory, Entry};
use little_clip_core::process::CommandRequest;
use rustix::process::{
    DumpableBehavior, Resource, Rlimit, getrlimit, set_dumpable_behavior, setrlimit,
};
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

// Media thumbnails can be much larger than the surrounding JSON protocol.
#[cfg(any(
    target_arch = "x86_64",
    all(target_arch = "aarch64", target_feature = "neon")
))]
static STANDARD: std::sync::LazyLock<base64::engine::simd::Simd> = std::sync::LazyLock::new(|| {
    base64::engine::simd::Simd::standard(base64::engine::general_purpose::PAD)
});

// Decoder admission, independent of extension classification. In particular,
// disguised HLS/concat/playlist inputs cannot fetch URLs or unrelated files.
const AUDIO_DEMUXERS: &str =
    "wav,mp3,flac,ogg,aac,aiff,asf,ape,wv,tta,ac3,eac3,dts,amr,au,caf,mov,mp4,m4a,3gp,3g2,mj2";

pub use crate::source::SourceRoot;

#[derive(Clone, Serialize, Deserialize)]
pub enum Request {
    Restore {
        fds: [i32; 3],
        max_bytes: u64,
        max_vectors: u64,
        page_size: u32,
    },
    ImageHash {
        entry: Entry,
        cached: Option<u64>,
    },
    Probe(#[serde(with = "little_clip_core::path_serde")] PathBuf),
    List {
        #[serde(default)]
        output: Option<i32>,
        root: SourceRoot,
        #[serde(with = "little_clip_core::path_serde")]
        path: PathBuf,
        hidden: bool,
        #[serde(with = "little_clip_core::path_serde::list")]
        exclusions: Vec<PathBuf>,
    },
    Watch {
        root: SourceRoot,
        #[serde(with = "little_clip_core::path_serde")]
        path: PathBuf,
        fd: i32,
    },
    Extract {
        root: SourceRoot,
        entry: Entry,
        cursor: usize,
        /// Literal search never decodes unsupported media or renders PDF pages.
        #[serde(default)]
        text_only: bool,
    },
    Header {
        root: SourceRoot,
        entry: Entry,
    },
    Verify {
        root: SourceRoot,
        entry: Entry,
    },
    Fingerprint {
        root: SourceRoot,
        entry: Entry,
    },
    VerifyBatch {
        root: SourceRoot,
        entries: Vec<Entry>,
    },
    Absent {
        root: SourceRoot,
        #[serde(with = "little_clip_core::path_serde")]
        path: PathBuf,
    },
}
#[derive(Serialize, Deserialize)]
pub enum WatchRegistration {
    Ready(i32),
    /// Registration did not change the inotify instance.
    Unavailable(String),
}
#[derive(Serialize, Deserialize)]
pub enum Reply {
    Restored(u64),
    ImageHash(u64),
    Watch(WatchRegistration),
    Root(SourceRoot),
    Directory(Inventory),
    DirectoryWritten,
    Prepared(Prepared),
    Header(String),
    Verified,
    Fingerprint(Option<[u8; 32]>),
    VerifiedBatch(Vec<usize>),
}
#[derive(Serialize, Deserialize)]
pub struct Inventory {
    pub directory: Directory,
    pub storage_bytes: u64,
    // In-process admission ownership; never accepted from a helper response.
    #[serde(skip)]
    pub permit: Option<Arc<()>>,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Prepared {
    pub text: String,
    /// Encoded PNG or WAV; never a path to source material.
    pub data: Option<String>,
    pub modality: String,
    pub location: String,
    pub next: Option<usize>,
    pub coverage: String,
    #[serde(default)]
    pub vision_tokens: Option<u32>,
    /// Subsequent Office (location, text) parts in reverse order. One pinned
    /// read covers the entire bounded document, including all of its cursors.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub document_parts: Vec<(String, String)>,
}
impl Prepared {
    fn validate_staging(&self) -> Result<(), String> {
        let mut remaining = documents::TEXT_LIMIT;
        if !self.document_parts.is_empty() {
            let count = self.document_parts.len();
            if self.modality != "text"
                || self.data.is_some()
                || self.next.is_none_or(|next| {
                    next == 0 || next.saturating_add(count) > documents::PART_LIMIT
                })
            {
                return Err("Invalid document cursor batch".into());
            }
            for (location, text) in &self.document_parts {
                if location.len() > 2048 || text.len() > remaining {
                    return Err("Document parts exceed the staging budget".into());
                }
                remaining -= text.len();
            }
        }
        if self.text.len() > remaining
            || self
                .data
                .as_ref()
                .is_some_and(|data| data.len() > 16 * 1024 * 1024)
            || self.location.len() > 2048
            || self.coverage.len() > 3072
            || !matches!(self.modality.as_str(), "" | "text" | "image" | "audio")
        {
            return Err("Prepared source exceeds its staging budget".into());
        }
        Ok(())
    }
}

/// Share one extraction across consecutive Office parts. A new cursor outside
/// the returned batch still goes through source admission and verification.
pub(crate) fn parts<'a>(
    root: &'a SourceRoot,
    entry: &'a Entry,
    stop: &'a AtomicBool,
    text_only: bool,
) -> impl FnMut(usize) -> Result<Prepared, String> + 'a {
    let mut queued = None;
    move |cursor| {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(SearchError::Cancelled.into());
        }
        let mut part = if let Some((index, part)) = queued.take()
            && index == cursor
        {
            part
        } else {
            let Reply::Prepared(part) = call(
                &Request::Extract {
                    root: root.clone(),
                    entry: entry.clone(),
                    cursor,
                    text_only,
                },
                stop,
            )?
            else {
                return Err("Invalid document extraction reply".into());
            };
            part
        };
        queued = part.next.zip(part.take_document_part());
        Ok(part)
    }
}

/// Executes one guarded read through the current host's disposable reader.
///
/// # Errors
/// Returns cancellation, child, bounded-protocol or operation failures.
pub fn call(request: &Request, cancel: &AtomicBool) -> Result<Reply, SearchError> {
    if matches!(request, Request::List { output: None, .. }) {
        inventory::call(request, cancel)
    } else {
        call_with(request, CommandRequest::new("/proc/self/exe"), cancel)
    }
}

pub fn watch(
    root: &SourceRoot,
    path: &Path,
    handle: &std::fs::File,
    cancel: &AtomicBool,
) -> Result<WatchRegistration, SearchError> {
    let (command, fd) = CommandRequest::new("/proc/self/exe")
        .inherit_handle(handle)
        .map_err(|e| e.to_string())?;
    match call_with(
        &Request::Watch {
            root: root.clone(),
            path: path.into(),
            fd,
        },
        command,
        cancel,
    )? {
        Reply::Watch(wd) => Ok(wd),
        _ => Err("Invalid watch registration reply".into()),
    }
}

pub fn prepare_restore(
    handles: [&std::fs::File; 3],
    max_bytes: u64,
    max_vectors: u64,
    page_size: u32,
    cancel: &AtomicBool,
) -> Result<u64, String> {
    let mut command = CommandRequest::new("/proc/self/exe");
    let mut fds = [0; 3];
    for (index, handle) in handles.into_iter().enumerate() {
        let (next, fd) = command.inherit_handle(handle).map_err(|e| e.to_string())?;
        command = next;
        fds[index] = fd;
    }
    match call_with(
        &Request::Restore {
            fds,
            max_bytes,
            max_vectors,
            page_size,
        },
        command,
        cancel,
    )? {
        Reply::Restored(vectors) => Ok(vectors),
        _ => Err("Invalid index restore reply".into()),
    }
}

fn restore_helper(
    fds: [i32; 3],
    max_bytes: u64,
    max_vectors: u64,
    page_size: u32,
) -> Result<Reply, String> {
    if fds.iter().any(|fd| *fd < 3) || fds[0] == fds[1] || fds[1] == fds[2] || fds[0] == fds[2] {
        return Err("Invalid inherited restore descriptors".into());
    }
    let handles = fds
        .map(|fd| {
            little_clip_core::process::duplicate_inherited_handle(fd).map_err(|e| e.to_string())
        })
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    super::store::prepare_in_helper(
        &handles[0],
        &handles[1],
        &handles[2],
        max_bytes,
        max_vectors,
        page_size,
    )
    .map(Reply::Restored)
}

fn call_with(
    request: &Request,
    command: CommandRequest,
    cancel: &AtomicBool,
) -> Result<Reply, SearchError> {
    let timeout = match request {
        Request::Restore { .. } => 300,
        Request::Extract { entry, .. } if text_kind(entry).is_some() => 30,
        _ => 90,
    };
    let output = command
        .die_with_parent()
        .arg("--internal-file-search-reader")
        .stdin_bytes(serde_json::to_vec(request).map_err(|e| e.to_string())?)
        .own_process_group()
        .timeout(Duration::from_secs(timeout))
        .max_output_bytes(24 * 1024 * 1024)
        .run_cancellable(cancel)?;
    if !output.status.success() || output.stdout_truncated {
        return Err(format!("Search reader failed: {}", output.stderr_lossy()).into());
    }
    let reply = serde_json::from_slice::<Result<Reply, String>>(&output.stdout)
        .map_err(|e| format!("Invalid search reader reply: {e}"))??;
    if let Reply::Prepared(prepared) = &reply {
        prepared.validate_staging()?;
    }
    Ok(reply)
}

/// Runs one request in the disposable, explicitly dispatched reader process.
///
/// Restricts the process before reading stdin and applies an operation-specific CPU budget.
/// Never call this in a GUI or coordinator process. Hosts must dispatch
/// `--internal-file-search-reader` before ordinary CLI/application startup.
///
/// # Errors
/// Returns invalid/oversized input, limit installation or response I/O failures.
/// Operation failures retain the existing serialized result protocol.
pub fn run() -> Result<(), String> {
    lower_reader_limit(Resource::As, 2 * 1024 * 1024 * 1024, 2 * 1024 * 1024 * 1024)?;
    lower_reader_limit(Resource::Core, 0, 0)?;
    lower_reader_limit(Resource::Cpu, 240, 250)?;
    set_dumpable_behavior(DumpableBehavior::NotDumpable).map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    std::io::stdin()
        .take(16 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 16 * 1024 * 1024 {
        return Err("Search reader request exceeds limit".into());
    }
    let request = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let (cpu, hard) = match &request {
        Request::Restore { .. } => (240, 250),
        Request::Extract { entry, .. } if text_kind(entry).is_some() => {
            if !little_clip_core::document::is_rtf(&entry.path) {
                let budget = document_address_limit().map_err(|e| e.to_string())?;
                lower_reader_limit(Resource::As, budget, budget)?;
            }
            (20, 25)
        }
        _ => (60, 70),
    };
    lower_reader_limit(Resource::Cpu, cpu, hard)?;
    let result = execute(request);
    serde_json::to_writer(std::io::stdout().lock(), &result).map_err(|e| e.to_string())
}

// The reader re-execs the Files binary. Its mapped code and assets can already
// consume most of a standalone decoder's allowance. Budget additional virtual
// memory for document decoding under the inherited and 2 GiB ceilings.
fn document_address_limit() -> std::io::Result<u64> {
    use little_clip_core::kernel_interface::{self, Filesystem, Kind};
    let pin = kernel_interface::pin(Path::new("/proc/self/status"), false)?;
    if !pin.metadata()?.is_file()
        || !matches!(
            kernel_interface::classify_handle(&pin)?,
            Kind::Kernel {
                filesystem: Filesystem::Proc
            }
        )
    {
        return Err(std::io::Error::other("Expected a procfs status file"));
    }
    let mut status = Vec::new();
    std::fs::File::open(format!("/proc/self/fd/{}", pin.as_raw_fd()))?
        .take(4096)
        .read_to_end(&mut status)?;
    String::from_utf8_lossy(&status)
        .lines()
        .find_map(|line| line.strip_prefix("VmSize:"))
        .and_then(|size| size.strip_suffix(" kB"))
        .and_then(|size| size.trim().parse::<u64>().ok())
        .and_then(|kib| kib.checked_mul(1024))
        .and_then(|mapped| mapped.checked_add(768 << 20))
        .ok_or_else(|| std::io::Error::other("Missing reader address space size"))
}

// Called only by the disposable reader entry point.
fn lower_reader_limit(resource: Resource, soft: u64, hard: u64) -> Result<(), String> {
    let inherited = getrlimit(resource);
    let maximum = hard.min(inherited.maximum.unwrap_or(hard));
    let current = soft.min(maximum).min(inherited.current.unwrap_or(soft));
    setrlimit(
        resource,
        Rlimit {
            current: Some(current),
            maximum: Some(maximum),
        },
    )
    .map_err(|error| error.to_string())
}

fn execute(request: Request) -> Result<Reply, String> {
    match request {
        Request::Restore {
            fds,
            max_bytes,
            max_vectors,
            page_size,
        } => restore_helper(fds, max_bytes, max_vectors, page_size),
        Request::ImageHash { entry, cached } => image_hash(&entry, cached),
        Request::Probe(path) => SourceRoot::capture(&path).map(Reply::Root),
        Request::VerifyBatch { root, entries } => verify_batch(&root, &entries),
        Request::Absent { root, path } => absence(&root, &path),
        Request::List {
            root,
            path,
            hidden,
            exclusions,
            output,
        } => inventory::reply(list(&root, &path, hidden, &exclusions)?, output),
        Request::Watch { root, path, fd } => attach_watch(&root, &path, fd).map(Reply::Watch),
        Request::Verify { root, entry } => verify_target(&root, &entry),
        Request::Fingerprint { root, entry } => fingerprint(&root, &entry),
        Request::Extract {
            root,
            entry,
            cursor,
            text_only,
        } => {
            let origin = root.validate()?;
            let mut file = source(&origin, &entry)?;
            let prepared = extract(&entry, &mut file, cursor, text_only)?;
            verify(&origin, &entry, &file)?;
            Ok(Reply::Prepared(prepared))
        }
        Request::Header { root, entry } => {
            let origin = root.validate()?;
            let file = source(&origin, &entry)?;
            let mut bytes = Vec::new();
            (&file)
                .take(8192)
                .read_to_end(&mut bytes)
                .map_err(|error| error.to_string())?;
            verify(&origin, &entry, &file)?;
            // Keep only the valid UTF-8 prefix. An invalid/truncated body must
            // not damage a complete header, and replacement characters must
            // never manufacture a field inside a malformed header.
            let valid = std::str::from_utf8(&bytes).map_or_else(
                |error| std::str::from_utf8(&bytes[..error.valid_up_to()]).unwrap_or_default(),
                |text| text,
            );
            Ok(Reply::Header(valid.into()))
        }
    }
}

fn fingerprint(root: &SourceRoot, entry: &Entry) -> Result<Reply, String> {
    use sha2::{Digest, Sha256};
    let origin = root.validate()?;
    let mut file = source(&origin, entry)?;
    if entry.size_bytes > 64 * 1024 * 1024 {
        return Ok(Reply::Fingerprint(None));
    }
    let mut digest = Sha256::new();
    let mut remaining = entry.size_bytes;
    let mut buffer = [0u8; 65536];
    while remaining > 0 {
        let length = remaining.min(buffer.len() as u64) as usize;
        file.read_exact(&mut buffer[..length])
            .map_err(|e| e.to_string())?;
        digest.update(&buffer[..length]);
        remaining -= length as u64;
    }
    // The same pinned source and its path must still have the captured revision.
    verify(&origin, entry, &file)?;
    Ok(Reply::Fingerprint(Some(digest.finalize().into())))
}

fn attach_watch(root: &SourceRoot, path: &Path, fd: i32) -> Result<WatchRegistration, String> {
    let prepare = || -> Result<_, String> {
        let origin = root.validate()?;
        if !path.starts_with(&root.path) {
            return Err("Watch is outside the enrolled root".into());
        }
        let folder = origin.child(path)?;
        if folder.path != path || folder.device != root.device {
            return Err("Watch crosses an alias or mount".into());
        }
        Ok((origin, folder))
    };
    let (origin, folder) = match prepare() {
        Ok(pinned) => pinned,
        Err(error) => return Ok(WatchRegistration::Unavailable(error)),
    };
    let label =
        std::ffi::CString::new(format!("/proc/self/fd/{}", folder.directory.as_raw_fd())).unwrap();
    let mask = libc::IN_ONLYDIR
        | libc::IN_MODIFY
        | libc::IN_CLOSE_WRITE
        | libc::IN_ATTRIB
        | libc::IN_CREATE
        | libc::IN_DELETE
        | libc::IN_MOVED_FROM
        | libc::IN_MOVED_TO
        | libc::IN_DELETE_SELF
        | libc::IN_MOVE_SELF;
    let instance = match little_clip_core::process::duplicate_inherited_handle(fd) {
        Ok(instance) => instance,
        Err(error) => return Ok(WatchRegistration::Unavailable(error.to_string())),
    };
    let wd = match rustix::fs::inotify::add_watch(
        &instance,
        label.as_c_str(),
        rustix::fs::inotify::WatchFlags::from_bits_retain(mask),
    ) {
        Ok(wd) => wd,
        Err(error) => return Ok(WatchRegistration::Unavailable(error.to_string())),
    };
    if let Err(error) = folder.revalidate().and_then(|_| origin.revalidate()) {
        let _ = rustix::fs::inotify::remove_watch(&instance, wd);
        return Err(error);
    }
    Ok(WatchRegistration::Ready(wd))
}

fn image_hash(entry: &Entry, cached: Option<u64>) -> Result<Reply, String> {
    if !entry.is_photo() || entry.symlink {
        return Err("Choose an ordinary image file".into());
    }
    let check_policy = || {
        if little_clip_core::drives::index_excluded(&entry.path) {
            Err("Drive policy excludes this image from indexing".to_string())
        } else {
            Ok(())
        }
    };
    check_policy()?;
    let file = little_clip_core::kernel_interface::open_content(&entry.path, false)
        .map_err(|e| e.to_string())?;
    if entry.identity
        != Some(filesystem::identity(
            &file.metadata().map_err(|e| e.to_string())?,
        ))
    {
        return Err("Image changed since enumeration".into());
    }
    let hash = match cached {
        Some(hash) => hash,
        None => little_clip_core::gallery_image::hash::perceptual(
            &entry.path,
            entry.revision,
            &AtomicBool::new(false),
        )?,
    };
    filesystem::check_revision(&entry.path, entry.revision)?;
    if entry.identity
        != Some(filesystem::identity(
            &file.metadata().map_err(|e| e.to_string())?,
        ))
    {
        return Err("Image changed during analysis".into());
    }
    check_policy()?;
    Ok(Reply::ImageHash(hash))
}

fn verify_target(root: &SourceRoot, entry: &Entry) -> Result<Reply, String> {
    let origin = root.validate()?;
    if entry.directory {
        if entry.symlink || !entry.path.starts_with(&root.path) {
            return Err("Search directory is outside its source".into());
        }
        let folder = origin.child(&entry.path)?;
        if folder.path != entry.path
            || entry.identity.map(|id| id.object()) != Some((folder.device, folder.inode))
        {
            return Err("Search directory changed since enumeration".into());
        }
        origin.revalidate()?;
    } else {
        let file = source(&origin, entry)?;
        verify(&origin, entry, &file)?;
    }
    Ok(Reply::Verified)
}

fn verify_batch(root: &SourceRoot, entries: &[Entry]) -> Result<Reply, String> {
    if entries.len() > 1000 {
        return Err("Validation batch exceeds result cap".into());
    }
    let origin = root.validate()?;
    let accepted = entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            let file = source(&origin, entry).ok()?;
            verify(&origin, entry, &file).ok()?;
            Some(index)
        })
        .collect();
    origin.revalidate()?;
    Ok(Reply::VerifiedBatch(accepted))
}

fn absence(root: &SourceRoot, path: &Path) -> Result<Reply, String> {
    let origin = root.validate()?;
    if !path.starts_with(&root.path) || path == root.path.as_path() {
        return Err("Invalid absence-check scope".into());
    }
    origin.confirms_absence(path)?;
    origin.revalidate()?;
    Ok(Reply::Verified)
}
fn list(
    root: &SourceRoot,
    path: &Path,
    hidden: bool,
    exclusions: &[PathBuf],
) -> Result<Directory, String> {
    if policy::excluded_by_user(path, exclusions) {
        return Err("Directory is excluded by search preferences".into());
    }
    let origin = root.validate()?;
    if !path.starts_with(&root.path) {
        return Err("Directory is outside the enrolled root".into());
    }
    let folder = origin.child(path)?;
    if folder.path != path || folder.device != root.device {
        return Err("Search does not cross aliases or nested mounts".into());
    }
    let mut directory = filesystem::read_pinned_directory(
        path,
        &folder.directory,
        &AtomicBool::new(false),
        100_000,
    )?;
    directory = admit_inventory(&origin, directory, hidden, exclusions);
    folder.revalidate()?;
    origin.revalidate()?;
    Ok(directory)
}

fn admit_inventory(
    origin: &Root,
    mut directory: Directory,
    hidden: bool,
    exclusions: &[PathBuf],
) -> Directory {
    directory.skipped += directory
        .entries
        .iter()
        .filter(|entry| entry.warning.is_some() && !entry.symlink)
        .count();
    for entry in std::mem::take(&mut directory.entries) {
        if !eligible(&entry, origin, hidden) || policy::excluded_by_user(&entry.path, exclusions) {
            continue;
        }
        match admit_entry(origin, entry) {
            Ok(Some(entry)) => directory.entries.push(entry),
            Ok(None) => {} // Nested mounts/aliases need their own explicit root.
            Err(_) => directory.skipped += 1,
        }
    }
    directory
}

fn admit_entry(origin: &Root, mut entry: Entry) -> Result<Option<Entry>, String> {
    let Some(pinned) = origin.admit(&entry.path)? else {
        return Ok(None);
    };
    let identity = filesystem::identity(&pinned.metadata().map_err(|error| error.to_string())?);
    if Some(identity) != entry.identity {
        return Err("Search source changed during inventory".into());
    }
    if entry.regular_file && little_clip_core::text_format::typescript_suffix(&entry.path) {
        // Descriptor-relative enumeration deliberately performs no path-based
        // sniffing. Probe only after policy admission, through a verified pin.
        let file = source(origin, &entry)?;
        let mut bytes = Vec::new();
        (&file)
            .take(little_clip_core::text_format::TYPESCRIPT_PROBE_BYTES as u64)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        verify(origin, &entry, &file)?;
        entry.typescript = little_clip_core::text_format::typescript_bytes(&bytes);
    }
    Ok(Some(entry))
}

fn eligible(entry: &Entry, root: &Root, hidden: bool) -> bool {
    !entry.symlink
        && entry.system.is_none()
        && entry.warning.is_none()
        && !policy::excluded_from_root(&entry.path, &root.path, hidden)
        && entry
            .identity
            .is_some_and(|id| id.object().0 == root.device)
}

fn source(root: &Root, entry: &Entry) -> Result<std::fs::File, String> {
    if !entry.path.starts_with(&root.path) || !entry.regular_file || entry.symlink {
        return Err("Unsupported search source".into());
    }
    let file = root.open_content(&entry.path)?;
    if policy::check_handle(&file)? != entry.path {
        return Err("Search source moved or crosses a directory alias".into());
    }
    if entry.identity
        != Some(filesystem::identity(
            &file.metadata().map_err(|e| e.to_string())?,
        ))
    {
        return Err("Search source changed since enumeration".into());
    }
    Ok(file)
}
fn verify(root: &Root, entry: &Entry, file: &std::fs::File) -> Result<(), String> {
    if policy::check_handle(file)? != entry.path {
        return Err("Search source moved while reading".into());
    }
    if entry.identity
        != Some(filesystem::identity(
            &file.metadata().map_err(|e| e.to_string())?,
        ))
    {
        return Err("Search source changed while reading".into());
    }
    let current = root.open_content(&entry.path)?;
    if entry.identity
        != Some(filesystem::identity(
            &current.metadata().map_err(|e| e.to_string())?,
        ))
    {
        return Err("Search source changed while verifying its current path".into());
    }
    filesystem::check_revision(&entry.path, entry.revision)?;
    root.revalidate()
}

fn extract(
    entry: &Entry,
    file: &mut std::fs::File,
    cursor: usize,
    text_only: bool,
) -> Result<Prepared, String> {
    let held = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
    if little_clip_core::pdf::is_pdf_path(&entry.path) {
        if entry.size_bytes > 512 * 1024 * 1024 {
            return Ok(Prepared {
                coverage: "name-only: PDF exceeds 512 MiB source budget".into(),
                ..Default::default()
            });
        }
        return pdf(&held, cursor, text_only);
    }
    if text_only && !supports_text(entry) {
        return Ok(Prepared {
            coverage:
                "name-only: no supported text extractor for this type; OCR/transcription is not enabled"
                    .into(),
            ..Default::default()
        });
    }
    if entry.is_photo() {
        if entry.size_bytes > 256 * 1024 * 1024 {
            return Ok(Prepared {
                coverage: "name-only: image exceeds 256 MiB source budget".into(),
                ..Default::default()
            });
        }
        return photo(entry, file);
    }
    if little_clip_core::audio::is_audio_path(&entry.path) {
        return audio(&held, cursor, entry.size_bytes);
    }
    if entry.is_video() {
        return video::prepare(&held, cursor, entry.size_bytes);
    }
    text(entry, file, cursor)
}
use crate::source_format::text_kind;
pub use crate::source_format::{NAME_ONLY_UNSUPPORTED, supports_content, supports_text};

fn text(entry: &Entry, file: &mut std::fs::File, cursor: usize) -> Result<Prepared, String> {
    let Some(kind) = text_kind(entry) else {
        return Ok(Prepared {
            coverage: NAME_ONLY_UNSUPPORTED.into(),
            ..Default::default()
        });
    };
    if entry.size_bytes > 64 * 1024 * 1024 {
        return Ok(Prepared {
            coverage: "name-only: document exceeds 64 MiB extraction budget".into(),
            ..Default::default()
        });
    }
    if kind == "rtf" {
        if cursor != 0 {
            return Err("RTF cursor is outside extracted coverage".into());
        }
        let mut bytes = Vec::new();
        file.take(64 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        let extracted =
            little_clip_core::document::extract_rtf_text(&bytes, documents::TEXT_LIMIT)?;
        return Ok(Prepared {
            text: extracted.text,
            modality: "text".into(),
            location: "RTF body text".into(),
            coverage: if extracted.complete {
                "complete"
            } else {
                "partial: RTF text only; skipped content, embedded images or text budget"
            }
            .into(),
            ..Default::default()
        });
    }
    documents::extract(file, kind, cursor)
}

fn pdf(path: &Path, cursor: usize, text_only: bool) -> Result<Prepared, String> {
    let info = little_clip_core::pdf::get_pdf_info(path)?;
    let page = cursor + 1;
    if page > info.page_count.min(512) {
        return Err("PDF page is outside extraction budget".into());
    }
    let text = little_clip_core::pdf::extract_pdf_page_text(path, page)?;
    let sparse = text
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .take(200)
        .count()
        < 200;
    let data = if sparse && !text_only {
        Some(STANDARD.encode(little_clip_core::pdf::render_pdf_page_thumbnail(path, page, 1024)?.0))
    } else {
        None
    };
    Ok(Prepared {
        modality: if data.is_some() { "image" } else { "text" }.into(),
        text,
        data,
        location: format!("page {page}"),
        next: (page < info.page_count.min(512)).then_some(page),
        coverage: if info.page_count > 512 {
            "partial: 512 page limit"
        } else if sparse && text_only {
            "partial: PDF page has insufficient extracted text; OCR is not enabled"
        } else {
            "complete"
        }
        .into(),
        ..Default::default()
    })
}

fn photo(entry: &Entry, file: &mut std::fs::File) -> Result<Prepared, String> {
    use image::ImageDecoder;
    const EDGE: u32 = 1024;
    const MAX_PHOTO_BYTES: u64 = 256 * 1024 * 1024;
    let image = if little_clip_core::raw_image::is_raw_image_path(&entry.path) {
        let cancelled = AtomicBool::new(false);
        little_clip_core::raw_image::decode_embedded_preview(file, EDGE, 1, &cancelled)
            .ok_or("RAW embedded preview unavailable")?
    } else {
        if file.metadata().map_err(|error| error.to_string())?.len() > MAX_PHOTO_BYTES {
            return Err("Photo exceeds the 256 MiB input limit".into());
        }
        let mut bytes = Vec::new();
        file.take(MAX_PHOTO_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_PHOTO_BYTES {
            return Err("Photo exceeds the 256 MiB input limit".into());
        }
        if little_clip_core::item::is_svg_bytes(&bytes) {
            return svg::prepare(&bytes);
        }
        let mime = little_clip_core::item::guess_image_mime(&entry.path);
        let mut reader =
            little_clip_core::item::image_reader(&bytes, Some(&mime)).map_err(|e| e.to_string())?;
        reader.limits(little_clip_core::item::raster_preview_limits());
        let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
        let orientation = decoder
            .orientation()
            .unwrap_or(image::metadata::Orientation::NoTransforms);
        let mut raster = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
        raster.apply_orientation(orientation);
        raster
    };
    let mut encoded = std::io::Cursor::new(Vec::new());
    image
        .thumbnail(EDGE.min(image.width()), EDGE.min(image.height()))
        .write_to(&mut encoded, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(Prepared {
        data: Some(STANDARD.encode(encoded.into_inner())),
        modality: "image".into(),
        location: "image".into(),
        coverage: "complete".into(),
        ..Default::default()
    })
}

fn audio(path: &Path, cursor: usize, bytes: u64) -> Result<Prepared, String> {
    if bytes > 64 * 1024 * 1024 * 1024 {
        return Ok(Prepared {
            coverage: "name-only: audio exceeds 64 GiB source budget".into(),
            ..Default::default()
        });
    }
    let value = media::probe(path, AUDIO_DEMUXERS)?;
    let track = media::audio_track(&value).ok_or("Audio track or duration unavailable")?;
    media::audio_window(path, AUDIO_DEMUXERS, &track, cursor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_budget_leaves_headroom_beyond_existing_mappings() {
        assert!(document_address_limit().unwrap() > 768 << 20);
    }

    #[test]
    fn prepared_reply_budgets_cover_payload_and_repeated_location_metadata() {
        let mut prepared = Prepared {
            text: "x".repeat(8 * 1024 * 1024),
            data: Some("A".repeat(16 * 1024 * 1024)),
            modality: "image".into(),
            location: "x".repeat(2048),
            coverage: "x".repeat(3072),
            ..Default::default()
        };
        assert!(prepared.validate_staging().is_ok());
        prepared.text.push('x');
        assert!(prepared.validate_staging().is_err());
        prepared.text.pop();
        prepared.data.as_mut().unwrap().push('A');
        assert!(prepared.validate_staging().is_err());
        prepared.data.as_mut().unwrap().pop();
        prepared.location.push('x');
        assert!(prepared.validate_staging().is_err());
        prepared.location.pop();
        prepared.coverage.push('x');
        assert!(prepared.validate_staging().is_err());
        prepared.coverage.pop();
        prepared.modality = "unexpected".into();
        assert!(prepared.validate_staging().is_err());
        assert!(Prepared::default().validate_staging().is_ok());
    }

    #[test]
    fn document_batch_validates_all_locations_text_and_cursor_bounds() {
        let mut part = Prepared {
            text: "first".into(),
            modality: "text".into(),
            next: Some(1),
            document_parts: vec![("sheet B".into(), "second".into())],
            ..Default::default()
        };
        assert!(part.validate_staging().is_ok());
        part.next = Some(usize::MAX);
        assert!(part.validate_staging().is_err());
        part.next = Some(1);
        part.document_parts[0].0 = "a".repeat(2049);
        assert!(part.validate_staging().is_err());
        part.document_parts[0].0 = "sheet B".into();
        part.document_parts[0].1 = "a".repeat(documents::TEXT_LIMIT);
        assert!(part.validate_staging().is_err());
    }

    pub fn only_source(folder: &Path) -> (SourceRoot, Entry) {
        let root = SourceRoot::capture(folder).unwrap();
        let mut directory = filesystem::read_directory(folder, &AtomicBool::new(false)).unwrap();
        assert_eq!(directory.entries.len(), 1);
        (root, directory.entries.remove(0))
    }
    fn prepared_source(root: &SourceRoot, entry: &Entry, text_only: bool) -> Prepared {
        match execute(Request::Extract {
            root: root.clone(),
            entry: entry.clone(),
            cursor: 0,
            text_only,
        })
        .unwrap()
        {
            Reply::Prepared(prepared) => prepared,
            _ => panic!("Unexpected extraction reply"),
        }
    }
    #[test]
    fn search_extracts_oriented_rgb_preview_from_a_raw_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("camera.dng");
        std::fs::write(
            &path,
            include_bytes!("../../little-clip-core/tests/fixtures/raw/oriented-preview.dng"),
        )
        .unwrap();
        let (root, entry) = only_source(folder.path());
        let prepared = prepared_source(&root, &entry, false);
        assert_eq!(prepared.modality, "image");
        let bytes = STANDARD.decode(prepared.data.unwrap()).unwrap();
        let image = image::load_from_memory(&bytes).unwrap().into_rgb8();
        assert_eq!(image.dimensions(), (6, 12));
        assert_eq!(image.get_pixel(0, 0).0, [20, 40, 200]);
    }

    #[test]
    fn oversized_photo_is_rejected_before_reading_decoder_input() {
        use std::io::Seek;

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("oversized.png");
        std::fs::File::create(&path)
            .unwrap()
            .set_len(256 * 1024 * 1024 + 1)
            .unwrap();
        let (_, entry) = only_source(folder.path());
        let mut source = std::fs::File::open(path).unwrap();
        assert!(matches!(photo(&entry, &mut source), Err(error) if error.contains("input limit")));
        assert_eq!(source.stream_position().unwrap(), 0);
    }

    #[test]
    fn full_fingerprint_hashes_verified_bytes_and_skips_large_payloads() {
        use sha2::{Digest, Sha256};
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("note.txt");
        std::fs::write(&path, b"abc").unwrap();
        let (root, entry) = only_source(folder.path());
        let Reply::Fingerprint(Some(digest)) = fingerprint(&root, &entry).unwrap() else {
            panic!()
        };
        assert_eq!(digest.as_slice(), Sha256::digest(b"abc").as_slice());
        std::fs::write(&path, b"xyz").unwrap();
        assert!(fingerprint(&root, &entry).is_err());
        std::fs::File::create(&path)
            .unwrap()
            .set_len(64 * 1024 * 1024 + 1)
            .unwrap();
        let entry = filesystem::read_directory(folder.path(), &AtomicBool::new(false))
            .unwrap()
            .entries
            .remove(0);
        assert!(matches!(
            fingerprint(&root, &entry).unwrap(),
            Reply::Fingerprint(None)
        ));
    }

    #[test]
    #[ignore = "run explicitly inside an isolated user/mount namespace"]
    fn bind_mount_boundaries_block_inventory_extraction_and_absence_checks() {
        use std::os::unix::fs::MetadataExt;
        assert_eq!(
            std::env::var("CLIP_SEARCH_PRIVATE_MOUNT_TEST").as_deref(),
            Ok("1")
        );
        let fixture = PathBuf::from(
            std::env::var_os("CLIP_SEARCH_PRIVATE_MOUNT_FIXTURE")
                .expect("The namespace runner owns and cleans the fixture"),
        );
        assert!(fixture.is_dir());
        assert!(std::fs::read_dir(&fixture).unwrap().next().is_none());
        let enrolled = fixture.join("enrolled");
        let outside = fixture.join("outside");
        let nested = enrolled.join("mounted");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(enrolled.join("local.txt"), "ordinary content").unwrap();
        std::fs::write(outside.join("canary.txt"), "must not enter enclosing root").unwrap();
        let mount = |source: &Path, target: &Path| {
            assert!(
                std::process::Command::new("mount")
                    .arg("--bind")
                    .arg(source)
                    .arg(target)
                    .status()
                    .unwrap()
                    .success()
            );
        };
        mount(&outside, &nested);
        let file_mount = enrolled.join("mounted-file.txt");
        std::fs::write(&file_mount, "original local file").unwrap();
        mount(&outside.join("canary.txt"), &file_mount);
        assert_eq!(
            std::fs::metadata(&enrolled).unwrap().dev(),
            std::fs::metadata(&nested).unwrap().dev(),
            "This must exercise same-filesystem mounts"
        );
        let root = SourceRoot::capture(&enrolled).unwrap();
        let Reply::Directory(Inventory { directory, .. }) = execute(Request::List {
            output: None,
            root: root.clone(),
            path: enrolled.clone(),
            hidden: false,
            exclusions: vec![],
        })
        .unwrap() else {
            panic!()
        };
        assert_eq!(
            directory.skipped, 0,
            "Excluded mounts are not failed enumeration"
        );
        assert_eq!(
            directory
                .entries
                .iter()
                .map(|e| e.name.as_str())
                .collect::<Vec<_>>(),
            vec!["local.txt"]
        );
        let entry = filesystem::read_directory(&nested, &AtomicBool::new(false))
            .unwrap()
            .entries
            .remove(0);
        assert!(
            execute(Request::Extract {
                root: root.clone(),
                entry: entry.clone(),
                cursor: 0,
                text_only: false,
            })
            .is_err()
        );
        assert!(
            execute(Request::Verify {
                root: root.clone(),
                entry: entry.clone()
            })
            .is_err()
        );
        assert!(
            execute(Request::Absent {
                root: root.clone(),
                path: nested.join("missing.txt")
            })
            .is_err()
        );
        assert!(
            execute(Request::Absent {
                root: root.clone(),
                path: enrolled.join("missing.txt")
            })
            .is_ok()
        );
        // An explicitly enrolled nested mount is allowed to index its own content.
        let mounted_file = filesystem::read_directory(&enrolled, &AtomicBool::new(false))
            .unwrap()
            .entries
            .into_iter()
            .find(|entry| entry.path == file_mount)
            .unwrap();
        assert!(
            execute(Request::Extract {
                root: root.clone(),
                entry: mounted_file,
                cursor: 0,
                text_only: false,
            })
            .is_err()
        );
        assert!(
            execute(Request::Absent {
                root: root.clone(),
                path: enrolled.join("../outside/missing.txt")
            })
            .is_err()
        );
        // Watch admission uses the same scoped resolution, before registration.
        let descriptor = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        assert!(descriptor >= 0);
        let watch = unsafe { <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(descriptor) };
        assert!(matches!(
            attach_watch(&root, &nested, watch.as_raw_fd()).unwrap(),
            WatchRegistration::Unavailable(_)
        ));
        assert!(matches!(
            attach_watch(&root, &enrolled, watch.as_raw_fd()).unwrap(),
            WatchRegistration::Ready(_)
        ));
        let chosen = SourceRoot::capture(&nested).unwrap();
        // Same backing inode through two independently mounted source views
        // must not overwrite one another's file record or source context.
        let cache = fixture.join("scope-cache");
        let mut store = super::super::store::Store::open(&cache).unwrap();
        let mut files = Vec::new();
        for origin in [&outside, &nested] {
            let source = SourceRoot::capture(origin).unwrap();
            let root_id = store.enroll_source(&source).unwrap();
            let generation = store.begin_scan(root_id).unwrap();
            let entry = filesystem::read_directory(origin, &AtomicBool::new(false))
                .unwrap()
                .entries
                .into_iter()
                .find(|entry| entry.name == "canary.txt")
                .unwrap();
            let (file, changed) = store
                .observe(
                    root_id,
                    generation,
                    &entry,
                    &std::fs::metadata(&entry.path).unwrap(),
                    "model",
                )
                .unwrap();
            assert!(changed);
            files.push((file, entry.identity.unwrap().object()));
        }
        assert_eq!(files[0].1, files[1].1);
        assert_ne!(files[0].0, files[1].0);
        let Reply::Prepared(prepared) = execute(Request::Extract {
            root: chosen,
            entry,
            cursor: 0,
            text_only: false,
        })
        .unwrap() else {
            panic!()
        };
        assert_eq!(prepared.text, "must not enter enclosing root");
        // Cross out and back into this filesystem: final device IDs are insufficient.
        let returned = nested.join("returned");
        std::fs::create_dir(&returned).unwrap();
        mount(&enrolled, &returned);
        assert!(
            execute(Request::List {
                output: None,
                root: root.clone(),
                path: returned.clone(),
                hidden: false,
                exclusions: vec![]
            })
            .is_err()
        );
        assert!(
            execute(Request::Absent {
                root,
                path: returned.join("missing.txt")
            })
            .is_err()
        );
        // A held root must reject a replacement bind mount of its very same inode.
        let held = Root::open(&enrolled).unwrap();
        let original = SourceRoot::capture(&enrolled).unwrap();
        mount(&enrolled, &enrolled);
        let now = Root::open(&enrolled).unwrap();
        assert_eq!((held.device, held.inode), (now.device, now.inode));
        assert_ne!(held.mount, now.mount);
        assert!(held.revalidate().is_err());
        assert!(
            original.validate().is_err(),
            "A new request must retain the captured mount too"
        );
        // The parent runner cleans its fixture after this namespace exits, so
        // recursive cleanup never encounters the deliberate private bind loop.
    }

    #[test]
    fn rtf_uses_passive_text_in_both_search_modes_with_coverage_and_source_guards() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("record.RTF");
        for (bytes, complete) in [
            (
                br"{\rtf1\ansi Stored date: \b 2019-06-30\b0.}".as_slice(),
                true,
            ),
            (
                br"{\rtf1\ansi Stored date: 2019-06-30.{\header Hidden header}}",
                false,
            ),
        ] {
            std::fs::write(&path, bytes).unwrap();
            let (root, entry) = only_source(folder.path());
            assert!(supports_text(&entry));
            for text_only in [false, true] {
                let prepared = prepared_source(&root, &entry, text_only);
                assert!(prepared.text.contains("Stored date: 2019-06-30."));
                assert!(!prepared.text.contains("Hidden"));
                assert_eq!(prepared.coverage == "complete", complete);
                assert_eq!(prepared.location, "RTF body text");
                assert_eq!(prepared.modality, "text");
                assert!(prepared.next.is_none() && prepared.data.is_none());
            }
            assert!(
                execute(Request::Extract {
                    root: root.clone(),
                    entry: entry.clone(),
                    cursor: 1,
                    text_only: true,
                })
                .is_err()
            );
            let replacement = folder.path().join("replacement");
            std::fs::write(&replacement, bytes).unwrap();
            std::fs::rename(replacement, &path).unwrap();
            assert!(
                execute(Request::Extract {
                    root,
                    entry,
                    cursor: 0,
                    text_only: true,
                })
                .is_err()
            );
        }
        std::fs::File::create(&path)
            .unwrap()
            .set_len(64 * 1024 * 1024 + 1)
            .unwrap();
        let (root, entry) = only_source(folder.path());
        assert!(
            prepared_source(&root, &entry, true)
                .coverage
                .contains("64 MiB")
        );
    }

    #[test]
    fn pinned_inventory_disambiguates_typescript_before_filters_and_extraction() {
        use crate::query::Query;
        let folder = tempfile::tempdir().unwrap();
        let code = "export const sentinel = \"violet lighthouse\";\n";
        for extension in ["ts", "mts", "cts", "TS"] {
            std::fs::write(folder.path().join(format!("module.{extension}")), code).unwrap();
            std::fs::write(
                folder.path().join(format!("recording.{extension}")),
                [0x47, 0, 0, 0xff],
            )
            .unwrap();
        }
        let root = SourceRoot::capture(folder.path()).unwrap();
        let directory = list(&root, folder.path(), false, &[]).unwrap();
        assert_eq!(directory.skipped, 0);
        assert_eq!(directory.entries.len(), 8);
        for entry in directory.entries {
            let script = entry.name.starts_with("module.");
            assert_eq!(entry.typescript, script, "{}", entry.name);
            assert_eq!(supports_text(&entry), script, "{}", entry.name);
            assert_eq!(
                Query::parse(":document").unwrap().metadata_matches(&entry),
                script
            );
            if script {
                assert!(!Query::parse(":video").unwrap().metadata_matches(&entry));
            }
            for text_only in [true, false] {
                if !script && !text_only {
                    continue;
                }
                let prepared = prepared_source(&root, &entry, text_only);
                if script {
                    assert_eq!(prepared.text, code);
                    assert_eq!(prepared.coverage, "complete");
                } else {
                    assert!(prepared.text.is_empty() && prepared.data.is_none());
                }
            }
        }
    }

    #[test]
    fn subtype_probe_runs_only_after_admission_and_rejects_changed_revisions() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("module.ts"), "export const value = 1;").unwrap();
        let (root, mut entry) = only_source(folder.path());
        let origin = root.validate().unwrap();
        entry.typescript = false;
        entry.revision = entry.revision.wrapping_add(1);
        assert!(admit_entry(&origin, entry.clone()).is_err());
        let mut directory =
            filesystem::read_directory(folder.path(), &AtomicBool::new(false)).unwrap();
        directory.entries = vec![entry.clone()];
        let excluded = admit_inventory(
            &origin,
            directory.clone(),
            true,
            std::slice::from_ref(&entry.path),
        );
        assert!(excluded.entries.is_empty());
        assert_eq!(
            excluded.skipped, 0,
            "excluded files must not enter the failing probe"
        );
        let changed = admit_inventory(&origin, directory, true, &[]);
        assert!(changed.entries.is_empty());
        assert_eq!(changed.skipped, 1);
    }

    #[test]
    fn enumeration_excludes_aliases_secrets_and_generated_subtrees() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("notes.txt"), "hello").unwrap();
        std::fs::write(folder.path().join("private.key"), "secret").unwrap();
        std::fs::create_dir(folder.path().join(".git")).unwrap();
        std::os::unix::fs::symlink("notes.txt", folder.path().join("alias.txt")).unwrap();
        let root = SourceRoot::capture(folder.path()).unwrap();
        let Reply::Directory(Inventory { directory: dir, .. }) = execute(Request::List {
            output: None,
            path: root.path.clone(),
            root,
            hidden: true,
            exclusions: Vec::new(),
        })
        .unwrap() else {
            panic!()
        };
        assert_eq!(dir.entries.len(), 1);
        assert_eq!(dir.entries[0].name, "notes.txt");
    }
    #[test]
    fn inventory_exclusions_skip_exact_files_and_subtrees_without_hiding_siblings() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["kept.txt", "ignored.txt"] {
            std::fs::write(folder.path().join(name), "content").unwrap();
        }
        for name in ["private", "private-ish"] {
            std::fs::create_dir(folder.path().join(name)).unwrap();
        }
        let root = SourceRoot::capture(folder.path()).unwrap();
        let request = Request::List {
            output: None,
            root: root.clone(),
            path: root.path.clone(),
            hidden: true,
            exclusions: vec![
                folder.path().join("ignored.txt"),
                folder.path().join("private"),
            ],
        };
        let request = serde_json::from_slice(&serde_json::to_vec(&request).unwrap()).unwrap();
        let Reply::Directory(Inventory { directory, .. }) = execute(request).unwrap() else {
            panic!()
        };
        assert_eq!(
            directory
                .entries
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            ["private-ish", "kept.txt"]
        );
        assert!(
            execute(Request::List {
                output: None,
                root: root.clone(),
                path: root.path.clone(),
                hidden: true,
                exclusions: vec![root.path.clone()],
            })
            .is_err()
        );
        assert_eq!(
            std::fs::read(folder.path().join("ignored.txt")).unwrap(),
            b"content"
        );
    }

    #[test]
    fn headers_preserve_valid_prefix_and_reject_replaced_or_aliased_sources() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("post.md");
        let mut original = b"---\ndate: 2021-11-18\n---\n".to_vec();
        original.extend_from_slice(&[0xff; 9000]);
        std::fs::write(&path, &original).unwrap();
        let (root, entry) = only_source(folder.path());
        let request = Request::Header { root, entry };
        let Reply::Header(header) = execute(request.clone()).unwrap() else {
            panic!()
        };
        assert_eq!(header, "---\ndate: 2021-11-18\n---\n");
        assert_eq!(std::fs::read(&path).unwrap(), original);
        std::fs::write(&path, "---\ndate: 2025-01-01\n---\n").unwrap();
        assert!(execute(request.clone()).is_err());
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("/proc/version", &path).unwrap();
        assert!(execute(request).is_err());
    }

    #[test]
    fn text_segments_preserve_utf8_and_reject_replaced_sources() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("notes.txt");
        let text = "é🦇 hello ".repeat(250);
        std::fs::write(&path, &text).unwrap();
        let (root, entry) = only_source(folder.path());
        let mut result = String::new();
        let mut cursor = 0;
        loop {
            let Reply::Prepared(part) = execute(Request::Extract {
                root: root.clone(),
                entry: entry.clone(),
                cursor,
                text_only: false,
            })
            .unwrap() else {
                panic!()
            };
            result.push_str(&part.text);
            match part.next {
                Some(next) => cursor = next,
                None => break,
            }
        }
        assert_eq!(result, text);
        std::fs::write(&path, "replacement").unwrap();
        assert!(execute(Request::Verify { root, entry }).is_err());
    }
    #[test]
    fn moved_parent_alias_cannot_reauthorize_an_unchanged_file() {
        let base = tempfile::tempdir().unwrap();
        let root_path = base.path().join("enrolled");
        let parent = root_path.join("documents");
        std::fs::create_dir_all(&parent).unwrap();
        let path = parent.join("notes.txt");
        std::fs::write(&path, "original content").unwrap();
        let root = SourceRoot::capture(&root_path).unwrap();
        let entry = filesystem::read_directory(&parent, &AtomicBool::new(false))
            .unwrap()
            .entries
            .remove(0);
        let moved = base.path().join("outside");
        std::fs::rename(&parent, &moved).unwrap();
        std::os::unix::fs::symlink(&moved, &parent).unwrap();
        assert_eq!(
            entry.identity,
            Some(filesystem::identity(&std::fs::metadata(&path).unwrap()))
        );
        assert!(
            execute(Request::Verify {
                root: root.clone(),
                entry: entry.clone()
            })
            .is_err()
        );
        assert!(
            execute(Request::Extract {
                root,
                entry,
                cursor: 0,
                text_only: false,
            })
            .is_err()
        );
    }

    #[test]
    fn directory_navigation_accepts_content_changes_but_rejects_replacement() {
        let base = tempfile::tempdir().unwrap();
        let path = base.path().join("documents");
        std::fs::create_dir(&path).unwrap();
        let root = SourceRoot::capture(base.path()).unwrap();
        let entry = filesystem::read_directory(base.path(), &AtomicBool::new(false))
            .unwrap()
            .entries
            .remove(0);
        std::fs::write(path.join("new.txt"), "new content").unwrap();
        assert!(matches!(
            execute(Request::Verify {
                root: root.clone(),
                entry: entry.clone()
            }),
            Ok(Reply::Verified)
        ));
        std::fs::rename(&path, base.path().join("old")).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(execute(Request::Verify { root, entry }).is_err());
    }

    #[test]
    fn unsupported_large_files_and_budget_limits_remain_explicit_name_only_results() {
        let folder = tempfile::tempdir().unwrap();
        for (name, size) in [
            ("large.stl", 600u64 * 1024 * 1024),
            ("large.pdf", 513 * 1024 * 1024),
            ("large.txt", 65 * 1024 * 1024),
            ("large.png", 257 * 1024 * 1024),
            ("large.wav", 65 * 1024 * 1024 * 1024),
        ] {
            std::fs::File::create(folder.path().join(name))
                .unwrap()
                .set_len(size)
                .unwrap();
        }
        let root = SourceRoot::capture(folder.path()).unwrap();
        let directory = filesystem::read_directory(folder.path(), &AtomicBool::new(false)).unwrap();
        for entry in directory.entries {
            let prepared = prepared_source(&root, &entry, false);
            assert!(prepared.coverage.starts_with("name-only:"));
            assert!(prepared.text.is_empty() && prepared.data.is_none() && prepared.next.is_none());
        }
    }
    #[test]
    fn ordinary_source_code_uses_the_shared_text_classification_without_execution() {
        let folder = tempfile::tempdir().unwrap();
        let source = "pub fn violet_lighthouse() { println!(\"hello\"); }\n";
        std::fs::write(folder.path().join("example.rs"), source).unwrap();
        let root = SourceRoot::capture(folder.path()).unwrap();
        let directory = filesystem::read_directory(folder.path(), &AtomicBool::new(false)).unwrap();
        let Reply::Prepared(prepared) = execute(Request::Extract {
            root,
            entry: directory.entries[0].clone(),
            cursor: 0,
            text_only: false,
        })
        .unwrap() else {
            panic!()
        };
        assert_eq!(prepared.text, source);
        assert_eq!(prepared.coverage, "complete");
    }
    #[test]
    fn content_admission_shares_text_media_and_typescript_classification() {
        let folder = tempfile::tempdir().unwrap();
        for name in [
            "archive.zip",
            "program.exe",
            "scene.stl",
            "score.mid",
            "unknown.data",
            "notes.txt",
            "source.rs",
            "document.rtf",
            "document.pdf",
            "image.png",
            "audio.wav",
            "video.mp4",
        ] {
            std::fs::write(folder.path().join(name), b"owned fixture").unwrap();
        }
        let directory = filesystem::read_directory(folder.path(), &AtomicBool::new(false)).unwrap();
        for entry in directory.entries {
            let expected = !matches!(
                entry.name.as_str(),
                "archive.zip" | "program.exe" | "scene.stl" | "score.mid" | "unknown.data"
            );
            assert_eq!(supports_content(&entry), expected, "{}", entry.name);
            assert_eq!(
                super::super::answer::supports(&entry),
                expected && !entry.is_playable_media(),
                "{}",
                entry.name
            );
        }
        let mut entry = filesystem::read_directory(folder.path(), &AtomicBool::new(false))
            .unwrap()
            .entries
            .remove(0);
        entry.path = folder.path().join("module.ts");
        entry.typescript = true;
        assert!(supports_text(&entry) && supports_content(&entry));
        entry.typescript = false;
        assert!(
            !supports_text(&entry) && supports_content(&entry),
            "transport streams retain the video route"
        );
    }

    #[test]
    fn text_only_requests_skip_invalid_media_without_invoking_decoders() {
        for name in [
            "invalid.png",
            "invalid.mp3",
            "invalid.mp4",
            "unsupported.mid",
        ] {
            let folder = tempfile::tempdir().unwrap();
            std::fs::write(folder.path().join(name), b"not valid media").unwrap();
            let (root, entry) = only_source(folder.path());
            assert!(!supports_text(&entry), "{}", entry.name);
            let Reply::Prepared(prepared) = execute(Request::Extract {
                root,
                entry,
                cursor: 0,
                text_only: true,
            })
            .unwrap() else {
                panic!()
            };
            assert!(prepared.data.is_none() && prepared.text.is_empty() && prepared.next.is_none());
            assert!(prepared.coverage.starts_with("name-only:"));
        }
    }

    #[test]
    fn text_only_preserves_document_text_and_legacy_requests_keep_full_extraction() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("notes.txt");
        std::fs::write(&path, "A literal invoice number in ordinary text.").unwrap();
        let (root, entry) = only_source(folder.path());
        let legacy: Request = serde_json::from_value(serde_json::json!({
            "Extract": { "root": root, "entry": entry, "cursor": 0 }
        }))
        .unwrap();
        assert!(matches!(
            legacy,
            Request::Extract {
                text_only: false,
                ..
            }
        ));
        for text_only in [false, true] {
            let prepared = prepared_source(&root, &entry, text_only);
            assert_eq!(prepared.text, "A literal invoice number in ordinary text.");
            assert!(prepared.data.is_none());
            assert_eq!(prepared.coverage, "complete");
        }
        // The text-only flag must not bypass the ordinary source identity gate.
        std::fs::write(folder.path().join("replacement.txt"), "replacement").unwrap();
        std::fs::rename(folder.path().join("replacement.txt"), &path).unwrap();
        assert!(
            execute(Request::Extract {
                root,
                entry,
                cursor: 0,
                text_only: true
            })
            .is_err()
        );
    }

    #[test]
    fn pdf_pages_preserve_lexical_text_and_ignore_layout_whitespace_for_sparse_detection() {
        let folder = tempfile::tempdir().unwrap();
        let generator =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ui_acceptance_fixtures.py");
        let output = CommandRequest::new("python3")
            .die_with_parent()
            .args([
                "-I",
                "-c",
                r#"
import runpy,sys
from pathlib import Path
pages=[b'BT /F1 18 Tf 40 140 Td (Acceptance page '+f'{n:02}'.encode()+b') Tj ET' for n in [1,2]]
pages += [b'BT /F1 1 Tf 5 140 Td ('+b'A'*n+b') Tj 170 0 Td (B) Tj ET' for n in [198,199]]
runpy.run_path(sys.argv[1])['pdf_fixture'](Path(sys.argv[2]),4,'sample.pdf',page_streams=pages)
"#,
            ])
            .arg(generator)
            .arg(folder.path())
            .timeout(Duration::from_secs(30))
            .run()
            .unwrap();
        assert!(output.status.success(), "{}", output.stderr_lossy());
        let (root, entry) = only_source(folder.path());
        let before = std::fs::read(&entry.path).unwrap();
        for cursor in 0..4 {
            let mut text = String::new();
            let sparse = cursor != 3;
            for text_only in [false, true] {
                let Reply::Prepared(prepared) = execute(Request::Extract {
                    root: root.clone(),
                    entry: entry.clone(),
                    cursor,
                    text_only,
                })
                .unwrap() else {
                    panic!()
                };
                if cursor < 2 {
                    assert!(
                        prepared
                            .text
                            .contains(&format!("Acceptance page {:02}", cursor + 1))
                    );
                } else {
                    assert!(
                        prepared.text.trim().chars().count() >= 200,
                        "The extracted layout must reproduce the old decision"
                    );
                    assert_eq!(
                        prepared.text.chars().filter(|c| !c.is_whitespace()).count(),
                        197 + cursor
                    );
                }
                assert_eq!(prepared.next, (cursor < 3).then_some(cursor + 1));
                assert_eq!(prepared.data.is_some(), sparse && !text_only);
                if text_only {
                    assert_eq!(prepared.text, text);
                    assert_eq!(prepared.coverage.contains("OCR is not enabled"), sparse);
                    assert_eq!(prepared.modality, "text");
                } else {
                    text = prepared.text;
                    assert_eq!(prepared.coverage, "complete");
                    assert_eq!(prepared.modality, if sparse { "image" } else { "text" });
                }
            }
        }
        assert_eq!(std::fs::read(&entry.path).unwrap(), before);
    }

    #[test]
    fn guarded_image_and_audio_preparation_produce_bounded_model_inputs() {
        let (folder, _) =
            little_clip_core::audio::test_support::generate_fixture_wav("sample", 0.1);
        image::RgbImage::from_pixel(80, 40, image::Rgb([20, 100, 220]))
            .save(folder.path().join("photo.png"))
            .unwrap();
        let root = SourceRoot::capture(folder.path()).unwrap();
        let directory = filesystem::read_directory(folder.path(), &AtomicBool::new(false)).unwrap();
        for entry in directory.entries {
            let prepared = prepared_source(&root, &entry, false);
            let bytes = STANDARD.decode(prepared.data.unwrap()).unwrap();
            assert!(prepared.next.is_none());
            assert_eq!(prepared.coverage, "complete");
            match prepared.modality.as_str() {
                "image" => {
                    let image = image::load_from_memory(&bytes).unwrap();
                    assert_eq!((image.width(), image.height()), (80, 40));
                }
                "audio" => {
                    assert_eq!(&bytes[..4], b"RIFF");
                    assert_eq!(u16::from_le_bytes(bytes[22..24].try_into().unwrap()), 1);
                    assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), 16000);
                    assert_eq!(u16::from_le_bytes(bytes[34..36].try_into().unwrap()), 16);
                    assert!(bytes.len() > 44 && bytes.len() < 16000);
                }
                kind => panic!("Unexpected modality {kind}"),
            }
        }
    }
    #[test]
    fn disguised_audio_playlist_cannot_open_a_network_resource() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("sample.mp3"), format!("#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:1,\nhttp://{}/audio.ts\n#EXT-X-ENDLIST\n", listener.local_addr().unwrap())).unwrap();
        let root = SourceRoot::capture(folder.path()).unwrap();
        let directory = filesystem::read_directory(folder.path(), &AtomicBool::new(false)).unwrap();
        assert!(
            execute(Request::Extract {
                root,
                entry: directory.entries[0].clone(),
                cursor: 0,
                text_only: false,
            })
            .is_err()
        );
        assert!(
            matches!(listener.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock)
        );
    }
    #[test]
    fn image_hash_does_not_require_enrollment_and_rejects_obsolete_cached_values() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("image.png");
        image::RgbImage::from_pixel(16, 16, image::Rgb([40, 80, 120]))
            .save(&path)
            .unwrap();
        let directory = filesystem::read_directory(folder.path(), &AtomicBool::new(false)).unwrap();
        let entry = directory.entries[0].clone();
        let Reply::ImageHash(hash) = execute(Request::ImageHash {
            entry: entry.clone(),
            cached: None,
        })
        .unwrap() else {
            panic!()
        };
        assert_eq!(
            hash, 0,
            "A solid image has no horizontal luminance transitions"
        );
        std::fs::write(&path, "replacement").unwrap();
        assert!(
            execute(Request::ImageHash {
                entry,
                cached: Some(hash)
            })
            .is_err()
        );
    }
}
