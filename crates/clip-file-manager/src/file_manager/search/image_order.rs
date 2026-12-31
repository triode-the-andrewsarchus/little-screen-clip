//! Session image ordering, independent from semantic enrollment and inference.
use super::{
    query::{Query, SortField},
    reader::{self, Reply, Request},
};
use crate::file_manager::{
    filesystem::{Directory, Entry},
    preview_job::Task,
    previews::EntryPreviews,
    sorting,
};
use little_clip_core::{BackgroundJobs, JobError, drives::index_excluded};
use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

type Key = (PathBuf, u64);
// A denied path has no usable hash, even if a preview of it is already cached.
type HashResult = Result<Option<u64>, String>;
#[derive(Default)]
pub(in crate::file_manager) struct ImageOrder {
    active: bool,
    suspended: bool,
    reference: Option<Entry>,
    reference_checked: bool,
    reference_check: Option<Instant>,
    invalid: bool,
    values: HashMap<Key, HashResult>,
    pending: Vec<(Entry, Task<HashResult>)>,
    priority: Vec<PathBuf>,
}

impl ImageOrder {
    pub fn begin<'a>(
        &mut self,
        query: &Query,
        mut entries: impl Iterator<Item = &'a Entry>,
        selected: &BTreeSet<PathBuf>,
    ) -> Result<(), String> {
        let reference = if query
            .sort
            .is_some_and(|sort| sort.field == SortField::Similarity)
        {
            if selected.len() != 1 {
                return Err("Similarity sorting needs exactly one selected image".into());
            }
            let entry = entries
                .find(|entry| selected.contains(&entry.path))
                .filter(|entry| entry.is_photo() && !entry.symlink && entry.identity.is_some())
                .ok_or("Select an ordinary image as the similarity reference")?;
            Some(entry.clone())
        } else {
            None
        };
        self.retire();
        self.values.retain(|_, value| matches!(value, Ok(Some(_))));
        self.active = query
            .sort
            .is_some_and(|sort| matches!(sort.field, SortField::Dhash | SortField::Similarity));
        self.reference = reference;
        Ok(())
    }
    pub fn retire(&mut self) {
        self.active = false;
        self.pending.clear();
        self.reference = None;
        self.reference_checked = false;
        self.reference_check = None;
        self.invalid = false;
        self.priority.clear();
        if self.values.len() > 8192 {
            self.values.clear();
        }
    }
    pub fn active(&self) -> bool {
        self.active
    }
    pub fn invalidate_index_policy(&mut self) -> bool {
        for (_, task) in &self.pending {
            // Keep each analysis slot until the worker actually returns.
            task.token.store(true, Ordering::Relaxed);
        }
        self.reference_checked = false;
        self.reference_check = None;
        let reorder = self.active && !self.values.is_empty();
        self.values.clear();
        reorder
    }
    pub fn set_suspended(&mut self, suspended: bool) {
        if suspended {
            self.pending.clear();
        }
        self.suspended = suspended;
    }
    pub fn prioritize(&mut self, paths: Vec<PathBuf>) {
        self.priority = paths;
    }
    pub fn heading(&self) -> &'static str {
        if self.reference.is_some() {
            "Distance"
        } else {
            "dHash"
        }
    }
    fn key(entry: &Entry) -> Key {
        (entry.path.clone(), entry.revision)
    }
    fn hash(&self, entry: &Entry) -> Option<u64> {
        self.values
            .get(&Self::key(entry))?
            .as_ref()
            .ok()
            .copied()
            .flatten()
    }
    fn excluded(&self, entry: &Entry) -> bool {
        matches!(self.values.get(&Self::key(entry)), Some(Ok(None)))
    }
    pub fn value(&self, entry: &Entry) -> Option<u64> {
        if self.invalid {
            return None;
        }
        let hash = self.hash(entry)?;
        match &self.reference {
            Some(reference) if self.reference_checked => {
                Some(u64::from((hash ^ self.hash(reference)?).count_ones()))
            }
            Some(_) => None,
            None => Some(hash),
        }
    }
    pub fn cell(&self, entry: &Entry) -> String {
        if self.invalid {
            return "Unavailable".into();
        }
        match self.value(entry) {
            Some(value) if self.reference.is_some() => format!("{value} / 64"),
            Some(value) => format!("{value:016x}"),
            None if !entry.is_photo() || entry.symlink => "—".into(),
            None if self.excluded(entry) => "Excluded".into(),
            None if self
                .values
                .get(&Self::key(entry))
                .is_some_and(Result::is_err) =>
            {
                "Failed".into()
            }
            None => "Pending".into(),
        }
    }
    pub fn order(&self, directory: &Directory, visible: &mut [usize], descending: bool) {
        sorting::Sort::default().apply(directory, visible, None);
        visible.sort_by(|&a, &b| {
            sorting::available(
                self.value(&directory.entries[a]),
                self.value(&directory.entries[b]),
                descending,
            )
        });
    }
    pub fn status(&self, directory: &Directory, visible: &[usize]) -> String {
        let images = visible
            .iter()
            .map(|&index| &directory.entries[index])
            .filter(|entry| entry.is_photo() && !entry.symlink);
        let (mut total, mut done, mut failures, mut excluded) = (0, 0, 0, 0);
        for entry in images {
            total += 1;
            match self.values.get(&Self::key(entry)) {
                Some(Ok(Some(_))) => done += 1,
                Some(Ok(None)) => excluded += 1,
                Some(Err(_)) => failures += 1,
                None => (),
            }
        }
        let progress =
            format!("{done}/{total} images analyzed · {excluded} excluded · {failures} failed");
        match &self.reference {
            Some(reference) if self.excluded(reference) => {
                format!("Reference excluded from indexing · {progress}")
            }
            Some(reference) => {
                format!("Reference: {} · {progress} · distance 0–64", reference.name,)
            }
            None => format!("{progress} · unsigned dHash-64 order"),
        }
    }
    pub fn tick<'a>(
        &mut self,
        directory: &Directory,
        mut origin: impl Iterator<Item = &'a Entry>,
        visible: &[usize],
        previews: &EntryPreviews,
        jobs: &BackgroundJobs,
    ) -> (bool, Option<String>) {
        if !self.active || self.invalid || self.suspended {
            return (false, None);
        }
        if let Some(reference) = &self.reference
            && !origin.any(|entry| {
                entry.path == reference.path
                    && entry.revision == reference.revision
                    && entry.identity == reference.identity
            })
        {
            return self.invalidate(
                "Reference changed or disappeared; select an image and reapply the query",
            );
        }
        let changed = self.poll();
        if self.reference.as_ref().is_some_and(|reference| {
            self.values
                .get(&Self::key(reference))
                .is_some_and(Result::is_err)
        }) {
            return self.invalidate(
                "Reference could not be verified; select an image and reapply the query",
            );
        }
        let mut candidates = visible
            .iter()
            .map(|&index| &directory.entries[index])
            .filter(|entry| entry.is_photo() && !entry.symlink)
            .collect::<Vec<_>>();
        candidates.sort_by_key(|entry| {
            self.priority
                .iter()
                .position(|path| path == &entry.path)
                .unwrap_or(usize::MAX)
        });
        let reference = self.reference.clone();
        if let Some(reference) = &reference {
            candidates.insert(0, reference);
        }
        self.admit(candidates, previews, jobs);
        (changed, None)
    }
    fn invalidate(&mut self, message: &str) -> (bool, Option<String>) {
        self.invalid = true;
        self.pending.clear();
        (true, Some(message.into()))
    }
    fn poll(&mut self) -> bool {
        let mut changed = false;
        for index in (0..self.pending.len()).rev() {
            let task = &self.pending[index].1;
            let retired = task.token.load(Ordering::Relaxed);
            let Some(result) = task.poll() else {
                continue;
            };
            let (entry, _) = self.pending.swap_remove(index);
            if retired || matches!(result, Err(JobError::QueueFull)) {
                continue;
            }
            let value = result
                .map_err(|error| error.to_string())
                .and_then(|value| value);
            changed |= self.values.get(&Self::key(&entry)) != Some(&value);
            if self
                .reference
                .as_ref()
                .is_some_and(|reference| Self::key(reference) == Self::key(&entry))
            {
                let checked = matches!(value, Ok(Some(_)));
                changed |= self.reference_checked != checked;
                self.reference_checked = checked;
                self.reference_check = Some(Instant::now());
            }
            self.values.insert(Self::key(&entry), value);
        }
        changed
    }
    fn admit(&mut self, candidates: Vec<&Entry>, previews: &EntryPreviews, jobs: &BackgroundJobs) {
        for entry in candidates {
            let key = Self::key(entry);
            let reference = self
                .reference
                .as_ref()
                .is_some_and(|reference| Self::key(reference) == key);
            if self
                .pending
                .iter()
                .any(|(pending, _)| Self::key(pending) == key)
            {
                continue;
            }
            let fresh_reference = self.reference_checked
                && self
                    .reference_check
                    .is_some_and(|at| at.elapsed() < Duration::from_secs(1));
            if self.excluded(entry)
                || self.values.contains_key(&key) && (!reference || fresh_reference)
            {
                continue;
            }
            if self.pending.len() >= 2 {
                break;
            }
            let cached = self.hash(entry).or_else(|| previews.cached_dhash(entry));
            let source = entry.clone();
            let task = Task::start(jobs, Duration::from_secs(95), move |cancel| {
                analyze(source, cached, reference, cancel)
            });
            self.pending.push((entry.clone(), task));
        }
    }
}

