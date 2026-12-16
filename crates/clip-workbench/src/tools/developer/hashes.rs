//! File reads keep the ordinary-file guard and run off the UI thread.
use super::*;
use little_clip_core::{
    BackgroundJobs, file_inventory::format_size, file_source::open_regular_file, jobs::task::Task,
};
use sha2::Digest;
use std::{
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};
type Digests = [String; 4];

#[derive(Default)]
struct Progress {
    read: AtomicU64,
    size: AtomicU64,
}
#[derive(Default)]
struct FileInput {
    path: String,
    chosen: Option<PathBuf>,
    chooser: Option<Task<Result<Option<PathBuf>>>>,
    job: Option<Task<Result<Digests>>>,
    progress: Arc<Progress>,
    result: Option<Result<Digests>>,
}
#[derive(Default)]
pub(super) struct Hashes {
    pub(super) hovered: bool,
    mode: usize,
    text: String,
    file: FileInput,
    expected: String,
    data: Cache<String, Digests>,
}
fn digest(mut reader: impl Read, progress: &Progress, cancel: &AtomicBool) -> Result<Digests> {
    let (mut md, mut sha, mut a, mut b) = (
        md5::Md5::new(),
        sha1::Sha1::new(),
        sha2::Sha256::new(),
        sha2::Sha512::new(),
    );
    let mut buf = vec![0; 65536];
    loop {
        if cancel.load(Relaxed) {
            return Err("Cancelled".into());
        }
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        md.update(&buf[..n]);
        sha.update(&buf[..n]);
        a.update(&buf[..n]);
        b.update(&buf[..n]);
        progress.read.fetch_add(n as u64, Relaxed);
    }
    Ok([
        hex::encode(a.finalize()),
        hex::encode(b.finalize()),
        hex::encode(sha.finalize()),
        hex::encode(md.finalize()),
    ])
}
fn file_digest(path: &Path, progress: &Progress, cancel: &AtomicBool) -> Result<Digests> {
    let file = open_regular_file(path, true).map_err(|e| e.to_string())?;
    let version = || {
        file.metadata()
            .map(|m| (m.len(), m.ctime(), m.ctime_nsec()))
            .map_err(|e| e.to_string())
    };
    let start = version()?;
    progress.size.store(start.0, Relaxed);
    let digests = digest(&file, progress, cancel)?;
    if start != version()? || start.0 != progress.read.load(Relaxed) {
        return Err("The file changed during hashing. Try again.".into());
    }
    Ok(digests)
}

