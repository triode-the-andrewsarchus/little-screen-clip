//! The path shown here is derived from the same assignments and bypass
//! switches as the mixer. The recorder always takes the master before monitor.
use super::*;
use egui::Pos2;

impl State {
    pub(super) fn flow(&mut self, ui: &mut Ui, height: f32, wide: bool) {
        let top = ui.cursor().top();
        if wide {
            ui.strong("Signal path");
        } else {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.scope_open, false, "Signal path");
                ui.selectable_value(&mut self.scope_open, true, "Waveform");
            });
        }
        let h = (height - (ui.cursor().top() - top)).max(54.);
        if !wide && self.scope_open {
            waveform(ui, &self.meter.phase, h);
            return;
        }
        let (r, _) = graph(ui, h);
        let nodes = self.path();
        let step = r.width() / (nodes.len() + 1) as f32;
        let width = (step - 17.).clamp(42., 112.);
        let center = |i: usize| pos2(r.left() + (i as f32 + 0.5) * step, r.center().y);
        let mut prev = None;
        for (i, (name, color)) in nodes.iter().enumerate() {
            let patch = node(ui, center(i), width, name, *color);
            if let Some(from) = prev {
                connection(ui, from, patch.left_center());
            }
            prev = Some(patch.right_center());
        }
        let master = center(nodes.len() - 1) + vec2(width / 2., 0.);
        for (offset, name, ink) in [
            (
                -1.,
                "WAV",
                if self.recording.is_some() {
                    Color32::LIGHT_RED
                } else {
                    ui.visuals().text_color()
                },
            ),
            (
                1.,
                if self.signal.monitor {
                    "Monitor"
                } else {
                    "Muted"
                },
                if self.signal.monitor {
                    AQUA
                } else {
                    ui.visuals().weak_text_color()
                },
            ),
        ] {
            let pos = center(nodes.len()) + vec2(0., offset * (h * 0.24).min(26.));
            let dest = node(ui, pos, width, name, ink);
            connection(ui, master, dest.left_center());
        }
    }
    fn path(&self) -> Vec<(&'static str, Color32)> {
        let mut stages = Vec::with_capacity(6);
        let s = &self.setup;
        match s.route {
            Route::Mic => {
                let label = match (s.assigned(0), s.assigned(1)) {
                    (true, true) => "Mic 1 + 2",
                    (true, false) => "Mic 1",
                    (false, true) => "Mic 2",
                    _ => "No mic",
                };
                stages.push((label, BLUE));
                if s.stereo_mics() && self.signal.matching {
                    stages.push(("Match", AQUA));
                }
            }
            Route::Instrument => {
                stages.push((if s.assigned(2) { "DI" } else { "No DI" }, BLUE));
                if s.hardware_fx() && !self.signal.fx_bypass {
                    stages.push(("Pedals", GOLD));
                }
                if self.signal.comp.enabled {
                    stages.push(("Comp", AQUA));
                }
                if s.amp.index > 0 && !self.signal.amp_bypass {
                    stages.push(("Amp", rig::VIOLET));
                }
                if s.cab.index > 0 && !self.signal.cab_bypass && self.signal.cab_mix > 0. {
                    stages.push(("Cab", rig::VIOLET));
                }
            }
            Route::Tone => stages.push(("Tone", BLUE)),
        }
        stages.push(("Master", AQUA));
        stages
    }
}
fn node(ui: &Ui, pos: Pos2, width: f32, name: &str, ink: Color32) -> Rect {
    let r = Rect::from_center_size(pos, vec2(width, 21.));
    let p = ui.painter();
    let text = trace_color(ui, ink);
    p.rect_filled(r, 4., plot_bg(ui).lerp_to_gamma(text, 0.14));
    p.text(
        pos,
        Align2::CENTER_CENTER,
        name,
        FontId::proportional(13.),
        text,
    );
    r
}
fn connection(ui: &Ui, start: Pos2, end: Pos2) {
    let p = ui.painter();
    let x = egui::lerp(start.x..=end.x, 0.4);
    let line = Stroke::new(1.4, ui.visuals().weak_text_color());
    p.add(egui::Shape::line(
        vec![start, pos2(x, start.y), pos2(x, end.y), end],
        line,
    ));
    for sign in [-1., 1.] {
        p.line_segment([end, end + vec2(-4., sign * 3.)], line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signal_path_tracks_inserts_bypass_and_dual_mic_matching() {
        let mut rig = State::default();
        rig.setup.ports = LABELS.map(String::from);
        rig.setup.amp.index = 1;
        rig.setup.cab.index = 1;
        rig.setup.route = Route::Instrument;
        let labels = |rig: &State| rig.path().into_iter().map(|s| s.0).collect::<Vec<_>>();
        assert_eq!(labels(&rig), ["DI", "Pedals", "Amp", "Cab", "Master"]);
        rig.signal.comp.enabled = true;
        assert_eq!(
            labels(&rig),
            ["DI", "Pedals", "Comp", "Amp", "Cab", "Master"]
        );
        rig.signal.comp.enabled = false;
        rig.signal.fx_bypass = true;
        rig.signal.amp_bypass = true;
        assert_eq!(labels(&rig), ["DI", "Cab", "Master"]);
        rig.signal.cab_mix = 0.;
        assert_eq!(labels(&rig), ["DI", "Master"]);
        rig.setup.route = Route::Mic;
        rig.signal.matching = true;
        assert_eq!(labels(&rig), ["Mic 1 + 2", "Match", "Master"]);
        rig.setup.ports[0].clear();
        assert_eq!(labels(&rig), ["Mic 2", "Master"]);
    }
}
