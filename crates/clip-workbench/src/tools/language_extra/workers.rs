//! Optional offline helpers run outside the UI and receive text over stdin.
use super::{Cache, Ui, copy, editor, panel};
use little_clip_core::{CommandRequest, process::resolve_bundled_script};
use serde::{Deserialize, de::DeserializeOwned};
use std::{path::PathBuf, sync::atomic::AtomicBool, time::Duration};

fn helper<T: DeserializeOwned>(
    kind: &str,
    args: &[&str],
    text: &str,
    cancel: &AtomicBool,
) -> Result<T, String> {
    let key = format!("LITTLE_CLIP_{}_PYTHON", kind.to_ascii_uppercase());
    let python = std::env::var_os(&key)
        .map(PathBuf::from)
        .or_else(|| {
            let path = PathBuf::from(std::env::var_os("HOME")?)
                .join(".local/share/little-screen-clip")
                .join(kind)
                .join("bin/python");
            path.is_file().then_some(path)
        })
        .unwrap_or_else(|| PathBuf::from("python3"));
    let script = resolve_bundled_script(format!("clip_{kind}.py"));
    if !script.is_absolute() || !script.is_file() {
        return Err(format!("Cannot locate the bundled {kind} helper."));
    }
    let output = CommandRequest::new(python)
        .arg("-I")
        .arg(script)
        .args(args.iter().copied())
        .env("OPENBLAS_NUM_THREADS", "1")
        .env("OMP_NUM_THREADS", "1")
        .stdin_bytes(text.as_bytes())
        .timeout(Duration::from_secs(45))
        .resource_limit(rustix::process::Resource::As, 4 << 30)
        .max_output_bytes(512 * 1024)
        .max_stderr_bytes(16 * 1024)
        .own_process_group()
        .die_with_parent()
        .run_cancellable(cancel)
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        let error = output.stderr_lossy();
        let last = error
            .lines()
            .next_back()
            .unwrap_or("Helper stopped before returning a result.");
        return Err(format!(
            "{last}\nChoose an installed Python environment with {key}."
        ));
    }
    if output.stdout_truncated {
        return Err("Output limit reached. Try a shorter passage.".into());
    }
    serde_json::from_slice(&output.stdout).map_err(|e| format!("Invalid {kind} result ({e})."))
}

fn clear_or_cancel(ui: &mut Ui, pending: bool) -> bool {
    if pending {
        ui.spinner();
    }
    ui.button(if pending { "Cancel" } else { "Clear result" })
        .clicked()
}
#[derive(Deserialize)]
struct Scan {
    line: String,
    scan: String,
    meter: String,
    stress: String,
    foot: String,
    score: f64,
}
fn scan((verse, lang): (String, usize), cancel: &AtomicBool) -> Result<Vec<Scan>, String> {
    helper("prosodic", &[["en", "fi"][lang]], &verse, cancel)
}

