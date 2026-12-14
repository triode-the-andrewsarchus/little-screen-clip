//! Keep the acquisition history per port and channel. MPE grouping is a view
//! over those lanes, so changing display modes also works on a frozen take.
use super::{History, Kind, Lane, decoder, plot};
use crate::tools::midi_monitor::{input, mode::Modes};
use egui::{RichText, Ui};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Display {
    Compact,
    Large,
    Meters { filtered: bool },
    Timing,
}
impl Display {
    fn compact(self) -> bool {
        matches!(self, Self::Compact | Self::Meters { .. })
    }
}

pub(super) struct Panel<'a> {
    pub inks: plot::Inks,
    pub history: &'a History,
    pub window: plot::Window,
    pub display: Display,
    pub focused: Option<&'a Lane>,
    pub height: f32,
    pub cursor: Option<f64>,
    pub clicked: Option<Lane>,
}
pub(super) struct Inputs<'a> {
    pub known: &'a BTreeMap<String, Arc<str>>,
    pub ports: &'a BTreeMap<String, Box<decoder::Port>>,
    pub filter: &'a mut String,
    pub modes: &'a mut Modes,
    pub channel: &'a mut Option<usize>,
}

fn grouped(mut lanes: Vec<&Lane>, merged: bool) -> Vec<Vec<&Lane>> {
    if !merged {
        return lanes.into_iter().map(|l| vec![l]).collect();
    }
    lanes.sort_by_key(|lane| lane.kind);
    lanes
        .chunk_by(|a, b| a.kind == b.kind)
        .map(<[_]>::to_vec)
        .collect()
}

// RPN 6 sends its member count as three separate controllers. Keep those
// lanes with the zone message, without folding ordinary NRPN or CC data.
fn split_setup<'a>(lanes: &mut Vec<&'a Lane>, zones: [u8; 2]) -> Vec<&'a Lane> {
    let mut setup = Vec::new();
    for (ch, size) in [(Some(0), zones[0]), (Some(15), zones[1])] {
        if size == 0
            || !lanes
                .iter()
                .any(|l| l.ch == ch && l.kind == Kind::Parameter(false, 6))
        {
            continue;
        }
        let shared = lanes.iter().any(|l| {
            l.ch == ch
                && matches!(l.kind, Kind::Parameter(..))
                && l.kind != Kind::Parameter(false, 6)
        });
        lanes.retain(|l| {
            let control = matches!(l.kind, Kind::Cc(6 | 38 | 100 | 101) | Kind::Pair(6));
            let fold = l.ch == ch && (l.kind == Kind::Parameter(false, 6) || control && !shared);
            if fold {
                setup.push(*l);
            }
            !fold
        });
    }
    setup
}

