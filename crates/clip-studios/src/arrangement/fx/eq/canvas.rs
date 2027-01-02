use super::{
    Band, Controls, Equalizer, Graph, MAX_BANDS, Phase, Scene, Selection, Shape, Target::*, Tuning,
    plot::Plot,
};
use crate::arrangement::fx::monitor::Traces;
use egui::{Pos2, Rect, Response, Sense, Ui, pos2, vec2};

pub(super) enum Gesture {
    Move { start: Pos2, bands: Vec<Band> },
    Map { start: Pos2, depth: [f32; 2] },
    Sketch(Vec<(f32, f32)>),
    Select { start: Pos2, original: Selection },
}

#[derive(Clone, Copy)]
pub(super) struct Axis {
    pub bounds: Rect,
    pub range: f32,
    pub top: f32,
}
impl Axis {
    pub fn x(self, hz: f32) -> f32 {
        egui::remap_clamp(
            hz.log2(),
            10f32.log2()..=self.top.log2(),
            self.bounds.x_range(),
        )
    }
    pub fn hz(self, x: f32) -> f32 {
        egui::remap_clamp(x, self.bounds.x_range(), 10f32.log2()..=self.top.log2()).exp2()
    }
    pub fn pts(self, hz: f32, db: f32) -> Pos2 {
        pos2(
            self.x(hz),
            egui::remap_clamp(
                db,
                -self.range..=self.range,
                self.bounds.bottom()..=self.bounds.top(),
            ),
        )
    }
    pub fn point(self, p: Pos2) -> (f32, f32) {
        (
            self.hz(p.x),
            egui::remap_clamp(
                p.y,
                self.bounds.bottom()..=self.bounds.top(),
                -self.range..=self.range,
            ),
        )
    }
    pub fn hit(self, bands: &[Band], p: Pos2) -> Option<usize> {
        bands
            .iter()
            .enumerate()
            .map(|(i, b)| (i, self.pts(b.hz, b.gain_db).distance_sq(p)))
            .filter(|(_, d)| *d < 14. * 14.)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }
    pub fn tuned(self, t: &Tuning, hz: f32) -> f32 {
        let (_, f) = nearest(t, hz);
        f.clamp(1., self.top)
    }
}

pub(super) fn nearest(t: &Tuning, hz: f32) -> (u8, f32) {
    (0..=127)
        .map(|i| (i, t.hz(i, 0.) as f32))
        .min_by(|(_, a), (_, b)| (a / hz).log2().abs().total_cmp(&(b / hz).log2().abs()))
        .unwrap()
}

struct Touch<'a> {
    axis: Axis,
    response: &'a Response,
    tuning: &'a Tuning,
    p: Pos2,
    shift: bool,
    alt: bool,
}

impl Graph {
    pub(super) fn canvas(
        &mut self,
        ui: &mut Ui,
        scene: Scene<'_>,
        eq: &mut Equalizer,
        c: &mut Controls<'_>,
        traces: &Traces,
        height: f32,
    ) -> bool {
        let (rect, response) = ui.allocate_exact_size(
            vec2(ui.available_width().max(140.), height),
            Sense::click_and_drag(),
        );
        let rate = scene.project.rate;
        let axis = Axis {
            bounds: rect.shrink2(vec2(29., 21.)),
            range: self.range,
            top: (rate as f32 * 0.49999).min(48_000.),
        };
        let standard = Tuning::default();
        let tuning = scene
            .project
            .track(scene.owner)
            .map_or(&standard, |t| &t.sequence.tuning);
        let position = response
            .interact_pointer_pos()
            .or_else(|| response.hover_pos());
        let mut remove = false;
        if let Some(p) = position {
            let mods = ui.input(|i| i.modifiers);
            let touch = Touch {
                p,
                response: &response,
                axis,
                tuning,
                shift: mods.shift,
                alt: mods.alt,
            };
            remove = self.interact(&touch, eq, c);
            if response.hovered() {
                self.wheel(ui, axis, p, eq, c);
            }
        }
        if response.drag_stopped() {
            if let Some(Gesture::Sketch(points)) = self.drag.take() {
                self.fit.start(rate, points, eq.bands.len());
                self.sketch = false;
            }
        } else if !response.dragged() {
            self.drag = None;
        }
        let plot = Plot {
            axis,
            rect,
            ink: scene.ink,
            rate,
            tuning,
            hover: position,
        };
        plot.draw(ui, self, eq, c, traces);
        remove
    }

