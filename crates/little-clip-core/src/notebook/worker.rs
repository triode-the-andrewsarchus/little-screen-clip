//! Disposable notebook readers sharing the ordinary-file and command boundaries.
use super::{Info, PageSize, RetainedPage};
use crate::{
    CommandRequest,
    file_source::{FileSource, ReadCheck},
    preview_cache::Cache,
};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

mod strip;
pub use strip::thumbnails;

const FLAG: &str = "--internal-notebook-worker";
const MAX_OUTPUT: usize = 64 * 1024 * 1024;

/// Inspects an ordinary notebook on a bounded disposable worker.
///
/// # Errors
/// Returns source, cancellation, compatibility or worker-protocol failures.
pub fn inspect(path: &Path, cancel: &AtomicBool) -> Result<Info, String> {
    inspect_candidate(path, cancel)?.ok_or_else(|| "Unrecognized notebook header".into())
}

/// Qualifies a potential notebook and reads its page index in the same worker.
/// An ordinary text note returns `None` so the browser can use its text strip.
///
/// # Errors
/// Returns source, cancellation, parsing or worker-protocol failures.
pub fn inspect_candidate(path: &Path, cancel: &AtomicBool) -> Result<Option<Info>, String> {
    let (file, source) = ReadCheck::default().open(path, None, cancel)?;
    let entry = index(&source, &file, cancel)?;
    source.check_file(&file)?;
    Ok(entry.as_ref().as_ref().map(|book| book.info.clone()))
}

#[derive(serde::Deserialize, serde::Serialize)]
struct Index {
    #[serde(flatten)]
    info: Info,
    // A helper from an earlier build cannot attest to page dependencies.
    #[serde(default)]
    strip: Option<strip::Kind>,
}

impl Index {
    fn checked_cost(&self) -> Result<usize, String> {
        let info = &self.info;
        let valid =
            |p: &PageSize| (1..=65536).contains(&p.width) && (1..=65536).contains(&p.height);
        if !(1..=4096).contains(&info.pages.len()) || !info.pages.iter().all(valid) {
            return Err("Invalid notebook page dimensions or count".into());
        }
        Ok(info.pages.capacity() * size_of::<PageSize>()
            + info.format.capacity()
            + info.warnings.capacity() * size_of::<String>()
            + info.warnings.iter().map(String::capacity).sum::<usize>())
    }
}

fn index(
    source: &FileSource,
    file: &File,
    cancel: &AtomicBool,
) -> Result<Arc<Option<Index>>, String> {
    static INDEX: Cache<(), Option<Index>> = Cache::new(2 << 20);
    INDEX.load(source, (), cancel, || {
        let bytes = invoke(file, "info", 0, 0, cancel)?;
        source.check_file(file)?;
        let Some(book): Option<Index> =
            serde_json::from_slice(&bytes).map_err(|error| error.to_string())?
        else {
            return Ok((None, 0));
        };
        let cost = book.checked_cost()?;
        Ok((Some(book), cost))
    })
}

/// Renders one 1-based notebook page with both dimensions bounded by `edge`.
///
/// # Errors
/// Returns source, cancellation, page, compatibility or worker-protocol failures.
pub fn render_page(
    path: &Path,
    page: usize,
    edge: u32,
    cancel: &AtomicBool,
) -> Result<(Vec<u8>, u32, u32), String> {
    if page == 0 || page > 4096 || !(1..=4096).contains(&edge) {
        return Err("Notebook page or preview size is outside the supported range".into());
    }
    let png = request(path, "page", page, edge, cancel)?;
    let (width, height) = page_dimensions(&png, edge)?;
    Ok((png, width, height))
}

fn page_dimensions(png: &[u8], edge: u32) -> Result<(u32, u32), String> {
    let size = imagesize::blob_size(png).map_err(|error| error.to_string())?;
    if !png.starts_with(b"\x89PNG\r\n\x1a\n")
        || size.width == 0
        || size.height == 0
        || size.width > edge as usize
        || size.height > edge as usize
    {
        return Err("Invalid notebook page worker response".into());
    }
    Ok((size.width as u32, size.height as u32))
}

/// Prepares one notebook page's paths and raster assets for bounded viewport rendering.
///
/// # Errors
/// Returns source, cancellation, unsupported notebook, or scene-budget errors.
pub fn retain_page(path: &Path, page: usize, cancel: &AtomicBool) -> Result<RetainedPage, String> {
    if !(1..=4096).contains(&page) {
        return Err("Notebook page is outside the supported range".into());
    }
    // PDF attachments are sampled once at a bounded size. The notebook's own
    // ink, paper geometry and text stay at authored resolution.
    let svg = request(path, "detail", page, 2048, cancel)?;
    super::check_cancel(cancel)?;
    RetainedPage::new(
        std::str::from_utf8(&svg).map_err(|error| error.to_string())?,
        cancel,
    )
}