impl Panel<'_> {
    pub fn render(
        &mut self,
        ui: &mut Ui,
        sources: BTreeMap<&str, Vec<&Lane>>,
        mut inputs: Inputs<'_>,
    ) {
        let columns = if self.focused.is_some() || self.display == Display::Timing {
            1
        } else {
            let width = if self.display.compact() { 282. } else { 355. };
            (ui.available_width() / width).floor().max(1.) as usize
        }
        .min(sources.len());
        egui::ScrollArea::vertical()
            .id_salt(("midi-scopes", self.display, self.focused.is_some()))
            .show(ui, |ui| {
                ui.columns(columns, |columns| {
                    for (index, (source, lanes)) in sources.into_iter().enumerate() {
                        if self.focused.is_some_and(|l| l.source.as_ref() != source) {
                            continue;
                        }
                        let col = &mut columns[index % columns.len()];
                        col.push_id(source, |ui| self.device(ui, source, lanes, &mut inputs));
                    }
                });
            });
    }

    /// The per-port mode is selected before grouping, including for frozen views.
    fn header(&self, ui: &mut Ui, source: &str, zones: [u8; 2], inputs: &mut Inputs<'_>) -> bool {
        let title = inputs.known.get(source).map_or(source, |n| n.as_ref());
        let port = inputs.ports.get(source).map(Box::as_ref);
        let mut merged = false;
        if self.display.compact() {
            ui.spacing_mut().item_spacing.y = 3.;
            ui.spacing_mut().interact_size.y = 27.;
        }
        ui.horizontal(|ui| {
            let reserved = if self.display == Display::Timing {
                0.
            } else {
                128.
            };
            let width = (ui.available_width() - reserved).clamp(60., 420.);
            let name = crate::tools::view::aligned(
                ui,
                width,
                28.,
                egui::Label::new(
                    RichText::new(input::caption(source, title))
                        .strong()
                        .size(16.),
                )
                .truncate()
                .sense(egui::Sense::click()),
            );
            if name
                .on_hover_text(format!(
                    "{title} · {source}\nClick to isolate or show all inputs"
                ))
                .clicked()
            {
                *inputs.channel = None;
                *inputs.filter = if inputs.filter == source {
                    String::new()
                } else {
                    source.to_owned()
                };
            }
            if self.display != Display::Timing {
                merged = inputs.modes.select(ui, source, title, zones);
            }
        });
        if !matches!(self.display, Display::Meters { .. })
            && let Some(p) = port
            && let Some(bpm) = p.bpm
        {
            ui.horizontal_wrapped(|ui| {
                ui.strong(if p.playing { "Play" } else { "Stop" });
                ui.monospace(format!("{bpm:.2} BPM"));
                ui.weak(format!(
                    "{} + {}/24  {}",
                    p.ticks / 24,
                    p.ticks % 24,
                    p.timecode
                ));
            });
        }
        merged
    }

    fn device(
        &mut self,
        ui: &mut Ui,
        source: &str,
        mut lanes: Vec<&Lane>,
        inputs: &mut Inputs<'_>,
    ) {
        let top = ui.cursor().top();
        let zones = self.history.zones.get(source).copied().unwrap_or_default();
        let merged = self.header(ui, source, zones, inputs);
        let setup = if merged
            && matches!(
                self.display,
                Display::Compact | Display::Meters { filtered: false }
            ) {
            split_setup(&mut lanes, zones)
        } else {
            Vec::new()
        };
        if merged && let Some(ch) = self.voice_legend(ui, source, &lanes) {
            *inputs.filter = source.to_owned();
            *inputs.channel = Some(ch);
            self.clicked = None;
        }
        let groups = grouped(lanes, merged);
        let remaining = self.height - (ui.cursor().top() - top);
        self.overview(ui, &groups, merged, remaining);
        if !setup.is_empty() {
            let title = match zones {
                [lo, 0] => format!("Lower MPE zone · {lo} members"),
                [0, hi] => format!("Upper MPE zone · {hi} members"),
                [lo, hi] => format!("MPE zones · lower ({lo}), upper ({hi})"),
            };
            egui::CollapsingHeader::new(title)
                .id_salt("mpe-setup")
                .show(ui, |ui| {
                    self.graphs(ui, &grouped(setup, false), false, remaining);
                });
        }
        ui.add_space(7.);
    }

    fn overview(&mut self, ui: &mut Ui, groups: &[Vec<&Lane>], merged: bool, remaining: f32) {
        // A solo controller can have dozens of CCs. Fill down the available
        // height before wrapping into another column, repeating channel labels.
        let columns = (ui.available_width() / 300.).floor() as usize;
        if !self.display.compact() || columns < 2 || groups.is_empty() {
            self.graphs(ui, groups, merged, remaining);
            return;
        }
        let per_column = ((remaining - 60.) / 35.).max(4.) as usize;
        let rows = per_column.max(groups.len().div_ceil(columns));
        let used = groups.len().div_ceil(rows);
        ui.columns(used, |cols| {
            for (ui, group) in cols.iter_mut().zip(groups.chunks(rows)) {
                self.graphs(ui, group, merged, remaining);
            }
        });
    }

    fn voice_legend(&self, ui: &mut Ui, source: &str, lanes: &[&Lane]) -> Option<usize> {
        let members: std::collections::BTreeSet<_> = lanes
            .iter()
            .filter(|l| l.kind == Kind::Keys || matches!(self.display, Display::Meters { .. }))
            .filter_map(|l| l.ch)
            .collect();
        if members.len() <= 1 {
            return None;
        }
        let when = self.window.cursor.unwrap_or(self.window.end);
        let mut keys = [None; 16];
        for n in self.history.notes.iter().filter(|n| {
            n.source.as_ref() == source && n.start <= when && n.stop.is_none_or(|t| t > when)
        }) {
            keys[n.ch] = Some(n.key);
        }
        let w = (ui.available_width() / members.len() as f32).min(92.);
        let mut chosen = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            for ch in members {
                let ink = self.inks.voices[ch];
                let note = keys[ch].map(decoder::note).unwrap_or_else(|| "—".into());
                let caption = if w > 68. {
                    format!("Ch {} {note}", ch + 1)
                } else if w > 44. {
                    format!("{} {note}", ch + 1)
                } else {
                    (ch + 1).to_string()
                };
                let text = RichText::new(caption).monospace().size(12.).color(ink);
                let label = egui::Label::new(text)
                    .sense(egui::Sense::click())
                    .truncate();
                if ui
                    .add_sized([w, 20.], label)
                    .on_hover_text(format!("Inspect channel {} · {note}", ch + 1))
                    .clicked()
                {
                    chosen = Some(ch);
                }
            }
        });
        chosen
    }

    fn graphs(&mut self, ui: &mut Ui, groups: &[Vec<&Lane>], merged: bool, remaining: f32) {
        let mut channel = None;
        let mut headings = 0;
        for group in groups {
            if self.focused.is_some_and(|f| !group.contains(&f)) {
                continue;
            }
            let lane = group[0];
            if !merged
                && lane.ch != channel
                && let Some(ch) = lane.ch
            {
                channel = lane.ch;
                headings += 1;
                ui.label(
                    RichText::new(format!("Ch {}", ch + 1))
                        .monospace()
                        .size(12.5)
                        .weak(),
                );
            }
            let graph = plot::Graph {
                inks: &self.inks,
                history: self.history,
                lane,
                peers: &group[1..],
                merged,
                window: self.window,
                compact: self.display.compact(),
            };
            let response = if matches!(self.display, Display::Meters { .. }) {
                graph.meter(ui)
            } else {
                if self.display == Display::Timing {
                    graph.clock_summary(ui);
                }
                let height = self.graph_height(lane.kind, remaining, groups.len(), headings);
                let response = graph.render(ui, height);
                if let Some(t) = graph.hover(&response) {
                    self.cursor = Some(t);
                }
                response
            };
            if response.clicked() {
                self.clicked = Some(lane.clone());
            }
        }
    }

    fn graph_height(&self, kind: Kind, room: f32, count: usize, headings: usize) -> f32 {
        if self.focused.is_some() {
            (room
                - if self.display == Display::Timing {
                    60.
                } else {
                    headings as f32 * 25. + 4.
                })
            .max(160.)
        } else if self.display == Display::Timing {
            (room - 52.).clamp(108., 295.)
        } else if self.display.compact() {
            if kind == Kind::Keys { 62. } else { 32. }
        } else {
            (room / count as f32 - 10.).clamp(72., 148.)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::midi_monitor::State;

    #[test]
    fn grouping_and_folding_are_reversible_views_of_each_inputs_own_lanes() {
        let mut state = State::default();
        state.example();
        let history = &state.scope.history;
        let inputs = history.by_device("", None, false);
        let keys = inputs["example 0"].clone();
        let mut lanes = keys.clone();
        let setup = split_setup(&mut lanes, [3, 0]);
        assert_eq!(setup.len(), 4);
        let overview = grouped(lanes, true);
        assert_eq!(overview.len(), 5);
        assert_eq!(overview[0][0].kind, Kind::Keys);
        for group in &overview {
            let channels: Vec<_> = group.iter().map(|l| l.ch).collect();
            assert_eq!(channels, [Some(1), Some(2), Some(3)]);
            assert!(group.iter().all(|l| l.source.as_ref() == "example 0"));
        }
        assert_eq!(grouped(keys, false).len(), 19);
        assert_eq!(inputs["example 1"].len(), 4);
        let solo = history.by_device("example 0", Some(2), false);
        assert_eq!(solo.len(), 1);
        assert_eq!(solo["example 0"].len(), 5);
    }

    #[test]
    fn zone_setup_does_not_swallow_other_parameter_data() {
        let controls = [
            Kind::Cc(6),
            Kind::Parameter(true, 134),
            Kind::Parameter(false, 6),
        ]
        .map(|kind| Lane {
            source: "a".into(),
            ch: Some(15),
            kind,
        });
        let mut lanes = controls.iter().collect();
        let setup = split_setup(&mut lanes, [0, 5]);
        assert_eq!(setup.len(), 1);
        assert_eq!(lanes.len(), 2);
        assert_eq!(lanes[0].kind, Kind::Cc(6));
    }
}
