//! Typed FUSE protocol boundary with bounded provider I/O.
use super::*;
use fuser::{
    Config, Errno, FileHandle, Filesystem, FopenFlags, Generation, LockOwner, OpenFlags, ReplyAttr,
    ReplyData, ReplyDirectory, ReplyEmpty, ReplyEntry, ReplyOpen, ReplyXattr, Request,
};
use providers::ProviderResolver;
use std::sync::{Mutex, MutexGuard};
use tokio::sync::{Semaphore, SemaphorePermit};

const MAX_PROVIDER_IO: usize = 3;
const MAX_OPEN_FILES: usize = 128;

struct Server {
    fs: Mutex<CatalogFs>,
    resolver: ProviderResolver,
    provider_io: Semaphore,
}
impl Server {
    fn new(fs: CatalogFs) -> Self {
        Self {
            resolver: fs.provider_resolver(),
            fs: Mutex::new(fs),
            provider_io: Semaphore::new(MAX_PROVIDER_IO),
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, CatalogFs>> {
        self.fs
            .lock()
            .map_err(|_| std::io::Error::from_raw_os_error(libc::EIO).into())
    }

    fn admit_provider_io(&self) -> Result<SemaphorePermit<'_>> {
        self.provider_io
            .try_acquire()
            .map_err(|_| std::io::Error::from_raw_os_error(libc::EAGAIN).into())
    }

    fn open_entry(&self, ino: u64) -> Result<Entry> {
        let fs = self.lock()?;
        require_open_capacity(&fs)?;
        let entry = fs
            .row(ino)?
            .ok_or_else(|| std::io::Error::from_raw_os_error(libc::ENOENT))?;
        if entry.kind != "file" {
            return Err(std::io::Error::from_raw_os_error(libc::EOPNOTSUPP).into());
        }
        Ok(entry)
    }

    fn publish_open(&self, open: OpenFile) -> Result<u64> {
        let mut fs = self.lock()?;
        require_open_capacity(&fs)?;
        let handle = fs
            .next_handle
            .checked_add(1)
            .ok_or_else(|| std::io::Error::from_raw_os_error(libc::EOVERFLOW))?;
        fs.next_handle = handle;
        fs.opened.insert(handle, Arc::new(open));
        Ok(handle)
    }
}

fn require_open_capacity(fs: &CatalogFs) -> Result<()> {
    if fs.opened.len() >= MAX_OPEN_FILES {
        return Err(std::io::Error::from_raw_os_error(libc::EMFILE).into());
    }
    Ok(())
}
pub(super) fn mount(fs: CatalogFs, path: &Path, id: &str) -> Result<()> {
    let session = fuser::spawn_mount(Server::new(fs), path, &config(id))?;
    let result = session
        .guard
        .join()
        .unwrap_or_else(|_| Err(std::io::Error::other("Catalog request thread panicked")));
    let status = match result {
        Ok(()) => 0,
        Err(error) => {
            use std::io::Write;
            let _ = writeln!(
                std::io::stderr().lock(),
                "Catalog request loop failed: {error}"
            );
            1
        }
    };
    // Only the disposable helper calls this entrypoint. Its daemon owns native
    // teardown. Exit before BackgroundSession's remaining mount bookkeeping is
    // dropped: fuser's pathname-based fallback could unmount a replacement.
    // Joining above has already retired every request thread and catalog lease.
    std::process::exit(status)
}
#[cfg(test)]
pub(super) fn spawn(fs: CatalogFs, path: &Path, id: &str) -> Result<fuser::BackgroundSession> {
    Ok(fuser::spawn_mount(Server::new(fs), path, &config(id))?)
}
#[cfg(test)]
pub(super) fn spawn_with_original(
    fs: CatalogFs,
    path: &Path,
    id: &str,
    original: PathBuf,
) -> Result<fuser::BackgroundSession> {
    let mut server = Server::new(fs);
    server.resolver.fixture_original = Some(original);
    Ok(fuser::spawn_mount(server, path, &config(id))?)
}
fn config(id: &str) -> Config {
    let mut config = Config::default();
    config.mount_options = vec![
        fuser::MountOption::RO,
        fuser::MountOption::NoExec,
        fuser::MountOption::NoDev,
        fuser::MountOption::NoSuid,
        fuser::MountOption::Subtype(little_clip_core::catalog_metadata::CATALOG_FS_SUBTYPE.into()),
        fuser::MountOption::FSName(format!("little-clip-catalog:{id}")),
        fuser::MountOption::CUSTOM("max_read=1048576".into()),
    ];
    // Open and read keep their permits until provider work returns. Leave a
    // request thread for metadata even when every provider slot is stalled.
    config.n_threads = Some(MAX_PROVIDER_IO + 1);
    config
}
fn errno(error: crate::Error, fallback: Errno) -> Errno {
    match error {
        crate::Error::Io(error) => error
            .raw_os_error()
            .map(Errno::from_i32)
            .unwrap_or(fallback),
        _ => fallback,
    }
}
fn xattr_reply(value: &[u8], size: u32, reply: ReplyXattr) {
    if size == 0 {
        reply.size(value.len() as u32);
    } else if size < value.len() as u32 {
        reply.error(Errno::ERANGE);
    } else {
        reply.data(value);
    }
}
impl Filesystem for Server {
    fn getxattr(&self, _req: &Request, ino: INodeNo, name: &OsStr, size: u32, reply: ReplyXattr) {
        let result = (|| -> Result<Option<Vec<u8>>> {
            let fs = self.lock()?;
            if name == OsStr::new(little_clip_core::catalog_metadata::CATALOG_ENTRY_XATTR) {
                fs.saved_entry(ino.0)
            } else if name == OsStr::new(little_clip_core::catalog_metadata::CATALOG_DETAILS_XATTR)
            {
                fs.details(ino.0)
            } else if name == OsStr::new(little_clip_core::catalog_metadata::CATALOG_STATUS_XATTR) {
                Ok(fs.coverage(ino.0)?.map(|status| status.token().to_vec()))
            } else {
                Ok(None)
            }
        })();
        match result {
            Ok(Some(value)) => xattr_reply(&value, size, reply),
            Ok(None) => reply.error(Errno::ENODATA),
            Err(error) => reply.error(errno(error, Errno::ENOENT)),
        }
    }
    fn listxattr(&self, _req: &Request, ino: INodeNo, size: u32, reply: ReplyXattr) {
        let result = (|| -> Result<Vec<u8>> {
            let fs = self.lock()?;
            let mut names = Vec::new();
            if fs.coverage(ino.0)?.is_some() {
                names.extend_from_slice(
                    little_clip_core::catalog_metadata::CATALOG_STATUS_XATTR.as_bytes(),
                );
                names.push(0);
            }
            if fs.details(ino.0)?.is_some() {
                names.extend_from_slice(
                    little_clip_core::catalog_metadata::CATALOG_DETAILS_XATTR.as_bytes(),
                );
                names.push(0);
            }
            if ino != INodeNo(1) {
                fs.row(ino.0)?
                    .ok_or_else(|| std::io::Error::from_raw_os_error(libc::ENOENT))?;
                names.extend_from_slice(
                    little_clip_core::catalog_metadata::CATALOG_ENTRY_XATTR.as_bytes(),
                );
                names.push(0);
            }
            Ok(names)
        })();
        match result {
            Ok(names) => xattr_reply(&names, size, reply),
            Err(error) => reply.error(errno(error, Errno::ENOENT)),
        }
    }
    fn lookup(&self, _req: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEntry) {
        let result = (|| -> Result<FileAttr> {
            let fs = self.lock()?;
            let path = fs.parent_path(parent.0)?.join(name);
            if !little_clip_core::drives::valid_relative(&path) {
                return Err("Invalid catalog path".into());
            }
            match fs.lookup_path(&path)? {
                Some((_, entry)) if entry.kind == "unavailable" => {
                    Err(std::io::Error::from_raw_os_error(libc::EIO).into())
                }
                Some((ino, entry)) => fs.attr(ino, Some(&entry)),
                None => Err(
                    std::io::Error::from_raw_os_error(if fs.listing_complete(parent.0)? {
                        libc::ENOENT
                    } else {
                        libc::EIO
                    })
                    .into(),
                ),
            }
        })();
        match result {
            Ok(attr) => reply.entry(&Duration::from_secs(1), &attr, Generation(0)),
            Err(error) => reply.error(errno(error, Errno::EACCES)),
        }
    }
    fn getattr(&self, _req: &Request, ino: INodeNo, _fh: Option<FileHandle>, reply: ReplyAttr) {
        let result = (|| -> Result<FileAttr> {
            let fs = self.lock()?;
            if ino == INodeNo(1) {
                return fs.attr(1, None);
            }
            match fs.row(ino.0)? {
                Some(entry) if entry.kind == "unavailable" => {
                    Err(std::io::Error::from_raw_os_error(libc::EIO).into())
                }
                Some(entry) => fs.attr(ino.0, Some(&entry)),
                None => Err(std::io::Error::from_raw_os_error(libc::ENOENT).into()),
            }
        })();
        match result {
            Ok(attr) => reply.attr(&Duration::from_secs(1), &attr),
            Err(error) => reply.error(errno(error, Errno::ENOENT)),
        }
    }
    fn readlink(&self, _req: &Request, ino: INodeNo, reply: ReplyData) {
        let result = (|| -> Result<PathBuf> {
            let fs = self.lock()?;
            let entry = fs.row(ino.0)?.ok_or("Unknown catalog link")?;
            let link = entry.link.ok_or("Not a symlink")?;
            let mut target = entry.path.parent().unwrap_or(Path::new("")).to_owned();
            for component in link.components() {
                match component {
                    std::path::Component::Normal(name) => target.push(name),
                    std::path::Component::CurDir => (),
                    std::path::Component::ParentDir => {
                        if !target.pop() {
                            return Err("Link escapes catalog".into());
                        }
                    }
                    _ => return Err("Absolute links remain metadata-only".into()),
                }
            }
            if !target.as_os_str().is_empty() && fs.lookup_path(&target)?.is_none() {
                return Err("Link target is not catalogued".into());
            }
            Ok(link)
        })();
        match result {
            Ok(link) => reply.data(link.as_os_str().as_bytes()),
            Err(error) => reply.error(errno(error, Errno::ENODATA)),
        }
    }
    fn opendir(&self, _req: &Request, ino: INodeNo, _flags: OpenFlags, reply: ReplyOpen) {
        let result = self.lock().and_then(|fs| fs.parent_path(ino.0));
        match result {
            Ok(_) => reply.opened(FileHandle(0), FopenFlags::empty()),
            Err(error) => reply.error(errno(error, Errno::EACCES)),
        }
    }
    fn readdir(
        &self,
        _req: &Request,
        ino: INodeNo,
        _fh: FileHandle,
        offset: u64,
        mut reply: ReplyDirectory,
    ) {
        let result = (|| -> Result<()> {
            let fs = self.lock()?;
            let path = fs.parent_path(ino.0)?;
            if offset < 1 && reply.add(ino, 1, FileType::Directory, ".") {
                return Ok(());
            }
            if offset < 2
                && reply.add(
                    INodeNo(fs.directory_inode(path.parent().unwrap_or(Path::new("")))?),
                    2,
                    FileType::Directory,
                    "..",
                )
            {
                return Ok(());
            }
            let offset = i64::try_from(offset)
                .map_err(|_| std::io::Error::from_raw_os_error(libc::EINVAL))?;
            for (id, name, entry) in fs.directory_page(ino.0, offset)? {
                if reply.add(INodeNo(id), id, file_type(&entry.kind), name) {
                    break;
                }
            }
            Ok(())
        })();
        match result {
            Ok(()) => reply.ok(),
            Err(error) => reply.error(errno(error, Errno::EACCES)),
        }
    }
    fn open(&self, _req: &Request, ino: INodeNo, flags: OpenFlags, reply: ReplyOpen) {
        if flags.0 & libc::O_ACCMODE != libc::O_RDONLY {
            reply.error(Errno::EROFS);
            return;
        }
        let result = (|| -> Result<u64> {
            let _permit = self.admit_provider_io()?;
            #[cfg(test)]
            self.lock()?
                .payload_opens
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let entry = self.open_entry(ino.0)?;
            let open = self.resolver.resolve(&entry)?;
            self.publish_open(open)
        })();
        match result {
            Ok(handle) => reply.opened(FileHandle(handle), FopenFlags::FOPEN_DIRECT_IO),
            Err(crate::Error::CatalogEntryStale) => reply.error(Errno::ESTALE),
            Err(crate::Error::CatalogContentsUnavailable) => {
                reply.error(Errno::from_i32(libc::ENOMEDIUM))
            }
            Err(error) => reply.error(errno(error, Errno::EIO)),
        }
    }
    fn read(
        &self,
        _req: &Request,
        _ino: INodeNo,
        fh: FileHandle,
        offset: u64,
        size: u32,
        _flags: OpenFlags,
        _owner: Option<LockOwner>,
        reply: ReplyData,
    ) {
        let result = (|| -> Result<Vec<u8>> {
            if size > 1024 * 1024 {
                return Err(std::io::Error::from_raw_os_error(libc::EINVAL).into());
            }
            let _permit = self.admit_provider_io()?;
            let open = self
                .lock()?
                .opened
                .get(&fh.0)
                .cloned()
                .ok_or("Unknown file handle")?;
            open.root.validate()?;
            open.source.check_file(&open.file)?;
            let mut bytes = vec![0; size as usize];
            let count = open.file.read_at(&mut bytes, offset)?;
            open.source.check_file(&open.file)?;
            bytes.truncate(count);
            Ok(bytes)
        })();
        match result {
            Ok(bytes) => reply.data(&bytes),
            Err(error) => reply.error(errno(error, Errno::ESTALE)),
        }
    }
    fn release(
        &self,
        _req: &Request,
        _ino: INodeNo,
        fh: FileHandle,
        _flags: OpenFlags,
        _owner: Option<LockOwner>,
        _flush: bool,
        reply: ReplyEmpty,
    ) {
        let removed = self.lock().map(|mut fs| fs.opened.remove(&fh.0));
        match removed {
            Ok(_open) => reply.ok(),
            Err(error) => reply.error(errno(error, Errno::EIO)),
        }
    }
}
