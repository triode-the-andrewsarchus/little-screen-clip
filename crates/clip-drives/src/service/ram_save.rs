//! RAM exports share retained worker ownership without changing the media baseline.
use super::*;
mod receipts;
pub(super) use receipts::recover as recover_operation;

#[derive(Clone)]
pub(super) struct Save {
    pub session: RamSession,
    pub source: Arc<Root>,
    pub target: Arc<Root>,
}

impl Save {
    fn validate_roots(db: &Store, source: &Root, target: &Root) -> Result<()> {
        source.validate()?;
        target.validate()?;
        policy::validate_ram_backing_storage(db, target)?;
        policy::validate_view_target(db, target)?;
        if source.overlap(target) {
            return Err("Choose a save destination outside this RAM session".into());
        }
        Ok(())
    }
    pub fn run(
        &self,
        db: &Store,
        operation: Option<&str>,
        cancel: &AtomicBool,
        progress: &mut impl FnMut(u64, u64),
    ) -> Result<String> {
        let operation = operation.ok_or("RAM export requires an accepted operation")?;
        self.copy(db, operation, cancel, progress).map_err(|error| {
            format!(
                "RAM save incomplete in {}: {error}. Completed files are retained",
                little_clip_core::path_address::display_path(&self.target.path)
            )
            .into()
        })
    }
    fn copy(
        &self,
        db: &Store,
        operation: &str,
        cancel: &AtomicBool,
        progress: &mut impl FnMut(u64, u64),
    ) -> Result<String> {
        cancelled(cancel)?;
        Self::validate_roots(db, &self.source, &self.target)?;
        let journal = receipts::Journal::begin(db, operation, self)?;
        let id = format!("save:{}", self.session.id);
        let root_metadata = scan::observe(&self.source, Path::new(""), false, u64::MAX, cancel)?
            .ok_or("RAM root disappeared")?;
        let coverage = scan::scan(
            db,
            &self.source,
            &id,
            &scan::Limits {
                hash_bytes: self
                    .session
                    .backing
                    .as_ref()
                    .map_or(u64::MAX, |b| b.capacity),
                ..Default::default()
            },
            cancel,
            &mut *progress,
        )?;
        journal.inventory(&coverage)?;
        if !coverage.complete {
            return Err(format!("RAM inventory incomplete: {}", coverage.message).into());
        }
        self.install_entries(db, &id, &journal, cancel, progress)?;
        backup::finish_directories(db, &id, &self.target, cancel)?;
        backup::apply_directory_metadata(&self.target, &root_metadata)?;
        self.target.flush()?;
        db.clear_scan(&id)?;
        journal.complete()
    }

    fn install_entries(
        &self,
        db: &Store,
        scan: &str,
        journal: &receipts::Journal<'_>,
        cancel: &AtomicBool,
        progress: &mut impl FnMut(u64, u64),
    ) -> Result<()> {
        let mut count = 0;
        let mut bytes = 0;
        for entry in scan::Cursor::new(db, scan) {
            cancelled(cancel)?;
            let entry = entry?;
            let written = sync::install(
                &self.source,
                &self.target,
                &entry,
                &entry.path,
                None,
                cancel,
                Default::default(),
            )?;
            journal.confirm(&entry, written)?;
            bytes += written;
            count += 1;
            progress(count, bytes);
        }
        Ok(())
    }
}
impl Save {
    pub(super) fn prepare(
        db: &Store,
        session: RamSession,
        destination: &Path,
        claim: &crate::root::Scope,
        cancel: &AtomicBool,
    ) -> Result<Arc<Self>> {
        if Root::planned_scope(destination)? != *claim {
            return Err("RAM save destination changed since scheduling admission; retry".into());
        }
        cancelled(cancel)?;
        let source = Arc::new(Root::open(&session.path)?);
        let base = Root::create(destination)?;
        Self::validate_roots(db, &source, &base)?;
        let name = format!("ram-copy-{}", uuid::Uuid::new_v4());
        base.ensure_directory(Path::new(&name))?;
        let target = Arc::new(base.subtree(Path::new(&name))?);
        let pin = target.directory(Path::new(""), false)?;
        File::open(crate::root::anchor(&pin))?
            .set_permissions(fs::Permissions::from_mode(0o700))?;
        Ok(Arc::new(Save {
            session,
            source,
            target,
        }))
    }
}
impl Owner {
    pub(super) fn saved_ram_failure(&self, save: &Save, result: &Result<String>) -> Result<()> {
        if let Err(error) = result
            && let Some(mut session) = self.db.get::<RamSession>("ram", &save.session.id)?
        {
            session.save_status = Some(error.to_string());
            self.db.put("ram", &session.id, &session)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
