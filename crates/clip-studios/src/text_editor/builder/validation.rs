//! Re-index edits which can invalidate a structural model before publishing
//! the draft. The text session owns Save, Undo and cancellation on replacement.
use super::*;
use crate::diagram_preview::{GraphicalUpdate, Pixels, RENDER_BUDGET};
use std::time::Instant;

type IndexTask = Task<Result<Design, String>>;
type EditTask = Task<Result<Checked, String>>;

struct Checked {
    model: Design,
    draft: Arc<str>,
    pixels: Option<Pixels>,
}

pub(super) struct Proposal {
    format: Format,
    original: Arc<str>,
    draft: Arc<str>,
    submitted: Instant,
    focus: Option<canvas::Port>,
    focus_id: Option<String>,
    region: Option<layout::Region>,
    job: Option<EditTask>,
}
impl Proposal {
    fn reindex(&mut self) {
        self.job.get_or_insert_with(|| {
            let (original, draft, region, format) = (
                self.original.clone(),
                self.draft.clone(),
                self.region.clone(),
                self.format,
            );
            Task::start(BackgroundJobs::global(), RENDER_BUDGET, move |cancelled| {
                let source = match &region {
                    Some(part) => part.install(&original, &draft)?,
                    None => draft,
                };
                let mut model = Design::parse(format, &source)?;
                if let (Some(part), Design::Layout(book)) = (region, &mut model) {
                    part.verify(book)?;
                }
                let pixels = model.checked_image(format, &source, cancelled)?;
                Ok(Checked {
                    model,
                    draft: source,
                    pixels,
                })
            })
        });
    }
}

impl Design {
    fn checked_image(
        &mut self,
        format: Format,
        source: &str,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Result<Option<Pixels>, String> {
        if !self.validate_render(format, source) {
            return Ok(None);
        }
        let pixels = Pixels::render(format, source, None, cancelled)?;
        match self {
            Self::Ports(ports) => ports.verify(pixels.geometry())?,
            Self::Drawing(drawing) => drawing.rendered(pixels.geometry()),
            _ => (),
        }
        Ok(Some(pixels))
    }

    fn validate_render(&self, format: Format, source: &str) -> bool {
        matches!(
            format,
            Format::Wavedrom
                | Format::Bpmn
                | Format::Graphviz
                | Format::D2
                | Format::Vega
                | Format::VegaLite
                | Format::Drawio
                | Format::Rackdiag
                | Format::Packetdiag
                | Format::Bytefield
                | Format::Symbolator
                | Format::Lini
                | Format::Tikz
                | Format::Pikchr
                | Format::Actdiag
                | Format::Blockdiag
        ) || matches!(self, Self::Schema(_))
            || matches!(self, Self::Graph(g) if g.sequence)
            || (format == Format::Plantuml && activity::matches(source))
            // Every structural Mermaid surface parses the proposed document.
            // Confirm the same revision also renders before committing it.
            || (format == Format::Mermaid && matches!(self, Self::Drawing(_)))
    }
    pub(super) fn index(format: Format, source: Arc<str>) -> IndexTask {
        Task::start(
            BackgroundJobs::global(),
            Duration::from_secs(3),
            move |_| Self::parse(format, &source),
        )
    }
}

impl Builder {
    /// Structured editors reparse a proposal off the UI thread before
    /// it can replace the current document or enter the undo history.
    pub(super) fn needs_validation(&self, format: Format) -> bool {
        let Some(Ok(design)) = &self.design else {
            return false;
        };
        design.validate_render(format, self.revision.as_deref().unwrap_or_default())
            || matches!(design, Design::Drawing(_) | Design::Layout(_))
    }

    pub fn busy(&self) -> bool {
        self.proposal.is_some()
    }

