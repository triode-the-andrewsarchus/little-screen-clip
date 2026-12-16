//! All path operations after admission are relative to held directory handles.
//! Drop rolls back only the filenames we created in our private staging folder.
use little_clip_core::{
    file_source::rename_at_noreplace,
    kernel_interface::{PinnedContentDir, classify_handle, pin_content_directory},
};
use rustix::fs::{AtFlags, Mode, OFlags, mkdirat, openat, statat, unlinkat};
use std::{
    fs::File,
    io::{self, BufWriter, Write},
    os::unix::fs::MetadataExt,
    path::Path,
};

pub(super) struct Folder {
    parent: PinnedContentDir,
    stage: File,
    temporary: String,
    files: Vec<String>,
    published: bool,
}

fn component(s: &str) -> io::Result<()> {
    if s.trim().is_empty()
        || s.trim() != s
        || matches!(s, "." | "..")
        || s.len() > 240
        || s.contains(['/', '\\'])
        || s.chars().any(char::is_control)
        || s.contains(['\u{fffe}', '\u{ffff}'])
    {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Choose a single nonempty folder name without path separators or control characters",
        ))
    } else {
        Ok(())
    }
}

impl Folder {
    pub(super) fn begin(path: &Path, name: &str) -> io::Result<Self> {
        component(name)?;
        let parent = pin_content_directory(path)?;
        match statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(_) => return Err(occupied()),
            Err(rustix::io::Errno::NOENT) => {}
            Err(e) => return Err(e.into()),
        }
        let temporary = format!(".clip-pack-{}", uuid::Uuid::new_v4());
        mkdirat(&parent, temporary.as_str(), Mode::RWXU)?;
        let stage = match openat(
            &parent,
            temporary.as_str(),
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        ) {
            Ok(fd) => File::from(fd),
            Err(e) => {
                let _ = unlinkat(&parent, temporary.as_str(), AtFlags::REMOVEDIR);
                return Err(e.into());
            }
        };
        let pack = Self {
            parent,
            stage,
            temporary,
            files: Vec::new(),
            published: false,
        };
        if classify_handle(&pack.stage)?.protected() {
            return Err(io::Error::other("Invalid staging directory"));
        }
        Ok(pack)
    }
    pub(super) fn file(
        &mut self,
        name: &str,
        encode: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
    ) -> io::Result<()> {
        component(name)?;
        let fd = openat(
            &self.stage,
            name,
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC | OFlags::NOFOLLOW,
            Mode::RUSR | Mode::WUSR,
        )?;
        self.files.push(name.to_owned());
        let mut out = BufWriter::with_capacity(128 * 1024, File::from(fd));
        encode(&mut out)?;
        out.flush()?;
        out.get_ref().sync_all()
    }
    fn same_folder(&self) -> io::Result<bool> {
        let actual = statat(
            &self.parent,
            self.temporary.as_str(),
            AtFlags::SYMLINK_NOFOLLOW,
        )?;
        let expected = self.stage.metadata()?;
        Ok(actual.st_dev == expected.dev() && actual.st_ino == expected.ino())
    }
    pub(super) fn publish(mut self, name: &str) -> io::Result<()> {
        component(name)?;
        self.stage.sync_all()?;
        if !self.same_folder()? {
            return Err(io::Error::other("Staging folder changed during export"));
        }
        rename_at_noreplace(
            &self.parent,
            self.temporary.as_ref(),
            &self.parent,
            name.as_ref(),
        )
        .map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                occupied()
            } else {
                e
            }
        })?;
        self.published = true;
        Ok(())
    }
}
fn occupied() -> io::Error {
    io::Error::new(
        io::ErrorKind::AlreadyExists,
        "That export name already exists. Choose an unused name.",
    )
}
impl Drop for Folder {
    fn drop(&mut self) {
        if self.published {
            return;
        }
        for file in &self.files {
            let _ = unlinkat(&self.stage, file.as_str(), AtFlags::empty());
        }
        if self.same_folder().unwrap_or(false) {
            let _ = unlinkat(&self.parent, self.temporary.as_str(), AtFlags::REMOVEDIR);
        }
    }
}
