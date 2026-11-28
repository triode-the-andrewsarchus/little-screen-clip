//! An unpublished output owns its stream, optional receipt and test interleaving.
use super::*;
use little_clip_core::file_source::{CopyStats, copy_checked};

/// Checks the actual installed payload while the backup tree is still private.
pub(super) fn verify_backup(
    root: &Root,
    target: &Path,
    file: &File,
    expected: &str,
    cancel: &AtomicBool,
) -> Result<()> {
    let metadata = file.metadata()?;
    let source = FileSource::capture_file(file)?;
    if !root.same_file(target, metadata.dev(), metadata.ino())?
        || source.sha256(file, cancel, std::time::Duration::MAX)? != expected
        || !root.same_file(target, metadata.dev(), metadata.ino())?
    {
        return Err("Installed backup file failed content or identity verification".into());
    }
    Ok(())
}

pub(super) struct Temporary<'a> {
    // Drop the open file before unlinking its name. FUSE can need extra
    // space to hide an unlinked file while a writer still holds it open.
    pub file: File,
    path: tempfile::TempPath,
    journal: Option<&'a mut dyn CopyStage>,
    #[cfg(any(test, feature = "test-support"))]
    gate: Box<dyn FnMut(u64)>,
}
impl<'a> Temporary<'a> {
    pub fn new(
        _root: &Root,
        _target: &Path,
        parent: &File,
        mut journal: Option<&'a mut dyn CopyStage>,
    ) -> Result<Self> {
        let file = match journal.as_deref_mut() {
            Some(stage) => stage.create(parent)?,
            None => tempfile::NamedTempFile::new_in(anchor(parent))?,
        };
        let (file, path) = file.into_parts();
        #[cfg(any(test, feature = "test-support"))]
        let gate = Box::new(copy_gate::progress(_root, _target, &file)?);
        Ok(Self {
            file,
            path,
            journal,
            #[cfg(any(test, feature = "test-support"))]
            gate,
        })
    }
    pub fn stream(
        &mut self,
        input: &mut File,
        cancel: &AtomicBool,
        clone_from: Option<&File>,
        source_hash: Option<&str>,
    ) -> Result<CopyStats> {
        if let Some(old) = clone_from {
            rustix::fs::ioctl_ficlone(&self.file, old).map_err(|error| {
                format!(
                    "Could not share existing Btrfs file data: {error}. Previous backup retained."
                )
            })?;
        }
        let proof = self
            .journal
            .is_some()
            .then(|| self.file.try_clone())
            .transpose()?;
        let stats = copy_checked(
            input,
            &mut self.file,
            cancel,
            clone_from.is_some(),
            source_hash,
            |bytes| {
                if let Some((stage, file)) = self.journal.as_deref_mut().zip(proof.as_ref()) {
                    stage
                        .progress(file, bytes)
                        .map_err(|error| error.to_string())?;
                }
                #[cfg(any(test, feature = "test-support"))]
                (self.gate)(bytes);
                Ok(())
            },
        )?;
        Ok(stats)
    }

    pub fn prepare_install(&mut self) -> Result<()> {
        self.file.sync_all()?;
        if let Some(journal) = &mut self.journal {
            journal.prepare_install()?;
        }
        Ok(())
    }

    pub fn install(self, destination: &Path, replace: bool) -> Result<File> {
        let temporary = tempfile::NamedTempFile::from_parts(self.file, self.path);
        let installed = if replace {
            temporary.persist(destination)
        } else {
            temporary.persist_noclobber(destination)
        }
        .map_err(|error| {
            drop(error.file.into_temp_path());
            error.error
        })?;
        // FAT can update the file's directory entry during rename. Flush the
        // installed inode before its parent is flushed and a receipt is issued.
        installed.sync_all()?;
        Ok(installed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn required_reflink_failure_stops_before_writing_payload() {
        let temp = tempfile::tempdir().unwrap();
        let root = Root::open(temp.path()).unwrap();
        let parent = root.directory(Path::new(""), false).unwrap();
        let mut staged = Temporary::new(&root, Path::new("file"), &parent, None).unwrap();
        let prior = temp.path().join("prior");
        fs::write(&prior, b"old data").unwrap();
        let write_only = fs::OpenOptions::new().write(true).open(&prior).unwrap();
        let mut source = File::open(&prior).unwrap();
        let error = staged
            .stream(
                &mut source,
                &AtomicBool::new(false),
                Some(&write_only),
                None,
            )
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Could not share existing Btrfs file data")
        );
        assert_eq!(staged.file.metadata().unwrap().len(), 0);
        assert_eq!(fs::read(prior).unwrap(), b"old data");
    }
}
