//! A source belongs to a channel, so one gesture can animate several inserts.
use super::{Edit, Ink, Scene, Source, SourceChange, controls, monitor::Readout};
use crate::arrangement::arrange::envelope;
use clip_timeline::{
    Curve, Point, Shape,
    effects::{
        MAX_SOURCES, Rack,
        modulation::{Follower, Link, Oscillator, Wave},
    },
};
use egui::{ComboBox, DragValue, Rect, RichText, Sense, Ui, pos2, vec2};
use std::borrow::Cow;

#[derive(Default)]
pub(super) struct Patch {
    pub visible: bool,
    index: usize,
    assigning: bool,
    drag: Option<usize>,
}

fn name(source: &Source) -> &'static str {
    match source {
        Source::Oscillator(_) => "LFO",
        Source::Follower(_) => "Follower",
        Source::Envelope(_) => "Envelope",
    }
}

impl Patch {
    pub fn focus(&mut self, index: usize, assigning: bool) {
        *self = Self {
            index,
            visible: true,
            assigning,
            drag: None,
        };
    }
    pub fn mapping(&self, rack: &Rack) -> Option<usize> {
        (self.visible && self.assigning && self.index < rack.sources.len()).then_some(self.index)
    }
    pub fn panel(&mut self, ui: &mut Ui, scene: Scene<'_>, edit: &mut Edit, levels: &Readout) {
        let sources = &scene.rack.sources;
        ui.add_enabled_ui(sources.len() < MAX_SOURCES, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 3.;
                for (title, source) in [
                    ("+ LFO", Source::Oscillator(Oscillator::default())),
                    ("+ Follower", Source::Follower(Follower::default())),
                    ("+ Env", Source::Envelope(Curve::default())),
                ] {
                    if ui.small_button(title).clicked() {
                        edit.source = Some(SourceChange::Create(source));
                    }
                }
            });
        });
        if sources.is_empty() {
            ui.add_space(10.);
            ui.label("Add a source, then drag a dial to set the amount.");
            ui.small("LFO repeats a shape. Follower tracks input level. Envelope follows points on the timeline.");
            return;
        }
        self.index = self.index.min(sources.len() - 1);
        self.menu(ui, scene, edit);
        let source = &sources[self.index];
        let ink = scene.ink;
        let color = ink.track(self.index, None);
        let value = levels.modulation[self.index];
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 5.), Sense::hover());
        let x = |v: f32| egui::lerp(bar.x_range(), v * 0.5 + 0.5);
        ui.painter().rect_filled(bar, 2., ink.canvas);
        ui.painter().rect_filled(
            Rect::from_two_pos(pos2(x(0.), bar.top()), pos2(x(value), bar.bottom())),
            2.,
            color,
        );
        ui.painter().vline(x(0.), bar.y_range(), (1., ink.text));
        let changed = match source {
            Source::Oscillator(o) => self.oscillator(ui, scene, o).map(Source::Oscillator),
            Source::Follower(f) => follower(ui, *f).map(Source::Follower),
            Source::Envelope(c) => self.envelope(ui, scene, c, edit).map(Source::Envelope),
        };
        if let Some(s) = changed {
            edit.source = Some(SourceChange::Edit(self.index, s));
        }
        ui.separator();
        self.routes(ui, scene, &mut edit.item.links);
    }

    fn menu(&mut self, ui: &mut Ui, scene: Scene<'_>, edit: &mut Edit) {
        let sources = &scene.rack.sources;
        ui.horizontal_wrapped(|ui| {
            ComboBox::from_id_salt("source")
                .width(92.)
                .selected_text(format!(
                    "{}  {}",
                    self.index + 1,
                    name(&sources[self.index])
                ))
                .show_ui(ui, |ui| {
                    for (i, s) in sources.iter().enumerate() {
                        let n = scene
                            .rack
                            .entries
                            .iter()
                            .flat_map(|e| &e.links)
                            .filter(|l| l.source == i)
                            .count();
                        let title = format!("{}   {}    ·    {n} routes", i + 1, name(s));
                        if ui.selectable_label(i == self.index, title).clicked() {
                            self.focus(i, false);
                        }
                    }
                });
            let title = if self.assigning { "Done" } else { "Map" };
            ui.toggle_value(&mut self.assigning, title)
                .on_hover_text("Drag control amounts. Double-click a dial to remove its mapping.");
            ui.menu_button("⋯", |ui| {
                if ui.button("Remove source and its mappings").clicked() {
                    edit.source = Some(SourceChange::Remove(self.index));
                    ui.close();
                }
            });
        });
    }

    fn routes(&self, ui: &mut Ui, scene: Scene<'_>, links: &mut Vec<Link>) {
        let color = scene.ink.track(self.index, None);
        if self.assigning {
            ui.label(RichText::new("Mapping · Drag a dial or EQ point").color(color));
        } else {
            ui.label(RichText::new("This insert").color(scene.ink.soft));
        }
        let mut count = 0;
        links.retain_mut(|l| {
            if l.source != self.index {
                return true;
            }
            count += 1;
            let mut keep = true;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 3.;
                if ui
                    .small_button("×")
                    .on_hover_text("Remove mapping")
                    .clicked()
                {
                    keep = false;
                }
                ui.label(RichText::new(controls::label(l.target)).color(color));
                let n = l.target.range();
                ui.add(
                    DragValue::new(&mut l.depth)
                        .range(-n..=n)
                        .speed(n / 240.)
                        .suffix(controls::suffix(l.target))
                        .max_decimals(3),
                );
            });
            keep
        });
        if count == 0 {
            ui.small("No mappings on this insert");
        }
        for (i, e) in scene.rack.entries.iter().enumerate() {
            let n = e.links.iter().filter(|l| l.source == self.index).count();
            if n > 0 && i != scene.slot {
                ui.small(format!("Also on {} · {}", i + 1, e.unit.name()));
            }
        }
    }

    fn oscillator(
        &mut self,
        ui: &mut Ui,
        scene: Scene<'_>,
        before: &Oscillator,
    ) -> Option<Oscillator> {
        let mut osc = before.clone();
        ui.horizontal_wrapped(|ui| {
            ComboBox::from_id_salt("wave")
                .width(76.)
                .selected_text(format!("{:?}", osc.wave))
                .show_ui(ui, |ui| {
                    for wave in [
                        Wave::Sine,
                        Wave::Triangle,
                        Wave::Ramp,
                        Wave::Pulse,
                        Wave::Random,
                        Wave::Draw,
                    ] {
                        ui.selectable_value(&mut osc.wave, wave, format!("{wave:?}"));
                    }
                });
            ui.toggle_value(&mut osc.bipolar, "±")
                .on_hover_text("Bipolar · swing both sides of the base value");
        });
        let beat = scene.project.clock.beat(scene.cursor);
        let phase = osc
            .beats
            .map_or_else(|| scene.cursor * f64::from(osc.hz), |n| beat / f64::from(n))
            + f64::from(osc.phase);
        let area = Plot {
            span: (0., 1.),
            floor: 0.,
            time: phase.rem_euclid(1.),
            ink: scene.ink,
        };
        if osc.wave == Wave::Draw {
            if let Some(shape) = area.edit(ui, &osc.shape, &mut self.drag, 1024) {
                osc.shape = shape;
            }
        } else {
            let repeats = if osc.wave == Wave::Random { 12. } else { 1. };
            let area = Plot {
                floor: if osc.bipolar { -1. } else { 0. },
                time: phase.rem_euclid(repeats) / repeats,
                ..area
            };
            let (rect, _) = area.surface(ui);
            area.line(ui, rect, |t| {
                osc.sample(t * repeats + phase.div_euclid(repeats) * repeats)
            });
        }
        timing(ui, &mut osc);
        (osc != *before).then_some(osc)
    }

    fn envelope(
        &mut self,
        ui: &mut Ui,
        scene: Scene<'_>,
        curve: &Curve,
        edit: &mut Edit,
    ) -> Option<Curve> {
        let plot = Plot {
            span: scene.span,
            floor: -1.,
            time: scene.cursor,
            ink: scene.ink,
        };
        let result = plot.edit(ui, curve, &mut self.drag, 100_000);
        if scene.owner != 0 && ui.button("Draw on timeline").clicked() {
            edit.source = Some(SourceChange::Lane(self.index));
        }
        result
    }
}

