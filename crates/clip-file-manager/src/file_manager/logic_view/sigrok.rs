mod provider;

use super::{event_list, protocols::Source};
use crate::file_manager::read_job::{self, Job};
use crate::file_manager::signal_view::{lane_range::Scope, timeline};
use egui::{Context, Ui};
use little_clip_core::{
    BackgroundJobs,
    engineering::{
        analysis::Clock,
        logic::Lane,
        waveforms::{display_axis_value, display_value},
    },
};
use provider::{Catalog, Decoder, Output, Pin, Request};
use std::{collections::BTreeMap, ops::Range, sync::LazyLock, time::Duration};

static JOBS: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::shared(little_clip_core::jobs::Pool::External, 1, 2));
const DEADLINE: Duration = Duration::from_secs(24);

type Pending<T> = Option<Job<T>>;

#[derive(Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(in crate::file_manager) struct Settings {
    active: bool,
    decoder: Option<String>,
    pins: BTreeMap<String, usize>,
    rate: String,
}

impl Settings {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn analysis_edits(mut self) -> Self {
        self.active = false;
        self
    }

    fn mapped_pins<'a>(
        &'a self,
        decoder: &'a Decoder,
    ) -> impl Iterator<Item = (&'a Pin, Option<usize>)> {
        decoder
            .pins
            .iter()
            .map(|pin| (pin, self.pins.get(&pin.id).copied()))
    }
}

#[derive(Default)]
pub(in crate::file_manager) struct Panel {
    settings: Settings,
    catalog: Option<Result<Catalog, String>>,
    probe: Pending<Catalog>,
    decode: Pending<Output>,
    output: Option<Result<Output, String>>,
    decoder_search: String,
    picked: Option<usize>,
    followed: Option<usize>,
    origin: Option<View>,
}

pub(in crate::file_manager) struct View {
    pub span: Range<f64>,
    pub selection: Option<Range<f64>>,
    pub selection_scope: Scope<usize>,
    pub cursor: Option<f64>,
}

impl Panel {
    pub fn active(&self) -> bool {
        self.settings.active
    }

    pub fn settings(&self) -> Settings {
        self.settings.clone()
    }

    pub fn restore(&mut self, mut settings: Settings, lanes: usize) {
        self.close();
        settings.pins.retain(|_, lane| *lane < lanes);
        self.settings = settings;
    }

    pub fn open(&mut self, ctx: &Context) {
        self.settings.active = true;
        if self.catalog.is_none() && self.probe.is_none() {
            self.probe = Some(read_job::start(&JOBS, ctx, DEADLINE, provider::catalog));
            ctx.request_repaint();
        }
    }

    pub fn close(&mut self) -> Option<View> {
        self.settings.active = false;
        self.probe = None;
        self.invalidate()
    }

    pub fn invalidate(&mut self) -> Option<View> {
        self.decode = None;
        self.output = None;
        self.picked = None;
        self.followed = None;
        self.origin.take()
    }

