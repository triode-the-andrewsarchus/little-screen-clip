//! Saved tag memory, NDEF records, captured frames, and measured samples.

mod memory;
mod ndef_editor;
mod ndef_form;
mod plot;
mod signal;
pub(super) mod strip;
mod trace;

use super::{
    capture_browse::{Job, keyed_poll, poll, start},
    preview_copy::Copies,
};
use crate::{
    file_source::{FileSource, ReadCheck},
    ui_appearance::WorkbenchColors,
};
use egui::{Context, Ui};
use little_clip_core::{
    BackgroundJobs,
    engineering::tags::{self, Document},
    palette::AppPalette,
};
use std::{
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

static JOBS: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::shared(little_clip_core::jobs::Pool::Storage, 2, 5));

enum Mode {
    Memory(Box<memory::View>),
    Trace(Box<trace::View>),
    Signal(Box<signal::View>),
}

pub(super) struct Viewer {
    source: Arc<Source>,
    title: &'static str,
    mode: Mode,
}

impl Viewer {
    pub fn load(path: &Path, cancel: &AtomicBool) -> Result<Self, String> {
        let (source, doc) = Source::open(path, cancel)?;
        let title = doc.format().title();
        let mode = match doc {
            Document::Memory(memory) => Mode::Memory(Box::new(memory::View::new(memory))),
            Document::Trace(trace) => Mode::Trace(Box::new(trace::View::new(trace))),
            Document::Signal(signal) => Mode::Signal(Box::new(signal::View::new(signal))),
        };
        Ok(Self {
            source: Arc::new(source),
            title,
            mode,
        })
    }

    pub fn set_check(&mut self, check: ReadCheck) {
        if let Some(source) = Arc::get_mut(&mut self.source) {
            source.check = check;
        }
    }

    pub fn focus_record(&mut self, ordinal: u64) {
        match &mut self.mode {
            Mode::Memory(view) => view.focus(ordinal),
            Mode::Trace(view) => view.focus(ordinal),
            Mode::Signal(view) => view.focus(ordinal),
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, close: &mut bool, palette: &AppPalette, copies: &mut Copies) {
        let dirty = self.dirty();
        let count_badge = match &mut self.mode {
            Mode::Memory(view) => {
                view.poll();
                None
            }
            Mode::Trace(view) => {
                view.poll();
                Some(format!("{} frames", view.rows()))
            }
            Mode::Signal(view) => {
                view.poll();
                Some(format!("{} samples", view.samples()))
            }
        };
        let mut shell = crate::shell::StudioShell::new(
            self.title,
            crate::icons::Icon::Crosshair,
            palette,
            close,
        );
        if let Some(badge) = count_badge {
            shell = shell.with_badge(badge, None);
        }
        if dirty {
            shell = shell.with_badge("Modified", Some(ui.visuals().warn_fg_color));
        }
        shell.render_header(ui, |ui| match &mut self.mode {
            Mode::Memory(view) => view.header_actions(ui),
            Mode::Trace(view) => view.header_actions(ui, &self.source, copies),
            Mode::Signal(view) => view.header_actions(ui, &self.source, copies),
        });
        let colors = WorkbenchColors::from_palette(palette);
        match &mut self.mode {
            Mode::Memory(view) => view.ui(ui, colors, &self.source),
            Mode::Trace(view) => view.ui(ui, colors, &self.source),
            Mode::Signal(view) => view.ui(ui, colors, &self.source),
        }
    }

    pub fn dirty(&self) -> bool {
        matches!(&self.mode, Mode::Memory(view) if view.dirty())
    }

    pub fn writes_pending(&self) -> bool {
        matches!(&self.mode, Mode::Memory(view) if view.writes_pending())
    }
}

struct Source {
    path: PathBuf,
    revision: FileSource,
    check: ReadCheck,
}

impl Source {
    fn open(path: &Path, cancel: &AtomicBool) -> Result<(Self, Document), String> {
        let check = ReadCheck::default();
        let (input, revision) = check.open(path, None, cancel)?;
        let doc = tags::preview(path, BufReader::new(&input), cancel).map_err(error)?;
        let source = Self {
            path: path.to_owned(),
            revision,
            check,
        };
        source.validate(&input, cancel)?;
        Ok((source, doc))
    }

    fn validate(&self, input: &File, cancel: &AtomicBool) -> Result<(), String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Tag recording read cancelled".into());
        }
        self.revision.check_file(input)?;
        if FileSource::capture(&self.path)? != self.revision {
            return Err("Tag recording changed; reopen it before reading".into());
        }
        self.check.validate(cancel)
    }

    fn read<T>(
        &self,
        cancel: &AtomicBool,
        read: impl FnOnce(BufReader<&File>) -> Result<T, tags::Error>,
    ) -> Result<T, String> {
        let (input, _) = self.check.open(&self.path, Some(&self.revision), cancel)?;
        let value = read(BufReader::new(&input)).map_err(error)?;
        self.validate(&input, cancel)?;
        Ok(value)
    }
}

fn launch<T: Send + 'static>(
    context: &Context,
    timeout: Duration,
    run: impl FnOnce(&AtomicBool) -> Result<T, String> + Send + 'static,
) -> Job<T> {
    start(&JOBS, context, timeout, run)
}

fn error(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn hex(bytes: impl IntoIterator<Item = Option<u8>>) -> String {
    use std::fmt::Write as _;
    let mut text = String::new();
    for byte in bytes {
        if !text.is_empty() {
            text.push(' ');
        }
        if let Some(byte) = byte {
            let _ = write!(text, "{byte:02X}");
        } else {
            text.push_str("··");
        }
    }
    text
}