#[derive(Default)]
pub(super) struct Scansion {
    text: String,
    language: usize,
    requested: bool,
    result: Cache<(String, usize), Vec<Scan>>,
}
impl Scansion {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        let previous = self.language;
        ui.horizontal_wrapped(|ui|{
            ui.strong("Prosodic");
            ui.selectable_value(&mut self.language,0,"English");
            ui.selectable_value(&mut self.language,1,"Finnish");
            if ui.button("Example").clicked(){
                self.language=0;
                self.text="Shall I compare thee to a summer’s day?\nThou art more lovely and more temperate.".into();
                self.requested=false;
            }
        });
        if editor(
            ui,
            &mut self.text,
            "One line of verse per line…",
            146.,
            5200,
        ) || previous != self.language
        {
            self.requested = false;
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    !self.text.trim().is_empty(),
                    egui::Button::new("Scan verse"),
                )
                .clicked()
            {
                self.result = Cache::default();
                self.requested = true;
            }
            if self.requested && clear_or_cancel(ui, self.result.is_pending()) {
                self.requested = false;
            }
            ui.weak("Up to 32 lines of 22 syllables each");
        });
        if !self.requested {
            self.result.cancel();
            return;
        }
        let Some(lines) = self
            .result
            .get(ui, false, (self.text.clone(), self.language), scan)
        else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(
                "Strong positions are capitalized. + strong or stressed, − weak or unstressed.",
            );
            if ui.button("Copy scansion").clicked() {
                ui.ctx().copy_text(
                    lines
                        .iter()
                        .map(|s| s.scan.as_str())
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            }
        });
        for (i, result) in lines.iter().enumerate() {
            panel(ui, &format!("{}    {}", i + 1, result.line), |ui| {
                ui.heading(&result.scan);
                ui.horizontal_wrapped(|ui| {
                    ui.strong(&result.foot);
                    ui.monospace(format!(
                        "Meter  {}    Stress  {}",
                        result.meter, result.stress
                    ));
                    ui.weak(format!("Penalty {:.1}", result.score))
                        .on_hover_text(
                            "Lower scores indicate fewer metrical constraint violations.",
                        );
                });
            });
        }
    }
}
#[derive(Deserialize)]
struct Pack {
    id: String,
    source: String,
    target: String,
    size: u64,
}
fn list(_: (), cancel: &AtomicBool) -> Result<Vec<Pack>, String> {
    helper("translate", &[], "", cancel)
}
fn translate((text, id): (String, String), cancel: &AtomicBool) -> Result<String, String> {
    helper("translate", &[&id], &text, cancel)
}
#[derive(Default)]
pub(super) struct Translation {
    packs: Cache<(), Vec<Pack>>,
    selected: usize,
    source: String,
    requested: bool,
    result: Cache<(String, String), String>,
}
impl Translation {
    pub(super) fn show(&mut self, ui: &mut Ui, height: f32) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Offline translation");
            if ui.button("Refresh packs").clicked() {
                self.packs = Cache::default();
                self.selected = 0;
                self.requested = false;
                self.result = Cache::default();
            }
        });
        let Some(packs) = self.packs.get(ui, false, (), list) else {
            return;
        };
        if packs.is_empty() {
            panel(ui, "Install a local language pair", |ui| {
                ui.label("Extract a trusted SentencePiece Argos pack in the models directory. Each pair needs its own folder with metadata.json, sentencepiece.model and model/.");
                copy(
                    ui,
                    "Copy directory",
                    "~/.local/share/little-screen-clip/translate/models",
                );
                ui.label("The helper uses CTranslate2 and SentencePiece on the CPU. The English to Spanish example takes about 91 MiB plus a 146 MiB Python environment.");
                copy(
                    ui,
                    "Copy setup command",
                    "uv venv --python 3.12 ~/.local/share/little-screen-clip/translate && uv pip install --python ~/.local/share/little-screen-clip/translate/bin/python ctranslate2 sentencepiece",
                );
            });
            return;
        }
        let old = self.selected;
        ui.horizontal_wrapped(|ui| {
            for (i, p) in packs.iter().enumerate() {
                ui.selectable_value(
                    &mut self.selected,
                    i,
                    format!(
                        "{} → {}   ·   {:.0} MiB",
                        p.source,
                        p.target,
                        p.size as f64 / 1048576.
                    ),
                );
            }
        });
        let p = &packs[self.selected];
        if old != self.selected {
            self.requested = false;
        }
        let mut reverse = None;
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.horizontal_wrapped(|ui| {
                ui.strong(&p.source);
                if ui
                    .add_enabled(
                        !self.source.trim().is_empty(),
                        egui::Button::new("Translate"),
                    )
                    .clicked()
                {
                    self.requested = true;
                    self.result = Cache::default();
                }
                if ui.button("Clear").clicked() {
                    self.source.clear();
                    self.requested = false;
                }
            });
            if editor(
                ui,
                &mut self.source,
                "Write or paste text…",
                (height - 130.).max(160.),
                8192,
            ) {
                self.requested = false;
            }
            let ui = &mut cols[1];
            ui.horizontal_wrapped(|ui| {
                ui.strong(&p.target);
                if self.requested && clear_or_cancel(ui, self.result.is_pending()) {
                    self.requested = false;
                }
            });
            if !self.requested {
                self.result.cancel();
                return;
            }
            let Some(result) =
                self.result
                    .get(ui, false, (self.source.clone(), p.id.clone()), translate)
            else {
                return;
            };
            ui.horizontal_wrapped(|ui| {
                copy(ui, "Copy translation", result);
                if let Some(idx) = packs
                    .iter()
                    .position(|pack| pack.source == p.target && pack.target == p.source)
                    && ui.button("Translate back").clicked()
                {
                    reverse = Some((idx, result.clone()));
                }
            });
            egui::ScrollArea::vertical()
                .max_height((height - 170.).max(160.))
                .show(ui, |ui| {
                    ui.label(result);
                });
        });
        if let Some((index, text)) = reverse {
            self.selected = index;
            self.source = text;
            self.requested = true;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires Prosodic and NLTK punkt_tab"]
    fn shakespeare() {
        let lines = scan(
            ("Shall I compare thee to a summer’s day?".into(), 0),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(lines[0].foot, "iambic");
        assert_eq!(lines[0].meter, "-+-+-+-+-+");
    }
    #[test]
    #[ignore = "requires local en_es model"]
    fn english_to_spanish() {
        let cancel = AtomicBool::new(false);
        let pack = list((), &cancel)
            .unwrap()
            .into_iter()
            .find(|p| p.source == "English" && p.target == "Spanish")
            .unwrap();
        let result = translate(("Hello world!".into(), pack.id), &cancel).unwrap();
        assert!(result.to_lowercase().contains("hola"));
    }
}
