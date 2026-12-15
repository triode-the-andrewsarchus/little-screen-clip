//! Audio configuration writes complete across tab switches and delayed close.
use super::*;
use crate::tools::{BackgroundJobs, Task};
use little_clip_core::config::AppConfig;

pub(super) struct Writer<T> {
    job: Option<Task<Result<T, String>>>,
    pub error: Option<String>,
}

impl<T> Default for Writer<T> {
    fn default() -> Self {
        Self {
            job: None,
            error: None,
        }
    }
}
impl<T: Send + 'static> Writer<T> {
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub fn start(
        &mut self,
        ctx: &egui::Context,
        save: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) {
        self.error = None;
        self.job = Some(Task::start_unbounded(BackgroundJobs::global(), move |_| {
            save()
        }));
        ctx.request_repaint();
    }

    pub fn poll(&mut self, ctx: &egui::Context) -> Option<T> {
        let job = self.job.as_ref()?;
        let Some(result) = job.poll() else {
            ctx.request_repaint_after(Duration::from_millis(25));
            return None;
        };
        self.job = None;
        match result.map_err(|e| e.to_string()).and_then(|v| v) {
            Ok(saved) => Some(saved),
            Err(e) => {
                self.error = Some(e);
                None
            }
        }
    }
}

type Routing = BTreeMap<String, String>;

impl Setup {
    fn routing_settings(&self) -> Routing {
        let mut data: Routing = LABELS
            .iter()
            .zip(&self.ports)
            .map(|(key, v)| (key.to_string(), v.clone()))
            .collect();
        data.insert("RATE".into(), self.rate.to_string());
        for (key, choice, labels) in [
            ("NAM", &self.amp, effects::AMPS),
            ("IR", &self.cab, effects::CABS),
        ] {
            let custom = choice.index == labels.len() - 1;
            data.insert(
                key.into(),
                if custom {
                    choice.file.clone()
                } else {
                    String::new()
                },
            );
            let bundled = if custom || choice.index == 0 {
                String::new()
            } else {
                labels[choice.index].label.to_owned()
            };
            data.insert(format!("{key}_PRESET"), bundled);
        }
        data
    }
}

impl State {
    pub(in crate::tools) fn poll_settings(&mut self, ctx: &egui::Context) -> bool {
        if let Some(saved) = self.routing_save.poll(ctx) {
            self.last_saved = Some(saved);
        }
        self.neck.poll_settings(ctx) || self.routing_save.busy()
    }

    pub(super) fn save_routing(&mut self, ui: &mut Ui) {
        let busy = self.routing_save.busy();
        let button = if busy { "Saving…" } else { "Save routing" };
        if ui
            .add_enabled(!busy, egui::Button::new(button))
            .on_hover_text(
                "Write port aliases, sample rate, NAM and cabinet selections to config.toml",
            )
            .clicked()
        {
            let data = self.setup.routing_settings();
            self.routing_save.start(ui.ctx(), move || {
                AppConfig::save_live_audio_routing(&data).map_err(|e| e.to_string())?;
                Ok(data)
            });
        }
        if let Some(error) = &self.routing_save.error {
            ui.colored_label(
                ui.visuals().error_fg_color,
                format!("Could not save routing · {error}"),
            );
        } else if !busy
            && self
                .last_saved
                .as_ref()
                .is_some_and(|s| *s == self.setup.routing_settings())
        {
            ui.weak("Saved to config.toml");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn routing_round_trip_clears_unused_ports_and_restores_all_effect_choices() {
        let mut first = Setup {
            rate: 96000,
            ..Default::default()
        };
        first.ports[5] = "USB:playback_FL".into();
        first.amp.index = 1;
        first.cab.index = effects::CABS.len() - 1;
        first.cab.file = "/tmp/cab.wav".into();
        let mut state = State::default();
        let saved = first.routing_settings();
        assert_eq!(saved["MIC2"], "");
        state.configure_routing(&saved);
        assert_eq!(state.setup.routing_settings(), saved);
        assert_eq!(state.setup.amp.index, 1);
        assert_eq!(state.setup.cab.file, first.cab.file);
    }
}
