//! Direct handles share the same filter settings as numeric entry and modulation.
mod canvas;
mod fit;
mod plot;
use super::{
    Ink, Scene,
    controls::{Controls, knob},
    monitor::AnalyzerView,
};
use clip_timeline::{
    Tuning,
    effects::modulation::Target::{self, *},
    equalizer::{Band, Channel, Dynamics, Equalizer, MAX_BANDS, Phase, Shape},
};
use egui::{ComboBox, DragValue, Ui};

const SHAPES: [(Shape, &str); 10] = [
    (Shape::Bell, "Bell"),
    (Shape::LowShelf, "Low shelf"),
    (Shape::HighShelf, "High shelf"),
    (Shape::LowCut, "Low cut"),
    (Shape::HighCut, "High cut"),
    (Shape::Notch, "Notch"),
    (Shape::BandPass, "Band pass"),
    (Shape::Tilt, "Tilt"),
    (Shape::FlatTilt, "Flat tilt"),
    (Shape::AllPass, "All pass"),
];

fn title(shape: Shape) -> &'static str {
    SHAPES.iter().find(|(s, _)| *s == shape).unwrap().1
}

pub(super) struct Graph {
    selection: Selection,
    drag: Option<canvas::Gesture>,
    range: f32,
    show: [bool; 3],
    snap: bool,
    sketch: bool,
    fit: fit::Match,
}

impl Default for Graph {
    fn default() -> Self {
        Self {
            selection: Selection::default(),
            drag: None,
            range: 12.,
            show: [true, true, true],
            snap: false,
            sketch: false,
            fit: Default::default(),
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Selection {
    primary: usize,
    mask: u32,
}
impl Selection {
    fn only(&mut self, i: usize) {
        self.primary = i;
        self.mask = 1 << i;
    }
    fn select(&mut self, i: usize, extend: bool) {
        if extend {
            self.mask ^= 1 << i;
            if self.mask == 0 {
                self.only(i);
            } else if self.has(i) {
                self.primary = i;
            } else {
                self.primary = self.mask.trailing_zeros() as usize;
            }
        } else {
            self.only(i);
        }
    }
    fn has(self, i: usize) -> bool {
        self.mask & (1 << i) != 0
    }
    fn clamp(&mut self, len: usize) {
        self.mask &= u32::MAX
            .checked_shr(MAX_BANDS.saturating_sub(len) as u32)
            .unwrap_or(0);
        if len > 0 && !self.has(self.primary) {
            self.only(self.primary.min(len - 1));
        }
    }
    fn remove(&mut self, len: usize) -> Vec<usize> {
        let gone = (0..len).rev().filter(|&i| self.has(i)).collect();
        self.only(self.primary.saturating_sub(1));
        gone
    }
}

impl Graph {
    pub fn reset(&mut self) {
        self.selection = Selection::default();
        self.drag = None;
        self.sketch = false;
        self.range = 0.;
        self.fit.cancel();
    }

    pub fn panel(
        &mut self,
        ui: &mut Ui,
        scene: Scene<'_>,
        eq: &mut Equalizer,
        c: &mut Controls<'_>,
        view: &mut AnalyzerView,
    ) -> Vec<usize> {
        if self.range == 0. {
            let span = eq
                .bands
                .iter()
                .map(|b| b.gain_db.abs())
                .fold(0f32, f32::max);
            self.range = [12., 18., 24., 48.]
                .into_iter()
                .find(|v| *v > span)
                .unwrap_or(48.);
        }
        self.selection.clamp(eq.bands.len());
        self.toolbar(ui, scene, eq, c, view);
        // Keep the axes fixed throughout a drag, even when it creates a band.
        let reserve = 184.;
        let height = (ui.available_height() - reserve).clamp(160., 900.);
        let mut remove = self.canvas(ui, scene, eq, c, &view.live, height);
        if let Some(fitted) = self.fit.controls(ui, eq.bands.len())
            && !fitted.is_empty()
        {
            self.selection.only(eq.bands.len());
            eq.bands.extend(fitted);
        }
        if let Some(band) = eq.bands.get_mut(self.selection.primary) {
            ui.add_space(2.);
            remove |= self.edit_band(ui, band, c, eq.phase, scene.project.rate);
        } else {
            ui.label(
                "Double-click to place a band, or sketch the correction directly on the graph.",
            );
        }
        ui.separator();
        output(ui, eq, c, scene.project.rate);
        if remove {
            self.selection.remove(eq.bands.len())
        } else {
            vec![]
        }
    }

    fn toolbar(
        &mut self,
        ui: &mut Ui,
        scene: Scene<'_>,
        eq: &mut Equalizer,
        c: &Controls<'_>,
        view: &mut AnalyzerView,
    ) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(eq.bands.len() < MAX_BANDS, egui::Button::new("+ Band"))
                .clicked()
            {
                self.selection.only(eq.bands.len());
                eq.bands.push(Band::new(
                    Shape::Bell,
                    (scene.project.rate as f32 * 0.125).min(1000.),
                    0.,
                ));
            }
            ui.add_enabled_ui(c.mapping.is_none() && eq.bands.len() < MAX_BANDS, |ui| {
                ui.toggle_value(&mut self.sketch, "Sketch").on_hover_text(
                    "Draw a gain change. Fit it to editable bands and review before adding.",
                );
            });
            if c.mapping.is_some() {
                self.sketch = false;
            }
            ui.toggle_value(&mut self.snap, "Tune")
                .on_hover_text("Snap to this track’s tuned keys, including Scala tunings");
            ComboBox::from_id_salt("scale")
                .width(68.)
                .selected_text(format!("±{} dB", self.range))
                .show_ui(ui, |ui| {
                    for v in [3., 6., 12., 18., 24., 48.] {
                        ui.selectable_value(&mut self.range, v, format!("±{v} dB"));
                    }
                });
            ui.separator();
            for (i, name) in ["In", "Out", "Key"].into_iter().enumerate() {
                if i < 2 || scene.rack.key.is_some() {
                    let color = plot::trace_color(scene.ink, i);
                    let on = self.show[i];
                    let label =
                        egui::RichText::new(name).color(if on { color } else { scene.ink.dim });
                    let button =
                        egui::Button::new(label)
                            .fill(scene.ink.canvas)
                            .stroke(egui::Stroke::new(
                                1.,
                                if on { color } else { scene.ink.canvas },
                            ));
                    if ui.add(button).clicked() {
                        self.show[i] = !on;
                    }
                }
            }
            ui.toggle_value(&mut view.frozen, "Freeze");
            self.fit.menu(ui, scene, &view.live);
        });
    }

