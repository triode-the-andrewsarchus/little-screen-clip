//! Full scores are typeset only on request. LilyPond accepts programmable
//! input, so never run it directly or pass the document's directory through.
use super::*;
use crate::file_manager::{canvas::Paper, navigation::Plane};
use little_clip_core::{BackgroundJobs, jobs::task::Task, process::CommandRequest};
use rustix::process::Resource;
use std::{sync::LazyLock, time::Duration};

static JOBS: LazyLock<BackgroundJobs> = LazyLock::new(|| BackgroundJobs::new(1, 2));

pub(in crate::file_manager) fn supported(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "musicxml" | "mxl" | "ly" | "ily" | "abc"
            )
        })
}

pub(super) struct Engraving {
    extension: String,
    bytes: Arc<[u8]>,
    task: Option<Task<Result<Paper, String>>>,
    pages: Option<Paper>,
    plane: Plane,
    error: Option<String>,
    visible: bool,
}

impl Engraving {
    pub(super) fn new(path: &Path, bytes: Vec<u8>) -> Self {
        Self {
            extension: path
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_lowercase(),
            bytes: bytes.into(),
            task: None,
            pages: None,
            plane: Plane::default(),
            error: None,
            visible: false,
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui) -> bool {
        if let Some(task) = &self.task {
            if let Some(result) = task.poll() {
                self.task = None;
                match result.map_err(|e| e.to_string()).and_then(|r| r) {
                    Ok(paper) => {
                        self.pages = Some(paper);
                        self.visible = true;
                    }
                    Err(e) => self.error = Some(e),
                }
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(40));
            }
        }
        ui.horizontal_wrapped(|ui| {
            if self.task.is_some() {
                ui.spinner();
                ui.label("Engraving score…");
                if ui.button("Cancel").clicked() {
                    self.task = None;
                }
            } else if self.pages.is_some() {
                ui.selectable_value(&mut self.visible, true, "Full score");
                ui.selectable_value(&mut self.visible, false, "Excerpt");
                if self.visible && ui.button("Fit").clicked() {
                    self.plane = Plane::default();
                }
            } else if ui
                .button("Engrave full score")
                .on_hover_text(
                    "Run LilyPond in an isolated workspace without network or sibling files",
                )
                .clicked()
            {
                let bytes = self.bytes.clone();
                let extension = self.extension.clone();
                self.error = None;
                self.task = Some(Task::start(&JOBS, Duration::from_secs(42), move |token| {
                    engrave(&extension, &bytes, token)
                }));
                ui.ctx().request_repaint();
            }
        });
        if let Some(error) = &self.error {
            ui.weak(error);
        }
        if self.visible
            && let Some(pages) = &mut self.pages
        {
            pages.show(ui, &mut self.plane);
            return true;
        }
        false
    }
}

// The shell recipe is constant. No paths or arguments come from the score.
// Preserve stdin solely for this file. Only the resulting PDF leaves the sandbox.
const RENDER: &str = r#"
set -eu
case "$1" in
  abc) cat > input.abc; abc2ly -o score.ly input.abc >&2 ;;
  musicxml) cat > input.xml; musicxml2ly -o score.ly input.xml >&2 ;;
  ly|ily) cat > score.ly ;;
  *) exit 1 ;;
esac
lilypond -dno-point-and-click --pdf -o output score.ly >&2
cat output.pdf
"#;

fn engrave(extension: &str, bytes: &[u8], token: &AtomicBool) -> Result<Paper, String> {
    let (format, source) = if extension == "mxl" {
        ("musicxml", reference::score::unpack(bytes)?)
    } else {
        (extension, bytes.to_vec())
    };
    let mut command = CommandRequest::new("bwrap")
        .resource_limit(Resource::As, 1536 << 20)
        .resource_limit(Resource::Cpu, 25)
        .resource_limit(Resource::Fsize, 32 << 20)
        .args([
            "--die-with-parent",
            "--new-session",
            "--unshare-all",
            "--clearenv",
            "--setenv",
            "PATH",
            "/opt/lilypond/bin:/usr/bin:/bin",
            "--setenv",
            "HOME",
            "/tmp",
            "--setenv",
            "LANG",
            "C.UTF-8",
            "--ro-bind",
            "/usr",
            "/usr",
            "--symlink",
            "usr/bin",
            "/bin",
            "--symlink",
            "usr/lib",
            "/lib",
            "--symlink",
            "usr/lib64",
            "/lib64",
            "--dir",
            "/etc",
            "--ro-bind-try",
            "/etc/ld.so.cache",
            "/etc/ld.so.cache",
            "--ro-bind",
            "/etc/fonts",
            "/etc/fonts",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--size",
            "134217728",
            "--tmpfs",
            "/tmp",
            "--chdir",
            "/tmp",
        ]);
    if let Some(prefix) = std::env::var_os("LITTLE_CLIP_LILYPOND_ROOT") {
        command = command.arg("--ro-bind").arg(prefix).arg("/opt/lilypond");
    }
    let output = command
        .args([
            "--remount-ro",
            "/",
            "/bin/sh",
            "-c",
            RENDER,
            "render",
            format,
        ])
        .stdin_bytes(source)
        .timeout(Duration::from_secs(33))
        .max_output_bytes(32 << 20)
        .max_stderr_bytes(32 << 10)
        .run_cancellable(token)
        .map_err(|e| format!("Isolated engraving requires bubblewrap and LilyPond. {e}"))?;
    if !output.status.success() || output.stdout_truncated || !output.stdout.starts_with(b"%PDF-") {
        let reason = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "Could not engrave the score. Check LilyPond, its converters and bubblewrap. {}",
            reason.chars().take(480).collect::<String>()
        ));
    }
    let store = little_clip_core::staging::ArtifactStore::new().map_err(|e| e.to_string())?;
    let workspace = store
        .create_temporary_workspace("score", "engraving")
        .map_err(|e| e.to_string())?;
    let pdf = workspace.path().join("score.pdf");
    std::fs::write(&pdf, output.stdout).map_err(|e| e.to_string())?;
    let file =
        little_clip_core::kernel_interface::open_content(&pdf, true).map_err(|e| e.to_string())?;
    Paper::new(&file, "", token)
}

#[test]
#[ignore = "needs LilyPond, its ABC and MusicXML converters, bubblewrap and the PDF reader"]
fn isolated_typesetter_accepts_notation_and_both_converters() {
    let token = AtomicBool::new(false);
    for (format, source) in [
        ("ly", r#"\version "2.24.0" { c'4 r2. \pageBreak d'4 r2. }"#),
        ("abc", "X:1\nT:Test\nM:4/4\nL:1/4\nK:C\nC z3 |]\n"),
        (
            "musicxml",
            r#"<score-partwise version="3.1"><part-list><score-part id="P1"><part-name>Test</part-name></score-part></part-list><part id="P1"><measure number="1"><attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time><clef><sign>G</sign><line>2</line></clef></attributes><note><pitch><step>C</step><octave>4</octave></pitch><duration>4</duration><type>whole</type></note></measure></part></score-partwise>"#,
        ),
    ] {
        let paper =
            engrave(format, source.as_bytes(), &token).unwrap_or_else(|e| panic!("{format}: {e}"));
        assert_eq!(paper.count, if format == "ly" { 2 } else { 1 });
    }
}
