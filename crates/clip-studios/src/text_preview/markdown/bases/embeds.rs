//! Markdown embeds share the document's lifetime and its authorization boundary.
//! Search and archive views cannot grant a folder enumeration through an embed.
use super::BasePreview;
use crate::text_preview::MarkdownAssetScope;
use clip_file_formats::bases::{MAX_BYTES, Snapshot};
use little_clip_core::{
    BackgroundJobs, JobError, eda::CompanionScope, file_source::FileSource, jobs::task::Task,
    kernel_interface::DocumentResources,
};
use little_clip_render::markdown::MarkdownSpan;
use std::{collections::HashMap, io::Read, path::Path, sync::atomic::AtomicBool, time::Duration};

pub(in crate::text_preview::markdown) fn reference(spans: &[MarkdownSpan]) -> Option<&str> {
    let [MarkdownSpan::Text(text)] = spans else {
        return None;
    };
    let target = text.trim().strip_prefix("![[")?.strip_suffix("]]")?;
    let target = target.split('|').next()?.trim();
    let name = target.split('#').next()?;
    (name.ends_with(".base") && !target.contains("]]")).then_some(target)
}

type Loaded = Result<BasePreview, String>;
enum State {
    Loading(Task<Loaded>),
    Ready(Box<BasePreview>),
    Failed(String),
}

#[derive(Default)]
pub(in crate::text_preview::markdown) struct Cache(HashMap<egui::Id, State>);

impl Cache {
    pub(in crate::text_preview::markdown) fn clear(&mut self) {
        self.0.clear()
    }
    pub(in crate::text_preview::markdown) fn poll(&mut self, ctx: &egui::Context) {
        self.0.retain(|_, slot| {
            if let State::Loading(task) = slot {
                match task.poll() {
                    None => ctx.request_repaint_after(Duration::from_millis(32)),
                    Some(Err(JobError::QueueFull)) => {
                        ctx.request_repaint_after(Duration::from_millis(220));
                        return false;
                    }
                    Some(Err(e)) => *slot = State::Failed(format!("Base unavailable · {e:?}")),
                    Some(Ok(Err(e))) => *slot = State::Failed(e),
                    Some(Ok(Ok(result))) => *slot = State::Ready(Box::new(result)),
                }
            }
            true
        });
    }

    pub(in crate::text_preview::markdown) fn show(
        &mut self,
        ui: &mut egui::Ui,
        block: u64,
        text: &str,
        linked: bool,
        origin: Option<&Path>,
        scope: &MarkdownAssetScope,
    ) {
        if text.len() > MAX_BYTES {
            ui.weak("Base exceeds 64 KiB");
            return;
        }
        let id = egui::Id::unique(("base", block, text, linked));
        if !self.0.contains_key(&id) {
            if self.0.len() >= 6 {
                ui.weak("Base preview limit reached for this note");
                return;
            }
            if self
                .0
                .values()
                .filter(|s| matches!(s, State::Loading(_)))
                .count()
                >= 2
            {
                ui.weak("Waiting for other bases…");
                return;
            }
            let (source, doc, scope) = (
                text.to_string(),
                origin.map(Path::to_path_buf),
                scope.clone(),
            );
            let job = Task::start(
                BackgroundJobs::global(),
                Duration::from_secs(12),
                move |cancel| load(source, linked, doc.as_deref(), scope, cancel),
            );
            self.0.insert(id, State::Loading(job));
            ui.ctx().request_repaint_after(Duration::from_millis(32));
        }
        ui.push_id(id, |ui| {
            egui::Frame::group(ui.style())
                .inner_margin(10.)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    // Inline Markdown can have zero horizontal gaps. Restore
                    // space between controls and between property labels and values.
                    ui.spacing_mut().item_spacing = egui::vec2(8., 4.);
                    ui.strong(if linked { text } else { "Obsidian Base" });
                    match self.0.get_mut(&id) {
                        Some(State::Ready(preview)) => preview.ui(ui, 460.),
                        Some(State::Failed(e)) => {
                            ui.colored_label(ui.visuals().warn_fg_color, e.as_str());
                        }
                        _ => {
                            ui.weak("Reading Base…");
                        }
                    }
                });
        });
    }
}