    fn edit_band(
        &mut self,
        ui: &mut Ui,
        b: &mut Band,
        c: &mut Controls<'_>,
        phase: Phase,
        rate: u32,
    ) -> bool {
        let i = self.selection.primary;
        let mut remove = false;
        ui.horizontal_wrapped(|ui| {
            let n = self.selection.mask.count_ones();
            let label = if n > 1 {
                format!("{n} bands")
            } else {
                format!("{:02}", i + 1)
            };
            let color = if b.enabled {
                c.ink.track(i, None)
            } else {
                c.ink.dim
            };
            let button = egui::Button::new(egui::RichText::new(label).color(color))
                .fill(c.ink.canvas)
                .stroke(egui::Stroke::new(1., color));
            if ui
                .add(button)
                .on_hover_text("Bypass the active band")
                .clicked()
            {
                b.enabled = !b.enabled;
            }
            shape_menu(ui, b, c.links.iter().any(|l| l.target == BandGain(i)));
            ComboBox::from_id_salt("slope")
                .width(76.)
                .selected_text(format!("{} dB/oct", b.slope))
                .show_ui(ui, |ui| {
                    for &s in b.shape.slopes() {
                        ui.selectable_value(&mut b.slope, s, format!("{s} dB/oct"));
                    }
                });
            ComboBox::from_id_salt("channel")
                .width(66.)
                .selected_text(format!("{:?}", b.channel))
                .show_ui(ui, |ui| {
                    for ch in [
                        Channel::Stereo,
                        Channel::Left,
                        Channel::Right,
                        Channel::Mid,
                        Channel::Side,
                    ] {
                        ui.selectable_value(&mut b.channel, ch, format!("{ch:?}"));
                    }
                });
            mode_menu(ui, b, phase, c, i);
            remove = ui
                .button(if n > 1 { "Remove group" } else { "Remove" })
                .clicked();
        });
        let allowed = phase == Phase::Minimum && !b.dynamics.spectral;
        ui.add_enabled_ui(allowed || c.mapping.is_none(), |ui| {
            ui.horizontal_wrapped(|ui| {
                let hi = (rate as f32 * 0.49999).max(b.hz);
                c.dial(
                    ui,
                    Frequency(i),
                    &mut b.hz,
                    knob("Frequency", 1.0..=hi, " Hz", 1000f32.min(hi)).log(),
                );
                if b.shape.has_gain() {
                    c.dial(
                        ui,
                        BandGain(i),
                        &mut b.gain_db,
                        knob("Gain", -48.0..=48., " dB", 0.),
                    );
                }
                c.dial(
                    ui,
                    Resonance(i),
                    &mut b.q,
                    knob("Q", 0.025..=b.shape.max_q(), "", 1.).log(),
                );
                if b.dynamic() {
                    dynamic(ui, &mut b.dynamics, c.ink, c.levels.meters[i]);
                }
            });
        });
        remove
    }
}

