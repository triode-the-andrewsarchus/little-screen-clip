//! Progressive location discovery on the same bounded workers as masonry headers.
use super::{Directory, jobs};
use crate::file_manager::search::PreviewContext;
use little_clip_core::{JobError, jobs::task::Task};
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    path::PathBuf,
    sync::atomic::Ordering,
    time::Duration,
};

const BATCH_SIZE: usize = 16;
const BATCHES_IN_FLIGHT: usize = 4;

#[derive(Clone, Copy)]
pub(in crate::file_manager) struct LocatedPhoto {
    pub index: usize,
    pub coordinates: [f64; 2],
    pub orientation: u8,
}

#[derive(Default)]
pub(in crate::file_manager) struct Locations {
    source: Option<(PathBuf, u64)>,
    context: PreviewContext,
    candidates: Vec<usize>,
    dirty: bool,
    scanned: usize,
    scheduled: usize,
    pending: VecDeque<Task<Vec<LocatedPhoto>>>,
    pub photos: BTreeMap<usize, LocatedPhoto>,
}

impl Locations {
    pub fn invalidate_visibility(&mut self) {
        self.dirty = true;
    }

    pub fn suspend(&mut self) {
        self.pending.clear();
        self.scheduled = self.scanned;
    }

    pub fn scanning(&self) -> bool {
        self.scanned < self.candidates.len()
    }

    pub fn is_folder(&self, directory: &std::path::Path) -> bool {
        self.source
            .as_ref()
            .is_some_and(|(path, _)| path == directory)
    }

    pub fn current_photos(
        &self,
        directory: &Directory,
        visible: &[usize],
        context: &PreviewContext,
    ) -> impl Iterator<Item = &LocatedPhoto> {
        let current = self.matches(directory, context);
        // Selection reconciles before the map's next frame updates its scan.
        let visible =
            (current && self.dirty).then(|| visible.iter().copied().collect::<HashSet<_>>());
        self.photos.values().filter(move |photo| {
            current
                && visible
                    .as_ref()
                    .is_none_or(|visible| visible.contains(&photo.index))
        })
    }

    fn matches(&self, directory: &Directory, context: &PreviewContext) -> bool {
        self.source.as_ref().is_some_and(|(path, signature)| {
            *path == directory.path && *signature == directory.signature
        }) && self.context.same(context)
    }

    // A replaced directory or changed filtered membership retires the old readers.
    // Entry indices are stable within a directory signature; sorting the list does
    // not change stack covers or restart the scan.
    pub fn sync(
        &mut self,
        directory: &Directory,
        visible: &[usize],
        context: &PreviewContext,
    ) -> bool {
        let same_source = self.matches(directory, context);
        if same_source && !self.dirty {
            return false;
        }
        let mut candidates: Vec<_> = visible
            .iter()
            .copied()
            .filter(|&index| directory.entries[index].is_photo())
            .collect();
        candidates.sort_unstable();
        self.dirty = false;
        if same_source && self.candidates == candidates {
            return false;
        }
        let mut photos = std::mem::take(&mut self.photos);
        if same_source {
            photos.retain(|index, _| candidates.binary_search(index).is_ok());
        } else {
            photos.clear();
        }
        *self = Self {
            source: Some((directory.path.clone(), directory.signature)),
            context: context.clone(),
            candidates,
            photos,
            ..Self::default()
        };
        true
    }

    pub fn poll(&mut self, ctx: &egui::Context, directory: &Directory) {
        while let Some(result) = self.pending.front().and_then(Task::poll) {
            self.pending.pop_front();
            if matches!(result, Err(JobError::QueueFull)) {
                self.suspend();
                break;
            }
            self.scanned = (self.scanned + BATCH_SIZE).min(self.candidates.len());
            if let Ok(photos) = result {
                self.photos
                    .extend(photos.into_iter().map(|photo| (photo.index, photo)));
            }
        }

        for _ in self.pending.len()..BATCHES_IN_FLIGHT {
            if self.scheduled == self.candidates.len() {
                break;
            }
            let end = (self.scheduled + BATCH_SIZE).min(self.candidates.len());
            let batch: Vec<_> = self.candidates[self.scheduled..end]
                .iter()
                .filter(|index| !self.photos.contains_key(index))
                .map(|&index| {
                    let entry = &directory.entries[index];
                    (index, entry.path.clone(), entry.revision)
                })
                .collect();
            if batch.is_empty() {
                if !self.pending.is_empty() {
                    break;
                }
                self.scanned = end;
                self.scheduled = end;
                continue;
            }
            let context = self.context.clone();
            self.pending.push_back(Task::start_unbounded(
                jobs::metadata_jobs(),
                move |cancelled| {
                    batch
                        .into_iter()
                        .take_while(|_| !cancelled.load(Ordering::Relaxed))
                        .filter_map(|(index, path, revision)| {
                            let metadata = jobs::read_header(&context, &path, revision, cancelled)?;
                            Some(LocatedPhoto {
                                index,
                                coordinates: metadata.location?,
                                orientation: metadata.orientation,
                            })
                        })
                        .collect()
                },
            ));
            self.scheduled = end;
        }

        if self.scanning() {
            ctx.request_repaint_after(Duration::from_millis(32));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fully_retained_batches_complete_without_launching_empty_jobs() {
        let temp = tempfile::tempdir().unwrap();
        for index in 0..=BATCH_SIZE {
            std::fs::write(temp.path().join(format!("{index}.jpg")), []).unwrap();
        }
        let directory = crate::file_manager::filesystem::read_directory(
            temp.path(),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let indices: Vec<_> = (0..directory.entries.len()).collect();
        let mut locations = Locations::default();
        assert!(locations.sync(&directory, &indices, &PreviewContext::default()));
        locations.photos = indices
            .into_iter()
            .map(|index| {
                (
                    index,
                    LocatedPhoto {
                        index,
                        coordinates: [0.0, 0.0],
                        orientation: 1,
                    },
                )
            })
            .collect();
        locations.poll(&egui::Context::default(), &directory);
        assert!(locations.pending.is_empty());
        assert!(!locations.scanning());
        locations.suspend();
        assert_eq!(locations.scheduled, BATCH_SIZE + 1);
    }
}