pub(super) fn identify(path: &Path, cancel: &AtomicBool) -> Result<bool, String> {
    serde_json::from_slice(&request(path, "identify", 0, 0, cancel)?)
        .map_err(|error| format!("Invalid notebook identification response: {error}"))
}

fn request(
    path: &Path,
    mode: &str,
    page: usize,
    edge: u32,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Notebook preview cancelled".into());
    }
    let (input, source) = ReadCheck::default().open(path, None, cancel)?;
    let bytes = invoke(&input, mode, page, edge, cancel)?;
    source.check_file(&input)?;
    Ok(bytes)
}

fn invoke(
    input: &File,
    mode: &str,
    page: usize,
    edge: u32,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    // A small sibling runs this same CLI without loading the desktop stack.
    // Preserve self-dispatch for standalone binaries and developer builds.
    let program = std::env::current_exe()
        .ok()
        .and_then(|host| crate::process::bundled_worker(&host, "clip-notebook-worker"))
        .unwrap_or_else(|| "/proc/self/exe".into());
    let request = CommandRequest::new(program)
        .preview_worker()
        .arg(FLAG)
        .arg(mode)
        .arg(page.to_string())
        .arg(edge.to_string());
    let (request, descriptor) = request
        .inherit_handle(input)
        .map_err(|error| error.to_string())?;
    let output = request
        .arg(descriptor.to_string())
        .timeout(Duration::from_secs(20))
        .resource_limit(rustix::process::Resource::As, 768 * 1024 * 1024)
        .resource_limit(rustix::process::Resource::Cpu, 15)
        .resource_limit(rustix::process::Resource::Fsize, MAX_OUTPUT as u64)
        .max_output_bytes(
            if matches!(mode, "page" | "detail") || mode.starts_with("strip-") {
                MAX_OUTPUT
            } else {
                256 * 1024
            },
        )
        .own_process_group()
        .die_with_parent()
        .run_cancellable(cancel)
        .map_err(|error| error.to_string())?;
    if cancel.load(Ordering::Acquire) {
        return Err("Notebook preview cancelled".into());
    }
    if !output.status.success() || output.stdout_truncated {
        return Err(format!(
            "Notebook worker failed: {}",
            output.stderr_lossy().chars().take(1024).collect::<String>()
        ));
    }
    Ok(output.stdout)
}

/// Dispatches a notebook helper before application or async-runtime startup.
///
/// Unrelated arguments return false. Helpers accept only inherited ordinary-file
/// descriptors, never filenames or resource URLs; failure exits with status 2.
pub fn run_worker_cli() -> bool {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new(FLAG)) {
        return false;
    }
    let args = args.collect::<Vec<_>>();
    if let Err(error) = run(&args) {
        eprintln!("Notebook preview: {error}");
        std::process::exit(2);
    }
    true
}

fn run(args: &[std::ffi::OsString]) -> Result<(), String> {
    crate::process::restrict_decoder()?;
    let [mode, page, edge, descriptor] = args else {
        return Err("Invalid notebook helper arguments".into());
    };
    let number = |value: &std::ffi::OsString| {
        value
            .to_str()
            .and_then(|value| value.parse::<u32>().ok())
            .ok_or("Invalid notebook helper number")
    };
    let (page, edge, descriptor) = (number(page)?, number(edge)?, number(descriptor)?);
    let descriptor = i32::try_from(descriptor).map_err(|_| "Invalid inherited descriptor")?;
    let mut input = crate::process::duplicate_inherited_handle(descriptor)
        .map_err(|error| error.to_string())?;
    if !input
        .metadata()
        .map_err(|error| error.to_string())?
        .is_file()
        || crate::kernel_interface::classify_handle(&input)
            .map_err(|error| error.to_string())?
            .protected()
    {
        return Err("Notebook input is not ordinary file content".into());
    }
    let output = prepare(&mut input, mode.to_str().unwrap_or(""), page as usize, edge)?;
    std::io::stdout()
        .lock()
        .write_all(&output)
        .map_err(|error| error.to_string())
}

fn prepare(input: &mut File, mode: &str, page: usize, edge: u32) -> Result<Vec<u8>, String> {
    input
        .seek(SeekFrom::Start(0))
        .map_err(|error| error.to_string())?;
    let mut header = Vec::with_capacity(super::HEADER_BYTES);
    Read::by_ref(input)
        .take(super::HEADER_BYTES as u64)
        .read_to_end(&mut header)
        .map_err(|error| error.to_string())?;
    input.rewind().map_err(|error| error.to_string())?;
    let kind = source_kind(input, &header)?;
    match (mode, page, edge, kind) {
        ("identify", 0, 0, kind) => {
            serde_json::to_vec(&kind.is_some()).map_err(|error| error.to_string())
        }
        ("info", 0, 0, kind) => {
            let book = kind.map(|kind| prepare_info(input, kind)).transpose()?;
            serde_json::to_vec(&book).map_err(|error| error.to_string())
        }
        (_, _, _, None) => Err("Unrecognized notebook header".into()),
        ("page", 1..=4096, 1..=4096, Some(kind)) => {
            prepare_page(input, kind, page, edge).map(|result| result.0)
        }
        ("detail", 1..=4096, 1..=4096, Some(kind)) => {
            prepare_detail(input, kind, page, edge).map(String::into_bytes)
        }
        (mode, _, _, Some(SourceKind::Xournal)) if mode.starts_with("paper-") => {
            let count = mode[6..]
                .parse()
                .map_err(|_| "Invalid Xournal page count")?;
            strip::render_paper(input, page, count, edge)
        }
        (mode, _, _, Some(kind)) if mode.starts_with("strip-") => {
            let count = mode[6..]
                .parse()
                .map_err(|_| "Invalid notebook page count")?;
            strip::render(input, kind, page, count, edge)
        }
        _ => Err("Invalid notebook helper operation".into()),
    }
}

