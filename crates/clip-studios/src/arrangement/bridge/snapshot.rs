//! Retain the bytes authorized by this user action. A digest of the original
//! path would still allow edits between validation and dlopen (including
//! edits to a bundle's other libraries or resources).
use super::{Deadline, wine};
use little_clip_core::{CommandRequest, file_source::FileSource, kernel_interface as guard};
use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, memfd_create};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Error, Read, Result, Write},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub(super) struct Module {
    pub path: PathBuf,
    pub windows: bool,
    pub format: &'static str,
    pub fingerprint: String,
    pub bytes: u64,
    files: Vec<(PathBuf, File)>,
}

impl Module {
    pub fn capture(path: &Path, deadline: &Deadline<'_>) -> Result<Self> {
        deadline.check()?;
        let extension = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let format = match extension {
            "clap" => "CLAP",
            "so" => "VST2",
            "lv2" => "LV2",
            "vst3" => "VST3",
            _ => {
                return Err(Error::other(
                    "Choose a Linux .clap, .so, .lv2 or .vst3 plug-in",
                ));
            }
        };
        let pinned = guard::pin(path, false)?;
        if format != "VST3" && pinned.metadata()?.is_dir() != (format == "LV2") {
            return Err(Error::other("Expected a CLAP or VST2 file, or LV2 bundle"));
        }
        // JSON needs a UTF-8 mount point. Keep the original filename bytes
        // in the fingerprint and preserve native names inside the bundle.
        let name = path.file_name().expect("Recognized extension");
        let mount = Path::new("/plugin");
        let path = match name.to_str() {
            Some(file) => mount.join(file),
            None => mount.join("module").with_extension(extension),
        };
        let mut snapshot = Snapshot::new(name);
        snapshot.collect(pinned, &path, deadline)?;
        if snapshot.files.is_empty() {
            return Err(Error::other("Empty plug-in bundle"));
        }
        Ok(snapshot.finish(path, format, false))
    }

    pub fn capture_windows(path: &Path, deadline: &Deadline<'_>) -> Result<Self> {
        deadline.check()?;
        let layout = wine::Layout::select(path)?;
        let pinned = guard::pin(path, false)?;
        if pinned.metadata()?.is_dir() {
            return Err(Error::other(
                "Choose the Windows module file directly. For VST3, look in Contents/x86_64-win",
            ));
        }
        let mut snapshot = Snapshot::new(path.file_name().expect("Recognized extension"));
        snapshot.copy_file(pinned, Path::new(layout.payload), deadline)?;
        wine::validate(&snapshot.files[0].1)?;
        let adapter = guard::pin(Path::new(layout.library), false).map_err(|e| {
            Error::other(format!("Missing yabridge adapter {} ({e})", layout.library))
        })?;
        snapshot.copy_file(adapter, Path::new(layout.wrapper), deadline)?;
        Ok(snapshot.finish(layout.entry.into(), layout.format, true))
    }

    pub fn mount(&self, mut request: CommandRequest) -> Result<CommandRequest> {
        for (path, sealed) in &self.files {
            // Each launch needs an independent read position, including
            // simultaneous playback, editing and offline export.
            let reader = guard::open_pinned_content(sealed)?;
            let (next, fd) = request.inherit_handle(&reader)?;
            request = next
                .args(["--perms", "0555", "--ro-bind-data"])
                .arg(fd.to_string())
                .arg(path);
        }
        Ok(request)
    }
}

struct Snapshot {
    remaining: u64,
    entries: usize,
    digest: Sha256,
    files: Vec<(PathBuf, File)>,
}

impl Snapshot {
    fn new(name: &std::ffi::OsStr) -> Self {
        Self {
            remaining: 512 << 20,
            entries: 0,
            digest: Sha256::new()
                .chain_update(name.as_bytes())
                .chain_update([0]),
            files: Vec::new(),
        }
    }

    fn finish(self, path: PathBuf, format: &'static str, windows: bool) -> Module {
        Module {
            path,
            format,
            windows,
            bytes: (512 << 20) - self.remaining,
            fingerprint: format!("{:x}", self.digest.finalize()),
            files: self.files,
        }
    }

    fn collect(&mut self, pinned: File, dest: &Path, deadline: &Deadline<'_>) -> Result<()> {
        deadline.check()?;
        if !pinned.metadata()?.is_dir() {
            return self.copy_file(pinned, dest, deadline);
        }
        if dest.components().count() > 16 {
            return Err(Error::other("Plug-in directory is nested too deeply"));
        }
        let dir = guard::PinnedContentDir::try_from(pinned)?;
        let mut names = Vec::new();
        for entry in std::fs::read_dir(dir.anchor())? {
            self.entries += 1;
            if self.entries > 256 {
                return Err(Error::other(
                    "Too many files in plug-in bundle (maximum 256 entries)",
                ));
            }
            names.push(entry?.file_name());
        }
        names.sort_unstable();
        for name in names {
            let source = guard::pin(&dir.anchor().join(&name), false)?;
            self.collect(source, &dest.join(name), deadline)?;
        }
        Ok(())
    }

    fn copy_file(&mut self, pinned: File, dest: &Path, deadline: &Deadline<'_>) -> Result<()> {
        let mut source = guard::open_pinned_content(&pinned)?;
        let identity = FileSource::capture_file(&source).map_err(Error::other)?;
        let mut length = source.metadata()?.len();
        self.remaining = self
            .remaining
            .checked_sub(length)
            .ok_or_else(|| Error::other("Plug-in exceeds 512 MiB"))?;
        let bytes = dest.as_os_str().as_bytes();
        self.digest.update((bytes.len() as u64).to_le_bytes());
        self.digest.update(bytes);
        self.digest.update(length.to_le_bytes());
        let mut sealed = File::from(memfd_create(
            "clip-module",
            MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
        )?);
        let mut buf = [0; 65536];
        while length > 0 {
            deadline.check()?;
            let n = (length as usize).min(buf.len());
            source.read_exact(&mut buf[..n])?;
            self.digest.update(&buf[..n]);
            sealed.write_all(&buf[..n])?;
            length -= n as u64;
        }
        identity.check_file(&source).map_err(Error::other)?;
        fcntl_add_seals(
            &sealed,
            SealFlags::WRITE | SealFlags::GROW | SealFlags::SHRINK | SealFlags::SEAL,
        )?;
        self.files.push((dest.to_owned(), sealed));
        Ok(())
    }
}