fn timing(ui: &mut Ui, o: &mut Oscillator) {
    ui.horizontal_wrapped(|ui| {
        let sync = o.beats.is_some();
        if ui.selectable_label(sync, "Sync").clicked() {
            o.beats = (!sync).then_some(1.);
        }
        if let Some(b) = &mut o.beats {
            ui.add(
                DragValue::new(b)
                    .speed(0.015625)
                    .range(1. / 64.0..=64.)
                    .suffix(" beats"),
            )
            .on_hover_text("Length of one cycle in quarter notes");
            ui.menu_button("÷", |ui| {
                for (label, n) in [
                    ("2 bars (4/4)", 8.),
                    ("Whole", 4.),
                    ("Half", 2.),
                    ("Quarter", 1.),
                    ("Eighth", 0.5),
                    ("Sixteenth", 0.25),
                    ("32nd", 0.125),
                    ("Dotted eighth", 0.75),
                    ("Triplet eighth", 1. / 3.),
                ] {
                    if ui.selectable_value(b, n, label).clicked() {
                        ui.close();
                    }
                }
            });
        } else {
            ui.add(
                DragValue::new(&mut o.hz)
                    .range(0.001..=50.)
                    .speed(0.01)
                    .suffix(" Hz"),
            );
        }
    });
    ui.add(egui::Slider::new(&mut o.phase, 0.0..=1.).text("Phase"));
}