#[derive(Clone, Copy)]
enum SourceKind {
    Supernote,
    Xournal,
    Remarkable,
}

fn prepare_detail(
    input: &mut File,
    kind: SourceKind,
    page: usize,
    edge: u32,
) -> Result<String, String> {
    match kind {
        SourceKind::Xournal => prepare_xournal(input, |input, source, cancel| {
            super::xournal::with_page_svg(input, source, page, edge, cancel, Ok)
        }),
        SourceKind::Remarkable => {
            super::remarkable::preview::retain_page(input, page, edge, &AtomicBool::new(false))
        }
        SourceKind::Supernote => {
            super::supernote::retain_page(input, page, &AtomicBool::new(false))
        }
    }
}

fn source_kind(input: &mut File, header: &[u8]) -> Result<Option<SourceKind>, String> {
    if super::supernote::has_signature(header) {
        return Ok(Some(SourceKind::Supernote));
    }
    if super::remarkable::has_signature(header) {
        return Ok(Some(SourceKind::Remarkable));
    }
    if header.starts_with(b"PK\x03\x04") {
        let has_xournal = {
            let archive = zip::ZipArchive::new(&mut *input).map_err(|error| error.to_string())?;
            archive.index_for_name_raw(b"content.xml").is_some()
        };
        input.rewind().map_err(|error| error.to_string())?;
        if !has_xournal {
            return remarkable_package(input);
        }
    } else if header.get(257..262) == Some(b"ustar") {
        return remarkable_package(input);
    }
    if super::xournal::has_container_prefix(header)
        && super::xournal::has_signature(input, &AtomicBool::new(false))?
    {
        Ok(Some(SourceKind::Xournal))
    } else {
        Ok(None)
    }
}

fn remarkable_package(input: &mut File) -> Result<Option<SourceKind>, String> {
    super::remarkable::archive::has_signature(input, &AtomicBool::new(false))
        .map(|recognized| recognized.then_some(SourceKind::Remarkable))
}

fn prepare_info(input: &mut File, kind: SourceKind) -> Result<Index, String> {
    let info = match kind {
        SourceKind::Supernote => {
            let document = super::supernote::inspect(input)?;
            Info {
                format: "Supernote".into(),
                warnings: Vec::new(),
                pages: document
                    .pages
                    .into_iter()
                    .map(|page| PageSize {
                        width: page.width,
                        height: page.height,
                    })
                    .collect(),
            }
        }
        SourceKind::Xournal => {
            let document = super::xournal::inspect(input, &AtomicBool::new(false))?;
            Info {
                format: "Xournal".into(),
                warnings: Vec::new(),
                pages: document
                    .pages
                    .into_iter()
                    .map(|page| PageSize {
                        width: page.width.ceil() as u32,
                        height: page.height.ceil() as u32,
                    })
                    .collect(),
            }
        }
        SourceKind::Remarkable => {
            super::remarkable::preview::inspect(input, &AtomicBool::new(false))?
        }
    };
    Ok(Index {
        info,
        strip: Some(match kind {
            SourceKind::Xournal => strip::Kind::Xournal,
            SourceKind::Remarkable | SourceKind::Supernote => strip::Kind::Inline,
        }),
    })
}

fn prepare_page(
    input: &mut File,
    kind: SourceKind,
    page: usize,
    edge: u32,
) -> Result<(Vec<u8>, u32, u32), String> {
    let cancel = AtomicBool::new(false);
    match kind {
        SourceKind::Supernote => super::supernote::render(input, page, edge, &cancel),
        SourceKind::Remarkable => super::remarkable::preview::render(input, page, edge, &cancel),
        SourceKind::Xournal => prepare_xournal(input, |input, source, cancel| {
            super::xournal::render(input, source, page, edge, cancel)
        }),
    }
}

fn prepare_xournal<T>(
    input: &mut File,
    prepare: impl FnOnce(&mut File, &Path, &AtomicBool) -> Result<T, String>,
) -> Result<T, String> {
    let source = crate::file_source::FileSource::capture_file(input)?;
    let result = prepare(input, source.path(), &AtomicBool::new(false))?;
    source.check_file(input)?;
    Ok(result)
}