    pub fn channels(&self) -> impl Iterator<Item = usize> + '_ {
        let catalog = self
            .catalog
            .as_ref()
            .and_then(|result| result.as_ref().ok());
        catalog
            .and_then(|catalog| catalog.decoder(self.settings.decoder.as_deref()))
            .into_iter()
            .flat_map(|decoder| self.settings.mapped_pins(decoder))
            .filter_map(|(_, lane)| lane)
    }

    pub fn controls(
        &mut self,
        ui: &mut Ui,
        lanes: &[Lane],
        source: impl FnOnce() -> Source,
        span: &Range<f64>,
        selection: Option<&Range<f64>>,
    ) {
        self.open(ui.ctx());
        deliver(ui.ctx(), &mut self.probe, &mut self.catalog);
        deliver(ui.ctx(), &mut self.decode, &mut self.output);
        let catalog = match catalog_controls(ui, self.catalog.as_ref()) {
            Ok(Some(catalog)) => catalog,
            Ok(None) => return,
            Err(()) => {
                self.catalog = None;
                self.open(ui.ctx());
                return;
            }
        };
        if self.origin.is_some() {
            return;
        }
        let changed = decoder_choice(
            ui,
            catalog,
            &mut self.settings.decoder,
            &mut self.decoder_search,
        );
        let Some(decoder) = catalog.decoder(self.settings.decoder.as_deref()) else {
            if self.settings.decoder.is_some() {
                ui.weak("The saved decoder is unavailable in this Sigrok catalog.");
            }
            return;
        };
        if changed {
            self.settings.pins.clear();
        }
        if decoder.defaults {
            ui.weak("Using decoder defaults");
        }
        let wiring_changed = pin_choices(ui, decoder, &mut self.settings.pins, lanes);
        let mapped = self
            .settings
            .mapped_pins(decoder)
            .all(|(pin, lane)| !pin.required || lane.is_some());
        let native = provider::native_clock(
            lanes,
            self.settings
                .mapped_pins(decoder)
                .filter_map(|(_, lane)| lane),
        );
        let (rate_changed, requested, cancelled) = decode_controls(
            ui,
            native,
            &mut self.settings.rate,
            mapped,
            selection.is_some(),
            self.decode.is_some(),
        );
        if changed || wiring_changed || rate_changed || requested {
            self.decode = None;
            self.output = None;
            self.picked = None;
            self.followed = None;
        }
        if cancelled {
            self.decode = None;
        }
        if requested {
            let request = Request {
                id: decoder.id.clone(),
                version: catalog.version.clone(),
                pins: self
                    .settings
                    .mapped_pins(decoder)
                    .map(|(pin, lane)| (pin.id.clone(), lane))
                    .collect(),
                range: selection.unwrap_or(span).clone(),
                grid_hz: provider::parse_rate(&self.settings.rate),
            };
            let source = source();
            let lanes = lanes.to_vec();
            self.decode = Some(read_job::start(&JOBS, ui.ctx(), DEADLINE, move |cancel| {
                provider::decode(&source, &lanes, request, cancel)
            }));
            ui.ctx().request_repaint();
        }
    }

    pub fn return_controls(&mut self, ui: &mut Ui) -> Option<View> {
        if self.origin.is_some()
            && ui
                .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Back to decoded window"))
                .clicked()
        {
            return self.origin.take();
        }
        None
    }

    pub fn table(&mut self, ui: &mut Ui, clock: Clock) -> Option<(Range<f64>, f64)> {
        clip_ui::ui_ext::loading_icon_slot(
            ui,
            ui.scope_id().with("decoding"),
            self.decode.is_some(),
            "Decoding selected samples…",
        );
        let output = match self.output.as_ref()? {
            Ok(output) => output,
            Err(error) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
                return None;
            }
        };
        let step = 1.0 / output.rate as f64;
        let timestamp =
            |time| display_axis_value(clock.to_workspace(time), step * clock.scale(), "s");
        let parts = coverage(output);
        ui.horizontal_wrapped(|ui| {
            ui.weak(format!(
                "{}–{} · {}",
                timestamp(output.range.start),
                timestamp(output.range.end),
                parts.join(" · "),
            ));
        });
        if output.annotations.is_empty() {
            ui.weak("No annotations in the decoded samples");
            return None;
        }
        let row = event_list(
            ui,
            ("sigrok-annotation-rows", "Sigrok annotation"),
            &mut self.followed,
            self.picked,
            output.annotations.len(),
            |index| {
                let event = &output.annotations[index];
                (timestamp(event.time.start), event.text.clone())
            },
        )?;
        self.picked = Some(row);
        Some((output.annotations[row].time.clone(), step))
    }

    pub fn visit(
        &mut self,
        origin: View,
        time: &Range<f64>,
        domain: &Range<f64>,
        step: f64,
    ) -> Range<f64> {
        self.origin.get_or_insert(origin);
        let padding = ((time.end - time.start) * 0.18).max(step * 2.0);
        timeline::fit(domain, time.start - padding..time.end + padding, step)
    }
}

fn catalog_controls<'a>(
    ui: &mut Ui,
    status: Option<&'a Result<Catalog, String>>,
) -> Result<Option<&'a Catalog>, ()> {
    let detail = match status {
        Some(Ok(catalog)) if !catalog.decoders.is_empty() => return Ok(Some(catalog)),
        Some(Ok(_)) => "No supported logic decoders were found in the installed catalog.",
        Some(Err(error)) => error,
        None => {
            ui.weak("Finding installed Sigrok decoders…");
            return Ok(None);
        }
    };
    let retry = ui
        .horizontal_wrapped(|ui| {
            ui.label(detail);
            ui.add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Retry"))
                .clicked()
        })
        .inner;
    if retry { Err(()) } else { Ok(None) }
}

fn decoder_choice(
    ui: &mut Ui,
    catalog: &Catalog,
    selected: &mut Option<String>,
    search: &mut String,
) -> bool {
    let title = catalog
        .decoder(selected.as_deref())
        .map(|entry| entry.name.as_str())
        .or(selected.as_deref())
        .unwrap_or("Sigrok decoder");
    egui::ComboBox::from_id_salt("sigrok-decoder")
        .selected_text(title)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            ui.add(egui::TextEdit::singleline(search).hint_text("Search decoders"));
            let query = search.trim().to_lowercase();
            let mut changed = false;
            for decoder in &catalog.decoders {
                if decoder.name.to_lowercase().contains(&query)
                    || decoder.id.to_lowercase().contains(&query)
                {
                    let current = selected.as_deref() == Some(decoder.id.as_str());
                    if ui.selectable_label(current, &decoder.name).clicked() && !current {
                        *selected = Some(decoder.id.clone());
                        changed = true;
                        ui.close();
                    }
                }
            }
            if catalog.omitted > 0 {
                ui.weak(format!(
                    "{} decoders omitted by the catalog limit",
                    catalog.omitted
                ));
            }
            changed
        })
        .inner
        .unwrap_or_default()
}