    fn interact(&mut self, t: &Touch<'_>, eq: &mut Equalizer, c: &mut Controls<'_>) -> bool {
        let r = t.response;
        let origin = r.ctx.input(|i| i.pointer.press_origin()).unwrap_or(t.p);
        let hit = t.axis.hit(&eq.bands, origin);
        if r.secondary_clicked()
            && let Some(i) = hit
        {
            if !self.selection.has(i) {
                self.selection.only(i);
            }
            return true;
        }
        if r.clicked() || r.drag_started() {
            self.begin(t, eq, c, origin, hit);
        }
        if r.dragged() {
            self.motion(t, eq, c);
        }
        false
    }

    fn begin(
        &mut self,
        t: &Touch<'_>,
        eq: &mut Equalizer,
        c: &Controls<'_>,
        start: Pos2,
        hit: Option<usize>,
    ) {
        let r = t.response;
        let add = r.double_clicked() || r.drag_started() && !t.shift;
        if self.sketch {
            self.drag = Some(Gesture::Sketch(vec![t.axis.point(start)]));
            return;
        }
        if t.shift && hit.is_none() {
            self.drag = Some(Gesture::Select {
                start,
                original: self.selection,
            });
            return;
        }
        if let Some(i) = hit {
            if t.shift || !self.selection.has(i) {
                self.selection.select(i, t.shift);
            } else {
                self.selection.primary = i;
            }
            if r.double_clicked() {
                eq.bands[i].enabled = !eq.bands[i].enabled;
            }
        } else if add && c.mapping.is_none() && eq.bands.len() < MAX_BANDS {
            self.place(t, eq, start);
        } else {
            return;
        }
        if r.drag_started() {
            self.drag = self.handle_drag(eq, c, start);
        }
    }

    fn handle_drag(&self, eq: &Equalizer, c: &Controls<'_>, start: Pos2) -> Option<Gesture> {
        if let Some(freq) = c.depth(Frequency(self.selection.primary)) {
            if eq.phase != Phase::Minimum || eq.bands[self.selection.primary].dynamics.spectral {
                return None;
            }

            let depth = [
                freq,
                c.depth(BandGain(self.selection.primary)).unwrap_or(0.),
            ];
            Some(Gesture::Map { start, depth })
        } else {
            Some(Gesture::Move {
                start,
                bands: eq.bands.clone(),
            })
        }
    }

    fn place(&mut self, t: &Touch<'_>, eq: &mut Equalizer, pos: Pos2) {
        let (hz, db) = t.axis.point(pos);
        let hz = if self.snap {
            t.axis.tuned(t.tuning, hz)
        } else {
            hz
        };
        let frac = (pos.x - t.axis.bounds.left()) / t.axis.bounds.width();
        let shape = if frac < 0.07 {
            Shape::LowCut
        } else if frac > 0.94 {
            Shape::HighCut
        } else {
            Shape::Bell
        };
        self.selection.only(eq.bands.len());
        eq.bands
            .push(Band::new(shape, hz, if shape.has_gain() { db } else { 0. }));
    }

