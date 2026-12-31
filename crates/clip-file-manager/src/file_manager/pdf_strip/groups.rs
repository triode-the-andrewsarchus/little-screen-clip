//! Open each document once per run of visible pages. A file owns at most one
//! group. Dropping its record cancels the worker and retires its page IDs.
use super::{BTreeMap, Icon, Path, PreviewData, Previews, Source};
use crate::file_manager::{search::PreviewContext, shelf::preview::gallery_preview_jobs};
use little_clip_core::{ImageThumbnail, JobError, jobs::task::Task};
use std::time::Duration;
use uuid::Uuid;

struct Group {
    first: usize,
    work: Task<Result<Vec<ImageThumbnail>, String>>,
}

#[derive(Default)]
pub(super) struct File {
    pub identity: Uuid,
    pub edge: u32,
    pub pages: BTreeMap<usize, Uuid>,
    group: Option<Group>,
    single_only: bool,
}

impl File {
    pub fn new(identity: Uuid, edge: u32) -> Self {
        Self {
            identity,
            edge,
            ..Default::default()
        }
    }

    pub fn sync(&mut self, slots: &[Option<usize>], cache: &mut Previews) {
        self.pages.retain(|page, id| {
            if slots.contains(&Some(*page)) {
                return true;
            }
            cache.invalidate(*id);
            self.group = None;
            false
        });
        for &page in slots.iter().flatten() {
            self.pages.entry(page).or_insert_with(Uuid::new_v4);
        }
    }

    pub fn pending(&self) -> bool {
        self.group.is_some()
    }

    // A gap separates the first pages from the last. Never decode across
    // it or through pages already admitted by the single-page fallback.
    fn next_run(&self, cache: &Previews) -> Option<(usize, usize)> {
        let mut missing = self
            .pages
            .iter()
            .filter_map(|(&page, &id)| cache.needs(id).then_some(page));
        let first = missing.next()?;
        let count = 1 + missing
            .take(7)
            .zip(first + 1..)
            .take_while(|(page, expected)| page == expected)
            .count();
        (count > 1).then_some((first, count))
    }

    pub fn has_picture(&self, cache: &Previews) -> bool {
        self.pages
            .values()
            .any(|id| cache.get(*id).is_some_and(|ready| ready.texture.is_some()))
    }

    pub fn unfinished(&self, cache: &Previews) -> bool {
        self.pending() || self.pages.values().any(|id| cache.get(*id).is_none())
    }

    pub fn request(&mut self, path: &Path, context: &PreviewContext, cache: &mut Previews) {
        if self.pending() {
            return;
        }
        let can_group = !self.single_only
            && (little_clip_core::pdf::is_pdf_path(path)
                || little_clip_core::notebook::is_candidate_path(path)
                || little_clip_core::document::is_office_document(path));
        if can_group && let Some((first, count)) = self.next_run(cache) {
            let path = path.to_path_buf();
            let edge = self.edge;
            let context = context.clone();
            let work = Task::start(
                gallery_preview_jobs(),
                Duration::from_secs(15),
                move |cancel| {
                    context.read(&path, cancel, || {
                        super::render::pages(&path, first, count, edge, cancel)
                    })
                },
            );
            self.group = Some(Group { first, work });
        } else if let Some((&page, &id)) = self.pages.iter().find(|(_, id)| cache.needs(**id)) {
            cache.request(
                id,
                Source::PdfPage {
                    path: path.to_owned(),
                    page,
                    edge: self.edge,
                }
                .checked(path, context),
            );
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context, cache: &mut Previews) {
        let Some(group) = &self.group else { return };
        let Some(result) = group.work.poll() else {
            return;
        };
        let first = group.first;
        self.group = None;
        match result {
            Ok(Ok(images)) => {
                for (page, image) in (first..).zip(images) {
                    let mut data =
                        PreviewData::new(String::new(), format!("Page {page}"), Icon::Pdf);
                    data.image = Some(image);
                    cache.complete(ctx, self.pages[&page], Ok(data));
                }
                cache.evict_to_budget();
            }
            Err(JobError::QueueFull) => ctx.request_repaint(),
            // A malformed page or an older Poppler must not hide healthy siblings.
            _ => self.single_only = true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_are_bounded_and_skip_the_omitted_middle() {
        let mut file = File::default();
        let mut cache = Previews::default();
        file.sync(&[Some(1), Some(2), None, Some(91), Some(92)], &mut cache);
        assert_eq!(file.next_run(&cache), Some((1, 2)));
        file.sync(&(91..=100).map(Some).collect::<Vec<_>>(), &mut cache);
        assert_eq!(file.next_run(&cache), Some((91, 8)));
        file.sync(&[Some(1), None, Some(100)], &mut cache);
        assert_eq!(file.next_run(&cache), None);
    }
}