fn decode_controls(
    ui: &mut Ui,
    native: Option<(u64, f64)>,
    grid_hz: &mut String,
    mapped: bool,
    has_selection: bool,
    running: bool,
) -> (bool, bool, bool) {
    ui.horizontal_wrapped(|ui| {
        let changed = if let Some((rate, _)) = native {
            ui.weak(format!(
                "Recorded clock · {}",
                display_value(rate as f64, "Hz")
            ));
            false
        } else {
            ui.label("Sample grid (Hz)");
            ui.add(
                egui::TextEdit::singleline(grid_hz)
                    .desired_width(85.0)
                    .char_limit(11),
            )
            .on_hover_text(
                "Choose a sampling rate for timestamped or differently clocked channels.",
            )
            .changed()
        };
        let label = if has_selection {
            "Decode selection"
        } else {
            "Decode visible window"
        };
        let enabled = mapped && (native.is_some() || provider::parse_rate(grid_hz).is_some());
        let requested = ui
            .add_enabled(enabled, egui::Button::new(label))
            .on_disabled_hover_text("Map the required pins and provide a sample grid if needed.")
            .clicked();
        let cancelled = running
            && ui
                .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Cancel decode"))
                .clicked();
        (changed, requested, cancelled)
    })
    .inner
}

fn coverage(output: &Output) -> Vec<String> {
    let source = if output.resampled {
        "Sample grid"
    } else {
        "Recorded clock"
    };
    let mut parts = vec![format!(
        "{source} {}",
        display_value(output.rate as f64, "Hz")
    )];
    if output.partial {
        parts.push("Partial window".into());
    }
    if output.off_grid > 0 {
        parts.push(format!(
            "{} off-grid transitions rounded forward",
            output.off_grid
        ));
    }
    if output.gaps > 0 {
        parts.push(format!("{} samples omitted at gaps", output.gaps));
    }
    if output.omitted > 0 {
        parts.push(format!("{} annotations omitted", output.omitted));
    }
    parts
}

fn deliver<T: Send + 'static>(
    ctx: &Context,
    job: &mut Pending<T>,
    target: &mut Option<Result<T, String>>,
) {
    if let Some(result) = read_job::poll_waiting(ctx, job, Duration::from_millis(40)) {
        *target = Some(result);
    }
}

fn choice<'a>(
    ui: &mut Ui,
    id: &str,
    label: &str,
    selected: &mut Option<usize>,
    entries: impl Iterator<Item = &'a str> + Clone,
) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .selected_text(
            selected
                .and_then(|index| entries.clone().nth(index))
                .unwrap_or(label),
        )
        .show_ui(ui, |ui| {
            for (index, text) in entries.enumerate() {
                changed |= ui.selectable_value(selected, Some(index), text).changed();
            }
        });
    changed
}

fn pin_choices(
    ui: &mut Ui,
    decoder: &Decoder,
    pins: &mut BTreeMap<String, usize>,
    lanes: &[Lane],
) -> bool {
    ui.horizontal_wrapped(|ui| {
        let mut changed = false;
        for pin in &decoder.pins {
            let label = if pin.required {
                pin.name.clone()
            } else {
                format!("{} (optional)", pin.name)
            };
            ui.label(&label);
            let mut lane = pins.get(&pin.id).copied();
            let edited = ui
                .push_id(("sigrok-pin", &pin.id), |ui| {
                    let items = lanes.iter().map(|lane| lane.name.as_str());
                    let picked = choice(ui, "lane", "Unmapped", &mut lane, items);
                    if !pin.required
                        && lane.is_some()
                        && ui
                            .add(
                                clip_ui::buttons::ButtonRole::Secondary
                                    .for_ui(ui, "Clear")
                                    .small(),
                            )
                            .clicked()
                    {
                        lane = None;
                        true
                    } else {
                        picked
                    }
                })
                .inner;
            if edited {
                if let Some(lane) = lane {
                    pins.insert(pin.id.clone(), lane);
                } else {
                    pins.remove(&pin.id);
                }
                changed = true;
            }
        }
        changed
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restored_pin_assignments_follow_pin_ids_in_the_installed_catalog() {
        let pin = |id: &str| Pin {
            id: id.into(),
            name: id.into(),
            required: true,
        };
        let mut panel = Panel::default();
        let saved = Settings {
            active: true,
            decoder: Some("spi".into()),
            pins: BTreeMap::from([("clk".into(), 1), ("mosi".into(), 3), ("cs".into(), 8)]),
            rate: "2000000".into(),
        };
        panel.restore(saved, 4);
        panel.catalog = Some(Ok(Catalog {
            version: "test".into(),
            decoders: vec![
                Decoder {
                    id: "uart".into(),
                    name: "UART".into(),
                    pins: vec![pin("rx")],
                    defaults: true,
                },
                Decoder {
                    id: "spi".into(),
                    name: "SPI".into(),
                    pins: vec![pin("mosi"), pin("clk"), pin("cs")],
                    defaults: true,
                },
            ],
            omitted: 0,
        }));
        assert_eq!(panel.channels().collect::<Vec<_>>(), [3, 1]);
        assert!(!panel.settings().pins.contains_key("cs"));
        assert!(panel.active());
    }
}