fn follower(ui: &mut Ui, before: Follower) -> Option<Follower> {
    let mut f = before;
    ui.checkbox(&mut f.external, "Use key input")
        .on_hover_text("When no sidechain is connected, follow this channel");
    for (label, value, lo, hi) in [
        ("Attack", &mut f.attack_ms, 0.05, 1000.),
        ("Release", &mut f.release_ms, 1., 5000.),
        ("Floor", &mut f.floor_db, -96., 0.),
        ("Span", &mut f.span_db, 1., 96.),
    ] {
        let time = matches!(label, "Attack" | "Release");
        ui.add(
            egui::Slider::new(value, lo..=hi)
                .logarithmic(time)
                .suffix(if time { " ms" } else { " dB" })
                .text(label),
        );
    }
    (before != f).then_some(f)
}

struct Plot {
    span: (f64, f64),
    floor: f32,
    time: f64,
    ink: Ink,
}
impl Plot {
    fn position(&self, r: Rect, p: Point) -> egui::Pos2 {
        let (a, b) = self.span;
        pos2(
            egui::lerp(r.x_range(), ((p.time - a) / (b - a)) as f32),
            egui::remap(p.value, self.floor..=1., r.bottom()..=r.top()),
        )
    }
    fn surface(&self, ui: &mut Ui) -> (Rect, egui::Response) {
        let (rect, response) = ui.allocate_exact_size(
            vec2(ui.available_width().max(32.), 86.),
            Sense::click_and_drag(),
        );
        let r = rect.shrink(5.);
        ui.painter().rect_filled(rect, 4., self.ink.canvas);
        for n in 1..4 {
            ui.painter().vline(
                egui::lerp(r.x_range(), n as f32 / 4.),
                r.y_range(),
                (1., self.ink.line),
            );
        }
        ui.painter()
            .hline(r.x_range(), r.center().y, (1., self.ink.line));
        if (self.span.0..=self.span.1).contains(&self.time) {
            ui.painter().vline(
                self.position(r, Point::new(self.time, 0.)).x,
                r.y_range(),
                (1., self.ink.warm),
            );
        }
        (r, response)
    }
    fn line(&self, ui: &Ui, r: Rect, sample: impl Fn(f64) -> f32) {
        let (a, b) = self.span;
        let line = (0..=192)
            .map(|i| {
                let x = egui::lerp(a..=b, f64::from(i) / 192.);
                self.position(r, Point::new(x, sample(x)))
            })
            .collect();
        ui.painter()
            .add(egui::Shape::line(line, (1.8, self.ink.focus)));
    }
    fn edit(
        &self,
        ui: &mut Ui,
        curve: &Curve,
        drag: &mut Option<usize>,
        max: usize,
    ) -> Option<Curve> {
        let (r, res) = self.surface(ui);
        let mut draft = Cow::Borrowed(curve);
        if let Some(p) = res.interact_pointer_pos() {
            self.gesture(&res, r, p, &mut draft, drag, max);
        }
        if !res.dragged() {
            *drag = None;
        }
        self.line(ui, r, |t| draft.at(t, 0.));
        let visible = self.visible(&draft);
        for &pt in visible.iter().step_by((visible.len() / 128).max(1)) {
            ui.painter()
                .circle_filled(self.position(r, pt), 3., self.ink.text);
        }
        res.on_hover_text("Click to add · Drag to move · Right-click to delete");
        ui.horizontal(|ui| {
            let held = draft.shape == Shape::Hold;
            if ui.selectable_label(held, "Steps").clicked() {
                draft.to_mut().shape = if held { Shape::Linear } else { Shape::Hold };
            }
            if ui.small_button("Reset").clicked() {
                draft.to_mut().points.clear();
            }
        });
        match draft {
            Cow::Owned(c) => Some(c),
            _ => None,
        }
    }
    fn visible<'a>(&self, c: &'a Curve) -> &'a [Point] {
        let start = c.points.partition_point(|p| p.time < self.span.0);
        let end = c.points.partition_point(|p| p.time <= self.span.1);
        &c.points[start..end]
    }
    fn nearest(&self, c: &Curve, r: Rect, pos: egui::Pos2) -> Option<usize> {
        let near = |x: f32| {
            egui::lerp(
                self.span.0..=self.span.1,
                f64::from((x - r.left()) / r.width()),
            )
        };
        let start = c.points.partition_point(|p| p.time < near(pos.x - 9.));
        c.points
            .iter()
            .enumerate()
            .skip(start)
            .take_while(|(_, p)| p.time < near(pos.x + 9.))
            .map(|(i, &p)| (i, self.position(r, p).distance_sq(pos)))
            .filter(|(_, d)| *d <= 81.)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|p| p.0)
    }
    fn gesture(
        &self,
        res: &egui::Response,
        r: Rect,
        p: egui::Pos2,
        draft: &mut Cow<'_, Curve>,
        drag: &mut Option<usize>,
        max: usize,
    ) {
        let pt = Point::new(
            egui::lerp(
                self.span.0..=self.span.1,
                f64::from(((p.x - r.left()) / r.width()).clamp(0., 1.)),
            ),
            egui::remap_clamp(p.y, r.bottom()..=r.top(), self.floor..=1.),
        );
        if res.secondary_clicked() {
            if let Some(i) = self.nearest(draft, r, p) {
                draft.to_mut().points.remove(i);
            }
            return;
        }
        if res.clicked() || res.drag_started() {
            let origin = res.ctx.input(|i| i.pointer.press_origin()).unwrap_or(p);
            *drag = self.nearest(draft, r, origin).or_else(|| {
                (draft.points.len() < max).then(|| envelope::place(draft.to_mut(), pt))
            });
        }
        if res.dragged()
            && let Some(i) = *drag
        {
            envelope::move_point(&mut draft.to_mut().points, i, pt);
        }
    }
}