impl FileInput {
    fn begin(&mut self, path: PathBuf) {
        self.path = path.to_string_lossy().into_owned();
        self.chosen = Some(path.clone());
        self.chooser = None;
        self.result = None;
        self.progress = Arc::default();
        let progress = self.progress.clone();
        self.job = Some(Task::start_unbounded(
            BackgroundJobs::global(),
            move |cancel| file_digest(&path, &progress, cancel),
        ));
    }
    fn poll(&mut self, ui: &Ui) {
        if let Some(response) = self.chooser.as_ref().and_then(Task::poll) {
            self.chooser = None;
            match response.map_err(|e| e.to_string()).and_then(|r| r) {
                Ok(Some(path)) => self.begin(path),
                Ok(None) => {}
                Err(message) => self.result = Some(Err(message)),
            }
        }
        if let Some(response) = self.job.as_ref().and_then(Task::poll) {
            self.job = None;
            self.result = Some(response.map_err(|e| e.to_string()).and_then(|r| r));
        }
        if self.job.is_some() || self.chooser.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
    }
    fn source(&mut self, ui: &mut Ui) {
        self.poll(ui);
        let chooser = clip_studios::ui_ext::is_zenity_available();
        ui.horizontal(|ui| {
            if chooser
                && ui
                    .add_enabled(
                        self.chooser.is_none() && self.job.is_none(),
                        egui::Button::new("Open…"),
                    )
                    .clicked()
            {
                self.chooser = Some(Task::start_unbounded(BackgroundJobs::global(), |cancel| {
                    crate::tools::file_input::choose_file(
                        &["--title=Choose a file to hash"],
                        cancel,
                    )
                }));
                ui.ctx().request_repaint();
            }
            let path = ui.add(
                TextEdit::singleline(&mut self.path)
                    .desired_width((ui.available_width() - 120.).max(90.))
                    .hint_text("Drop a file here or enter its path"),
            );
            if path.changed() {
                self.chosen = None;
                self.job = None;
                self.result = None;
                self.chooser = None;
            }
            if self.job.is_some() || self.chooser.is_some() {
                if ui.button("Cancel").clicked() {
                    self.job = None;
                    self.chooser = None;
                }
                return;
            }
            let enter = path.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (primary(ui, "Hash file", !self.path.is_empty()) || enter) && !self.path.is_empty() {
                self.begin(
                    self.chosen
                        .clone()
                        .unwrap_or_else(|| PathBuf::from(&self.path)),
                );
                ui.ctx().request_repaint();
            }
        });
    }
    fn output(&self, ui: &mut Ui, expected: &str) {
        let read = self.progress.read.load(Relaxed);
        if self.job.is_some() {
            let size = self.progress.size.load(Relaxed);
            let label = format!("{} of {}", format_size(read), format_size(size));
            ui.add(egui::ProgressBar::new(read as f32 / size.max(1) as f32).text(label));
        } else if let Some(result) = &self.result {
            match result {
                Ok(values) => {
                    ui.weak(format!("{} read", format_size(read)));
                    digest_rows(ui, expected, values);
                }
                Err(err) => {
                    ui.colored_label(ui.visuals().error_fg_color, err);
                }
            }
        } else {
            view::notice(
                ui,
                crate::Icon::Folder,
                "Choose a file or drop it here",
                "Compare SHA-256, SHA-512, SHA-1 and MD5 in a single read.",
            );
        }
    }
}
impl Hashes {
    pub(super) fn open(&mut self, path: PathBuf) {
        self.mode = 1;
        self.file.begin(path);
    }
    pub(super) fn show(&mut self, ui: &mut Ui, hand: Option<&str>) {
        ui.horizontal_wrapped(|ui| {
            controls(ui, &mut self.mode, &["Text", "File"]);
            if self.mode == 0 {
                view::left_hand(ui, hand, &mut self.text, 1_000_000);
                view::clear_text(ui, &mut self.text);
                ui.weak(format!("{} UTF-8 bytes", self.text.len()));
            }
            if self.hovered {
                ui.colored_label(ui.visuals().hyperlink_color, "Release to hash the file");
            }
        });
        if self.mode == 0 {
            editor(
                ui,
                &mut self.text,
                (ui.available_height() - 309.).clamp(76., 210.),
                "Text to hash",
            );
        } else {
            self.file.source(ui);
        }
        ui.add_space(5.);
        ui.horizontal(|ui| {
            ui.strong("Verify");
            ui.add(
                TextEdit::singleline(&mut self.expected)
                    .font(egui::TextStyle::Monospace)
                    .hint_text("Paste a digest or a checksum line")
                    .desired_width((ui.available_width() - 98.).max(80.)),
            );
            if ui
                .add_enabled(!self.expected.is_empty(), egui::Button::new("Clear"))
                .clicked()
            {
                self.expected.clear();
            }
        });
        ui.separator();
        if self.mode == 1 {
            self.file.output(ui, &self.expected);
        } else if let Some(values) = self.data.get(ui, false, self.text.clone(), |s, cancel| {
            digest(s.as_bytes(), &Progress::default(), cancel)
        }) {
            digest_rows(ui, &self.expected, values);
        }
    }
}
fn digest_rows(ui: &mut Ui, expected: &str, digests: &[String; 4]) {
    let expected = expected.split_ascii_whitespace().next().unwrap_or("");
    let found = digests
        .iter()
        .position(|v| v.eq_ignore_ascii_case(expected));
    if !expected.is_empty() && found.is_none() {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            if expected.bytes().all(|c| c.is_ascii_hexdigit())
                && [32, 40, 64, 128].contains(&expected.len())
            {
                "No matching digest"
            } else {
                "Enter 32, 40, 64 or 128 hexadecimal digits"
            },
        );
    }
    ScrollArea::vertical().show(ui, |ui| {
        panel(ui, |ui| {
            for (i, (name, digest)) in ["SHA-256", "SHA-512", "SHA-1", "MD5"]
                .into_iter()
                .zip(digests)
                .enumerate()
            {
                if i != 0 {
                    ui.separator();
                }
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(119.);
                        ui.strong(name);
                        if found == Some(i) {
                            ui.colored_label(ui.visuals().hyperlink_color, "Matches");
                        }
                    });
                    let w = (ui.available_width() - 90.).max(0.);
                    view::aligned(
                        ui,
                        w,
                        30.,
                        egui::Label::new(egui::RichText::new(digest).monospace())
                            .wrap()
                            .selectable(true),
                    );
                    copy(ui, "Copy", digest);
                });
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_and_file_share_the_same_digest_and_progress() {
        let bytes = vec![7u8; 153_211];
        let p = Progress::default();
        let cancel = AtomicBool::new(false);
        let expected = digest(bytes.as_slice(), &p, &cancel).unwrap();
        assert_eq!(p.read.load(Relaxed), bytes.len() as u64);
        let tmp = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(tmp.path(), &bytes).unwrap();
        let p = Progress::default();
        assert_eq!(file_digest(tmp.path(), &p, &cancel).unwrap(), expected);
        assert_eq!(p.read.load(Relaxed), p.size.load(Relaxed));
        assert!(file_digest(tmp.path(), &Progress::default(), &AtomicBool::new(true)).is_err());
    }
    #[test]
    fn empty_sha256_is_a_real_result() {
        let hashes = digest("".as_bytes(), &Progress::default(), &AtomicBool::new(false)).unwrap();
        assert_eq!(
            hashes[0],
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