    fn motion(&mut self, t: &Touch<'_>, eq: &mut Equalizer, c: &mut Controls<'_>) {
        let Some(g) = &mut self.drag else {
            return;
        };
        let (hz, db) = t.axis.point(t.p);
        let i = self.selection.primary;
        match g {
            Gesture::Select { start, original } => {
                let rect = Rect::from_two_pos(*start, t.p);
                let mut selection = *original;
                for (n, b) in eq.bands.iter().enumerate() {
                    if rect.contains(t.axis.pts(b.hz, b.gain_db)) {
                        selection.mask |= 1 << n;
                        selection.primary = n;
                    }
                }
                self.selection = selection;
            }
            Gesture::Sketch(stroke) => {
                let next = (hz, db);
                if stroke.len() < 4096 {
                    stroke.push(next);
                }
            }
            Gesture::Map { start, depth } => {
                if let Some(b) = eq.bands.get(i) {
                    let (f, y) = t.axis.point(*start);
                    c.map(Frequency(i), depth[0] + (hz / f).log2());
                    if b.shape.has_gain() {
                        c.map(BandGain(i), depth[1] + db - y);
                    }
                }
            }
            Gesture::Move { start, bands } => {
                let (f, y) = t.axis.point(*start);
                let mut ratio = hz / f;
                if self.snap
                    && let Some(b) = bands.get(i)
                {
                    ratio = t.axis.tuned(t.tuning, b.hz * ratio) / b.hz;
                }
                for (n, (b, old)) in eq.bands.iter_mut().zip(bands).enumerate() {
                    if self.selection.has(n) {
                        move_band(b, old, t, ratio, db - y, eq.phase);
                    }
                }
            }
        }
    }
    fn wheel(&self, ui: &mut Ui, axis: Axis, p: Pos2, eq: &mut Equalizer, c: &mut Controls<'_>) {
        let Some(i) = axis.hit(&eq.bands, p) else {
            return;
        };
        let scroll = ui.input_mut(|s| std::mem::take(&mut s.smooth_scroll_delta.y));
        if scroll == 0. {
            return;
        }
        let step = (scroll / 240.).clamp(-1., 1.);
        if let Some(depth) = c.depth(Resonance(i)) {
            if eq.phase == Phase::Minimum && !eq.bands[i].dynamics.spectral {
                c.map(Resonance(i), depth + step);
            }
        } else {
            for (n, b) in eq.bands.iter_mut().enumerate() {
                if n == i || self.selection.has(i) && self.selection.has(n) {
                    b.q = (b.q * step.exp2()).clamp(0.025, b.shape.max_q());
                }
            }
        }
    }
}

fn move_band(b: &mut Band, old: &Band, t: &Touch<'_>, ratio: f32, db: f32, phase: Phase) {
    b.hz = (old.hz * ratio).clamp(1., t.axis.top);
    if b.shape.has_gain() {
        if t.alt && phase == Phase::Minimum {
            b.dynamics.range_db = (old.dynamics.range_db + db).clamp(-30., 30.);
        } else {
            b.gain_db = (old.gain_db + db).clamp(-48., 48.);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn log_axis_tuning_and_groups_survive_the_full_band_limit() {
        let a = Axis {
            bounds: Rect::from_min_size(pos2(130., 40.), vec2(580., 220.)),
            range: 18.,
            top: 24000.,
        };
        for (hz, db) in [(40., -8.), (12000., 12.), (360.3, -3.2)] {
            let (f, g) = a.point(a.pts(hz, db));
            assert!((f / hz - 1.).abs() < 2e-6 && (g - db).abs() < 1e-4);
        }
        let tuning = Tuning::equal(31);
        let hz = tuning.hz(81, 0.) as f32;
        assert!((a.tuned(&tuning, hz * 1.005) - hz).abs() < 1e-4);
        let mut selection = Selection::default();
        selection.only(0);
        selection.select(31, true);
        selection.clamp(MAX_BANDS);
        assert_eq!(selection.remove(MAX_BANDS), vec![31, 0]);
        selection.clamp(0);
        assert_eq!(selection.mask, 0);
    }
}