fn mode_menu(ui: &mut Ui, b: &mut Band, phase: Phase, c: &Controls<'_>, i: usize) {
    if b.shape.has_gain() && phase == Phase::Minimum {
        if ui.selectable_label(b.dynamic(), "Dynamic").clicked() {
            b.dynamics.range_db = if b.dynamic() { 0. } else { -6. };
            if !b.dynamic() {
                b.dynamics.spectral = false;
            }
        }
        let idle = !c.links.iter().any(|l| l.target.band() == Some(i));
        if b.dynamic() {
            ui.add_enabled_ui(idle, |ui| {
                ui.toggle_value(&mut b.dynamics.spectral, "Spectral")
                    .on_hover_text("React to individual frequencies within this band");
            })
            .response
            .on_disabled_hover_text(
                "Remove this band’s modulation before switching to spectral processing",
            );
        }
    }
}
fn shape_menu(ui: &mut Ui, band: &mut Band, linked: bool) {
    ComboBox::from_id_salt("shape")
        .width(88.)
        .selected_text(title(band.shape))
        .show_ui(ui, |ui| {
            for (shape, name) in SHAPES {
                if ui
                    .add_enabled(
                        shape.has_gain() || !linked,
                        egui::Button::selectable(shape == band.shape, name),
                    )
                    .on_disabled_hover_text("Unmap band gain first")
                    .clicked()
                {
                    band.reshape(shape);
                    if !band.dynamic() {
                        band.dynamics.spectral = false;
                    }
                    ui.close();
                }
            }
        });
}

fn dynamic(ui: &mut Ui, d: &mut Dynamics, ink: Ink, meter: f32) {
    knob("Range", -30.0..=30., " dB", -6.).plain(ui, &mut d.range_db, ink);
    if d.range_db == 0. {
        d.spectral = false;
    }
    knob("Attack", 0.05..=500., " ms", 10.)
        .log()
        .plain(ui, &mut d.attack_ms, ink);
    knob("Release", 1.0..=4000., " ms", 150.)
        .log()
        .plain(ui, &mut d.release_ms, ink);
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            ui.toggle_value(&mut d.auto, "Auto");
            ui.toggle_value(&mut d.external, "Use key");
        });
        ui.add_enabled(
            !d.auto,
            DragValue::new(&mut d.threshold_db)
                .prefix("Threshold ")
                .range(-100.0..=0.)
                .suffix(" dB")
                .speed(0.1),
        );
        ui.add(
            DragValue::new(&mut d.knee_db)
                .prefix("Knee ")
                .range(0.0..=36.)
                .suffix(" dB")
                .speed(0.1),
        );
        ui.colored_label(ink.warm, format!("Change  {meter:+.1} dB"));
    });
}

fn output(ui: &mut Ui, eq: &mut Equalizer, c: &mut Controls<'_>, rate: u32) {
    let can_linear =
        !eq.bands.iter().any(Band::dynamic) && c.links.iter().all(|l| l.target == Gain);
    ui.horizontal_wrapped(|ui| {
        ui.add_enabled_ui(can_linear, |ui| {
            ComboBox::from_id_salt("phase")
                .width(126.)
                .selected_text(phase_name(eq.phase))
                .show_ui(ui, |ui| {
                    for v in [
                        Phase::Minimum,
                        Phase::LinearShort,
                        Phase::Linear,
                        Phase::LinearLong,
                    ] {
                        ui.selectable_value(&mut eq.phase, v, phase_name(v));
                    }
                });
        })
        .response
        .on_disabled_hover_text("Dynamic or modulated bands require minimum phase");
        if let Some(n) = eq.phase.taps() {
            ui.small(format!("{} taps", n));
        }
        ui.toggle_value(&mut eq.auto_gain, "Auto gain");
        if eq.auto_gain {
            ui.small(format!("{:+.1} dB", eq.compensation(rate)));
        }
        let mut depth = c.depth(Gain);
        let prefix = if depth.is_some() {
            "Output Δ "
        } else {
            "Output "
        };
        let v = depth.as_mut().unwrap_or(&mut eq.trim_db);
        if ui
            .add(
                DragValue::new(v)
                    .range(-48.0..=48.)
                    .speed(0.1)
                    .prefix(prefix)
                    .suffix(" dB"),
            )
            .changed()
            && let Some(d) = depth
        {
            c.map(Gain, d);
        }
    });
}
fn phase_name(p: Phase) -> &'static str {
    match p {
        Phase::Minimum => "Minimum phase",
        Phase::LinearShort => "Linear · short",
        Phase::Linear => "Linear",
        Phase::LinearLong => "Linear · long",
    }
}