fn load(
    text: String,
    linked: bool,
    origin: Option<&Path>,
    scope: MarkdownAssetScope,
    cancel: &AtomicBool,
) -> Loaded {
    let Some(doc) = origin else {
        if linked {
            return Err("Linked bases require an unrestricted local Markdown file".into());
        }
        let base = Snapshot::from_source(text, Path::new(""), cancel, CompanionScope::SourceOnly)?;
        return BasePreview::new(base, None);
    };
    scope.verify_origin(doc, cancel)?;
    let result = if linked {
        let mut parts = text.splitn(2, '#');
        let target = parts.next().unwrap_or_default();
        let resources =
            DocumentResources::in_directory(doc.parent().ok_or("Missing Markdown directory")?)
                .map_err(|e| e.to_string())?;
        let file = resources
            .open_reference(target)
            .map_err(|e| format!("Cannot read {target} · {e}"))?;
        let identity = FileSource::capture_file(&file)?;
        let mut source = String::new();
        (&file)
            .take(MAX_BYTES as u64 + 1)
            .read_to_string(&mut source)
            .map_err(|e| e.to_string())?;
        identity.check_file(&file)?;
        // The embedding note supplies "this" and the local query scope.
        let base = Snapshot::from_source(source, doc, cancel, CompanionScope::Local)?;
        identity.check()?;
        BasePreview::new(base, parts.next())
    } else {
        let base = Snapshot::from_source(text, doc, cancel, CompanionScope::Local)?;
        BasePreview::new(base, None)
    };
    scope.verify_origin(doc, cancel)?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_render::markdown::{MarkdownDocBlock, parse_located_blocks};

    #[test]
    fn both_obsidian_embed_forms_survive_markdown_parsing() {
        let blocks = parse_located_blocks(
            "![[Books.base#Reading]]\n\n\x60\x60\x60base\nviews: [{type: table, name: Books}]\n\x60\x60\x60",
        );
        let MarkdownDocBlock::Paragraph { spans } = &blocks[0].block else {
            panic!()
        };
        assert_eq!(reference(spans), Some("Books.base#Reading"));
        assert!(matches!(&blocks[1].block,MarkdownDocBlock::Code{language,..} if language=="base"));
    }

    #[test]
    fn local_and_inline_bases_resolve_beside_note_only() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("vault");
        std::fs::create_dir(&folder).unwrap();
        let doc = folder.join("Books.md");
        let yaml = "filters: file == this.file\nviews: [{type: table, name: Table}, {type: cards, name: Reading}]";
        std::fs::write(&doc, "# Books").unwrap();
        std::fs::write(folder.join("Books.base"), yaml).unwrap();
        std::fs::write(root.path().join("escape.base"), yaml).unwrap();
        let scope = MarkdownAssetScope::for_source(FileSource::capture(&doc).unwrap());
        let cancel = AtomicBool::new(false);
        let linked = load(
            "Books.base#Reading".into(),
            true,
            Some(&doc),
            scope.clone(),
            &cancel,
        )
        .unwrap();
        assert_eq!(linked.view, 1);
        assert_eq!(linked.order.len(), 1);
        assert_eq!(
            linked.data.sheets[1].as_ref().unwrap().rows[0].path,
            "Books.md"
        );
        let inline = load(yaml.into(), false, Some(&doc), scope.clone(), &cancel).unwrap();
        assert_eq!(inline.order.len(), 1);
        assert!(
            load(
                "../escape.base".into(),
                true,
                Some(&doc),
                scope.clone(),
                &cancel
            )
            .is_err()
        );
        assert!(load("Books.base".into(), true, None, scope.clone(), &cancel).is_err());
        std::fs::write(&doc, "replacement").unwrap();
        assert!(load(yaml.into(), false, Some(&doc), scope, &cancel).is_err());
    }
}
