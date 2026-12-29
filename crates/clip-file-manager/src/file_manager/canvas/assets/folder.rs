use super::*;
impl Sources {
    pub(super) fn folder(
        &self,
        directory: kernel_interface::PinnedContentDir,
        cancel: &AtomicBool,
    ) -> Option<Preview> {
        let anchor = directory.anchor();
        let root = DocumentResources::in_directory(&anchor).ok()?;
        let mut names = std::fs::read_dir(anchor)
            .ok()?
            .take(64)
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|s| !s.starts_with('.') && !s.chars().any(char::is_control))
            .collect::<Vec<_>>();
        names.sort();
        let mut thumbs = vec![];
        for name in names
            .iter()
            .filter(|s| matches!(Kind::of(s), Some(Kind::Image)))
            .take(8)
        {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let Ok(file) = root.open_reference(name) else {
                continue;
            };
            let Some(size) = file
                .metadata()
                .ok()
                .map(|m| m.len())
                .filter(|n| *n <= 16 << 20)
            else {
                continue;
            };
            self.remaining
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |b| {
                    b.checked_sub(size.max(64 << 10))
                })
                .ok()?;
            if let Ok(source) = FileSource::capture_file(&file)
                && let Some(image) = raster(&file, &source, self.edge.min(512), cancel)
                && source.check_file(&file).is_ok()
            {
                thumbs.push(image);
            }
            if thumbs.len() == 4 {
                break;
            }
        }
        if let Some(image) = cards::contact_sheet(thumbs, self.edge.min(768)) {
            return Some(Preview::Image(image, None));
        }
        let mut label = "Folder".to_owned();
        for name in names.into_iter().take(8) {
            label.push('\n');
            label.extend(name.chars().take(56));
        }
        Some(Preview::Card(cards::Card::Label(label)))
    }
}