fn analyze(entry: Entry, cached: Option<u64>, reference: bool, cancel: &AtomicBool) -> HashResult {
    if cancel.load(Ordering::Relaxed) || index_excluded(&entry.path) {
        return Ok(None);
    }
    let path = entry.path.clone();
    let result = if let Some(hash) = cached.filter(|_| !reference) {
        crate::file_manager::filesystem::check_revision(&path, entry.revision).map(|()| hash)
    } else {
        match reader::call(&Request::ImageHash { entry, cached }, cancel) {
            Ok(Reply::ImageHash(hash)) => Ok(hash),
            Ok(_) => Err("Invalid image hash reply".into()),
            Err(error) => Err(error.to_string()),
        }
    };
    if index_excluded(&path) {
        return Ok(None);
    }
    result.map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoded_color_and_version_fields_are_not_part_of_dhash() {
        let parse = crate::file_manager::image_strip::parse_dhash;
        let bits = 0x0123_4567_89ab_cdef;
        assert_eq!(parse(&format!("1000{bits:016x}")), Some(bits));
        assert_eq!(parse(&format!("1fff{bits:016x}")), Some(bits));
        assert_eq!(parse(&format!("2000{bits:016x}")), None);
        assert_eq!(parse("1fff000000000000000g"), None);
        assert_eq!(parse("0000000000000000"), None);
    }

    fn fixture(parent: Option<&std::path::Path>) -> (tempfile::TempDir, Directory) {
        let folder = parent
            .map_or_else(tempfile::tempdir, tempfile::tempdir_in)
            .unwrap();
        for name in [
            "reference.png",
            "near.png",
            "foo_2.png",
            "foo_10.png",
            "bad.png",
            "pending.png",
        ] {
            std::fs::write(folder.path().join(name), "fixture").unwrap();
        }
        let directory =
            crate::file_manager::filesystem::read_directory(folder.path(), &AtomicBool::new(false))
                .unwrap();
        (folder, directory)
    }
    #[test]
    fn distance_orders_xor_bits_and_keeps_missing_last_in_both_directions() {
        let (_folder, directory) = fixture(None);
        let reference = directory
            .entries
            .iter()
            .find(|entry| entry.name == "reference.png")
            .unwrap();
        let query = Query::parse(":image;sort:similarity;ref:selected").unwrap();
        let mut order = ImageOrder::default();
        order
            .begin(
                &query,
                directory.entries.iter(),
                &BTreeSet::from([reference.path.clone()]),
            )
            .unwrap();
        order.reference_checked = true;
        for entry in &directory.entries {
            let value = match entry.name.as_str() {
                "reference.png" => Ok(Some(u64::MAX)),
                "near.png" => Ok(Some(u64::MAX ^ 1)),
                "foo_2.png" | "foo_10.png" => Ok(Some(0)),
                "bad.png" => Err("decoder unavailable".into()),
                _ => continue,
            };
            order.values.insert(ImageOrder::key(entry), value);
        }
        let mut visible = (0..directory.entries.len()).collect::<Vec<_>>();
        order.order(&directory, &mut visible, false);
        let names = |indices: &[usize]| {
            indices
                .iter()
                .map(|&index| directory.entries[index].name.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(&visible),
            [
                "reference.png",
                "near.png",
                "foo_2.png",
                "foo_10.png",
                "bad.png",
                "pending.png"
            ]
        );
        assert_eq!(order.cell(reference), "0 / 64");
        order.order(&directory, &mut visible, true);
        assert_eq!(
            names(&visible),
            [
                "foo_2.png",
                "foo_10.png",
                "near.png",
                "reference.png",
                "bad.png",
                "pending.png"
            ]
        );
    }
    #[test]
    fn raw_hash_order_is_unsigned_and_an_invalid_reference_keeps_the_prior_request() {
        let (_folder, directory) = fixture(None);
        let mut order = ImageOrder::default();
        order
            .begin(
                &Query::parse(":image;sort:dhash").unwrap(),
                directory.entries.iter(),
                &BTreeSet::new(),
            )
            .unwrap();
        let a = &directory.entries[0];
        let b = &directory.entries[1];
        order.values.insert(ImageOrder::key(a), Ok(Some(u64::MAX)));
        order
            .values
            .insert(ImageOrder::key(b), Ok(Some(1_u64 << 63)));
        let mut visible = vec![0, 1];
        order.order(&directory, &mut visible, false);
        assert_eq!(visible, [1, 0]);
        let query = Query::parse(":image;sort:similarity;ref:selected").unwrap();
        assert!(
            order
                .begin(&query, directory.entries.iter(), &BTreeSet::new())
                .is_err()
        );
        assert!(order.active());
        assert_eq!(order.heading(), "dHash");
        assert_eq!(order.value(a), Some(u64::MAX));
    }

    #[test]
    fn no_index_policy_hides_cached_hashes_and_retires_pending_results() {
        use crate::file_manager::tests::{with_drive_policy, write_drive_policy};
        with_drive_policy(|root| {
            let (_folder, directory) = fixture(Some(root));
            let entry = &directory.entries[0];
            let key = ImageOrder::key(entry);
            let cancel = AtomicBool::new(false);
            let mut order = ImageOrder {
                active: true,
                ..Default::default()
            };
            assert_eq!(
                analyze(entry.clone(), Some(9), false, &cancel),
                Ok(Some(9)),
                "entry={:?} excluded_again={} policy={:?}",
                entry.path,
                index_excluded(&entry.path),
                little_clip_core::drives::index_policy()
            );
            order.values.insert(key.clone(), Ok(Some(9)));
            assert_eq!(order.value(entry), Some(9));

            let jobs = BackgroundJobs::new(1, 2);
            let (entered, running) = std::sync::mpsc::channel();
            let (release, held) = std::sync::mpsc::channel();
            let job = Task::start(&jobs, Duration::from_secs(5), move |_| {
                entered.send(()).unwrap();
                held.recv().unwrap();
                Ok(Some(13))
            });
            order.pending.push((entry.clone(), job));
            running.recv_timeout(Duration::from_secs(2)).unwrap();
            write_drive_policy(vec![entry.path.clone()]);
            assert!(order.invalidate_index_policy());
            assert!(order.active());
            assert_eq!(order.pending.len(), 1);
            assert_eq!(order.value(entry), None);
            assert_eq!(analyze(entry.clone(), Some(9), false, &cancel), Ok(None));
            assert_eq!(analyze(entry.clone(), None, true, &cancel), Ok(None));

            release.send(()).unwrap();
            let started = Instant::now();
            while !order.pending.is_empty() {
                assert!(!order.poll());
                assert!(started.elapsed() < Duration::from_secs(2));
                std::thread::yield_now();
            }
            assert!(!order.values.contains_key(&key));

            order.values.insert(key, Ok(None));
            assert_eq!(order.cell(entry), "Excluded");
            write_drive_policy(Vec::new());
            assert!(order.invalidate_index_policy());
            assert_eq!(analyze(entry.clone(), Some(9), false, &cancel), Ok(Some(9)));
        });
    }
    #[test]
    fn expanded_reference_uses_captured_children_and_rejects_a_replaced_child() {
        let folder = tempfile::tempdir().unwrap();
        let child = folder.path().join("expanded");
        std::fs::create_dir(&child).unwrap();
        std::fs::write(child.join("reference.png"), "fixture").unwrap();
        let read = |path: &std::path::Path| {
            crate::file_manager::filesystem::read_directory(path, &AtomicBool::new(false)).unwrap()
        };
        let root = read(folder.path());
        let directory = read(&child);
        let reference = directory.entries[0].clone();
        let mut children = [reference.clone()];
        let mut order = ImageOrder::default();
        order
            .begin(
                &Query::parse(":image;sort:similarity;ref:selected").unwrap(),
                root.entries.iter().chain(children.iter()),
                &BTreeSet::from([reference.path.clone()]),
            )
            .unwrap();
        order.reference_checked = true;
        order.reference_check = Some(Instant::now());
        order
            .values
            .insert(ImageOrder::key(&reference), Ok(Some(123)));
        let pool = BackgroundJobs::new(1, 2);
        let previews = EntryPreviews::default();
        let (_, error) = order.tick(
            &directory,
            root.entries.iter().chain(children.iter()),
            &[],
            &previews,
            &pool,
        );
        assert!(error.is_none());
        assert_eq!(order.cell(&reference), "0 / 64");
        assert!(order.pending.is_empty());
        children[0].revision = reference.revision.wrapping_add(1);
        let (changed, error) = order.tick(
            &directory,
            root.entries.iter().chain(children.iter()),
            &[],
            &previews,
            &pool,
        );
        assert!(changed);
        assert!(error.unwrap().contains("Reference changed"));
        assert!(order.invalid);
        assert_eq!(
            order.reference.as_ref().unwrap().revision,
            reference.revision
        );
    }

    #[test]
    fn refreshing_a_replaced_reference_invalidates_instead_of_switching_reference() {
        let (_folder, mut directory) = fixture(None);
        let reference = directory.entries[0].clone();
        let mut order = ImageOrder::default();
        order
            .begin(
                &Query::parse(":image;sort:similarity;ref:selected").unwrap(),
                directory.entries.iter(),
                &BTreeSet::from([reference.path.clone()]),
            )
            .unwrap();
        directory.entries[0].revision = reference.revision.wrapping_add(1);
        let visible = (0..directory.entries.len()).collect::<Vec<_>>();
        let pool = BackgroundJobs::new(1, 2);
        let (changed, error) = order.tick(
            &directory,
            directory.entries.iter(),
            &visible,
            &EntryPreviews::default(),
            &pool,
        );
        assert!(changed);
        assert!(error.unwrap().contains("Reference changed"));
        assert!(order.invalid);
        assert!(order.pending.is_empty());
        assert_eq!(
            order.reference.as_ref().unwrap().revision,
            reference.revision
        );
    }
}