    pub(super) fn propose(
        &mut self,
        ctx: &egui::Context,
        format: Format,
        original: &str,
        draft: String,
    ) {
        if self.busy() {
            return;
        }
        let mut proposal = Proposal {
            format,
            original: Arc::from(original),
            draft: Arc::from(draft),
            submitted: Instant::now(),
            focus: self.view.field_focus.take(),
            focus_id: self.view.focus.take(),
            region: match &self.design {
                Some(Ok(Design::Layout(book))) => book.region(),
                _ => None,
            },
            job: None,
        };
        self.error = None;
        proposal.reindex();
        self.proposal = Some(proposal);
        ctx.request_repaint();
    }
    pub fn poll(&mut self, ctx: &egui::Context, source: &str) -> Option<GraphicalUpdate> {
        let mut proposal = self.proposal.take()?;
        if source != proposal.original.as_ref() {
            self.error = Some(
                "The diagram changed before the edit was checked. The newer source was kept."
                    .into(),
            );
            self.view.field_focus = None;
            return Some(GraphicalUpdate::Replaced);
        }
        let result = proposal.job.as_ref().and_then(Task::poll);
        let error = match result {
            Some(Ok(Ok(Checked {
                mut model,
                draft,
                pixels,
            }))) => {
                match (&mut model, &self.design) {
                    (Design::Layout(next), Some(Ok(Design::Layout(previous)))) => {
                        next.restore(previous)
                    }
                    (Design::Schema(next), Some(Ok(Design::Schema(previous)))) => {
                        next.after_edit(previous)
                    }
                    _ => {}
                }
                self.view.field_focus = proposal.focus;
                self.view.focus = proposal.focus_id;
                self.checked = pixels;
                self.revision = Some(draft.clone());
                self.parsing = None;
                self.design = Some(Ok(model));
                self.format = Some(proposal.format);
                self.reveal = None;
                return Some(GraphicalUpdate::Changed(draft.to_string()));
            }
            Some(Ok(Err(error))) => error,
            Some(Err(JobError::QueueFull))
                if proposal.submitted.elapsed() > Duration::from_secs(4) =>
            {
                "The validation queue is full.".into()
            }
            _ if proposal.submitted.elapsed() > RENDER_BUDGET + Duration::from_secs(1) => {
                "Validation timed out.".into()
            }
            None | Some(Err(JobError::QueueFull)) => {
                if result.is_some() {
                    proposal.job = None;
                }
                proposal.reindex();
                self.proposal = Some(proposal);
                ctx.request_repaint_after(Duration::from_millis(25));
                return None;
            }
            Some(Err(error)) => error.to_string(),
        };
        self.view.field_focus = None;
        self.error = Some(format!("Edit skipped. {}", reason(&error)));
        ctx.request_repaint();
        Some(GraphicalUpdate::Failed)
    }
}

fn reason(error: &str) -> String {
    if error.contains("Mismatched foreign key type") {
        return "The two columns need matching types, including size and array dimensions.".into();
    }
    let line = error
        .lines()
        .rev()
        .find(|t| !t.trim().is_empty())
        .unwrap_or(error);
    short(line.trim().trim_start_matches("= "), 160)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text_editor::{AfterGesture, TextSession};

    #[test]
    fn schema_checks_survive_hiding_save_only_valid_changes_and_discard_stale_edits() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let original = include_str!("../../../../../docs/examples/diagrams/schema.dbml");
        for kind in ["valid", "invalid", "stale"] {
            let path = dir.path().join(format!("{kind}.dbml"));
            std::fs::write(&path, original).unwrap();
            let mut session = TextSession::load(&path, &Default::default()).unwrap();
            let proposal = if kind == "invalid" {
                "Ref: posts.title > users.name\n"
            } else {
                "Ref: posts.id > users.id\n"
            };
            let proposed = format!("{original}{proposal}");
            let editor = session.editor.as_mut().unwrap();
            editor.builder.get_or_insert_default().propose(
                &ctx,
                Format::Dbml,
                original,
                proposed.clone(),
            );
            editor.suspend_graphics();
            assert!(editor.graphic_busy());
            editor.request_save();
            editor.after_gesture.push(AfterGesture::Undo);
            if kind == "stale" {
                editor.text.push_str("// newer\n");
            }
            let deadline = Instant::now() + Duration::from_secs(5);
            while editor.graphic_busy() || editor.pending.is_some() {
                editor.poll(&ctx);
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
            let saved = std::fs::read_to_string(&path).unwrap();
            assert_eq!(saved, if kind == "valid" { &proposed } else { original });
            assert_eq!(
                editor.builder.as_ref().unwrap().error.is_some(),
                kind != "valid"
            );
            assert_eq!(
                editor.text,
                if kind == "stale" {
                    format!("{original}// newer\n")
                } else {
                    original.to_owned()
                }
            );
            assert!(editor.after_gesture.is_empty());
        }
    }
}
