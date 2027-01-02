//! One band per depth. The top band selects base-grid spans even if a
//! deeper bracket has replaced their snap stops.
use super::{Board, Id, Ink, Sequence, Studio, harmony, text};
use clip_timeline::rhythm::Division;
use egui::{Align2, CursorIcon, DragValue, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};

#[derive(Default)]
pub(super) struct Subdivision {
    span: Option<(f64, f64)>,
    local: bool,
    moving: Option<Handle>,
    anchor: Option<egui::Pos2>,
    follow: bool,
    parts: u8,
}
struct Handle {
    group: usize,
    edge: usize,
    initial: Division,
}

impl Subdivision {
    pub fn range(&self) -> Option<(f64, f64)> {
        self.span
    }
    fn key(&self, key: u8) -> Option<u8> {
        self.local.then_some(key)
    }
    fn groups<'a>(&self, s: &'a Sequence, key: u8) -> impl Iterator<Item = (usize, &'a Division)> {
        let scope = self.key(key);
        s.grid
            .groups()
            .iter()
            .enumerate()
            .filter(move |(_, g)| g.key == scope)
    }
    fn index(&self, s: &Sequence, key: u8) -> Option<usize> {
        let (a, z) = self.span?;
        self.groups(s, key)
            .find(|(_, g)| (a - g.start).abs() < 1e-8 && (z - g.end).abs() < 1e-8)
            .map(|(i, _)| i)
    }
    fn rows(&self, s: &Sequence, key: u8) -> usize {
        self.groups(s, key)
            .map(|(_, g)| s.grid.depth(g) + 2)
            .max()
            .unwrap_or(1)
    }
    pub fn height(&self, s: &Sequence, key: u8) -> f32 {
        26. + (self.rows(s, key) - 1) as f32 * 18. + if self.span.is_some() { 26. } else { 0. }
    }
}

fn cell(span: Option<&Division>, step: f64, beat: f64) -> (f64, f64) {
    if let Some(group) = span {
        let edges = group.edges();
        let i = edges
            .partition_point(|&a| a <= beat + 1e-9)
            .clamp(1, edges.len() - 1);
        (edges[i - 1], edges[i])
    } else {
        let lo = (beat / step).floor() * step;
        (lo, lo + step)
    }
}
fn weights_at(g: &Division, i: usize, beat: f64) -> Vec<u16> {
    // Keep the total duration of the two neighbors fixed. Raise integer
    // resolution only as far as needed for a smooth drag.
    let e = g.edges();
    let u = ((beat - e[i - 1]) / (e[i + 1] - e[i - 1])).clamp(0.01, 0.99);
    let max = g.weights.iter().max().copied().unwrap_or(1);
    let scale = (u16::MAX / max).min(1000);
    let mut w: Vec<_> = g.weights.iter().map(|v| v * scale).collect();
    let total = u32::from(w[i - 1]) + u32::from(w[i]);
    let left = ((u * total as f64).round() as u32)
        .clamp(1.max(total.saturating_sub(65535)), 65535.min(total - 1));
    w[i - 1] = left as u16;
    w[i] = (total - left) as u16;
    let gcd = w
        .iter()
        .copied()
        .reduce(|mut a, mut b| {
            while b != 0 {
                (a, b) = (b, a % b)
            }
            a
        })
        .unwrap_or(1);
    for v in &mut w {
        *v /= gcd;
    }
    w
}

impl Studio {
    pub(super) fn subdivisions(
        &mut self,
        ui: &mut Ui,
        b: Board<'_>,
        s: &Sequence,
        r: Rect,
        ink: Ink,
    ) {
        let rows = self.roll.divisions.rows(s, self.roll.key);
        let actions = self.roll.divisions.span.is_some() && r.height() >= 44.;
        let top = r.top();
        let bottom = r.bottom() - if actions { 26. } else { 0. };
        let h = (bottom - top) / rows as f32;
        let side = Rect::from_x_y_ranges(b.keys.x_range(), top..=bottom);
        let mut left = ui.new_child(
            UiBuilder::new()
                .max_rect(side)
                .layout(Layout::left_to_right(egui::Align::Min)),
        );
        left.shrink_clip_rect(side);
        left.spacing_mut().item_spacing.x = 3.;
        let key = harmony::name(&s.tuning, self.roll.key);
        let d = &mut self.roll.divisions;
        left.menu_button(if d.local{format!("Grid · {key}")}else{"Grid · All".into()},|ui|{
            ui.set_width(245.);
            ui.selectable_value(&mut d.local,false,"All keys");
            ui.selectable_value(&mut d.local,true,format!("{key} only"));
            ui.separator();
            ui.checkbox(&mut d.follow,"Retime notes with weights");
            ui.small("Drag across cells to select. Press 2–9 to divide. Double-click a bracket to edit weights. Drag its inner boundaries for swing.");
            if ui.button("Select this bar").clicked(){d.span=Some(b.clock.bar_at(b.clock.beat(self.cursor)));ui.close();}
        });
        if d.span.is_some()
            && left
                .small_button("×")
                .on_hover_text("Deselect bracket")
                .clicked()
        {
            d.span = None;
        }
        let rect = Rect::from_x_y_ranges(b.axis.rect.x_range(), top..=bottom);
        let band = Band {
            b,
            rect,
            h,
            ink,
            s,
            rows,
        };
        let resp = ui.interact(
            rect,
            ui.make_persistent_id("brackets"),
            Sense::click_and_drag(),
        );
        band.draw(ui, d, self.roll.key);
        if let Some((index, weights)) = band.input(ui, &resp, d, self.roll.key) {
            self.reweight(b.id, index, weights);
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.roll.divisions.moving = None;
            self.roll.divisions.anchor = None;
        }
        if actions && let Some(span) = self.roll.divisions.span {
            self.bracket_controls(
                ui,
                b,
                s,
                Rect::from_min_max(pos2(r.left(), bottom), r.max),
                span,
            );
        }
    }
    fn bracket_controls(
        &mut self,
        ui: &mut Ui,
        b: Board<'_>,
        s: &Sequence,
        r: Rect,
        span: (f64, f64),
    ) {
        let mut bar = ui.new_child(
            UiBuilder::new()
                .max_rect(r)
                .layout(Layout::left_to_right(egui::Align::Center)),
        );
        bar.shrink_clip_rect(r);
        bar.spacing_mut().item_spacing.x = 3.;
        let key = self.roll.key;
        let scope = self.roll.divisions.key(key);
        bar.small(format!("{:.3} beats", span.1 - span.0));
        bar.label("÷");
        for n in [2, 3, 4, 5, 7] {
            if bar
                .small_button(n.to_string())
                .on_hover_text("Divide this span. Existing notes keep their time.")
                .clicked()
            {
                self.divide(b.id, n);
            }
        }
        let d = &mut self.roll.divisions;
        d.parts = d.parts.max(2);
        bar.add(DragValue::new(&mut d.parts).range(2..=64));
        let n = d.parts;
        if bar.button("Divide").clicked() {
            self.divide(b.id, n);
        }
        if let Some(i) = self.roll.divisions.index(s, key) {
            bar.menu_button("Weights", |ui| {
                self.weights(ui, b.id, &s.grid.groups()[i], i)
            });
        }
        if bar
            .button(format!("Fill {}", harmony::name(&s.tuning, key)))
            .on_hover_text("Fill missing notes in these cells with the gate and velocity in Edit")
            .clicked()
        {
            let (a, z) = span;
            let mut times = s.grid.stops(a, z, b.step, Some(key));
            times.retain(|&v| v > a + 1e-9 && v < z - 1e-9);
            times.insert(0, a);
            times.push(z);
            self.fill_notes(b.id, key, &times, true);
        }
        if bar
            .button("Clear")
            .on_hover_text("Remove enclosed brackets, keep notes")
            .clicked()
        {
            self.modify_track(b.id, |t| t.sequence.grid.clear(span.0, span.1, scope));
        }
    }
    fn weights(&mut self, ui: &mut Ui, id: Id, g: &Division, index: usize) {
        ui.set_width(263.);
        ui.checkbox(&mut self.roll.divisions.follow, "Retime notes with weights");
        ui.small("Relative lengths, left to right");
        let mut w = g.weights.clone();
        ui.horizontal_wrapped(|ui| {
            for v in &mut w {
                ui.add(DragValue::new(v).range(1..=65535));
            }
        });
        if ui.button("Even spacing").clicked() {
            w.fill(1);
        }
        if w != g.weights {
            self.reweight(id, index, w);
        }
    }
    fn reweight(&mut self, id: Id, index: usize, w: Vec<u16>) {
        let follow = self.roll.divisions.follow;
        if let Some(row) = self.doc.track(id) {
            let s = &mut row.sequence;
            if let Err(e) = s
                .grid
                .reweight(index, w, if follow { &mut s.notes } else { &mut [] })
            {
                self.warning = Some(e);
            }
        }
    }
    pub(super) fn divide(&mut self, id: Id, n: u8) {
        let d = &mut self.roll.divisions;
        let Some((a, z)) = d.span else { return };
        let group = Division::equal(a, z, d.key(self.roll.key), n);
        if let Some(t) = self.doc.track(id) {
            if let Err(e) = t.sequence.grid.divide(group) {
                self.warning = Some(e);
            } else {
                d.parts = n;
                if self.view.snap <= 0. {
                    self.view.toggle_snap();
                }
            }
        }
    }
}

struct Band<'a> {
    b: Board<'a>,
    rect: Rect,
    h: f32,
    ink: Ink,
    s: &'a Sequence,
    rows: usize,
}
impl<'a> Band<'a> {
    fn at(&self, d: &Subdivision, key: u8, p: egui::Pos2) -> Option<(usize, &'a Division)> {
        let depth = (((p.y - self.rect.top()) / self.h).floor() as usize).checked_sub(1)?;
        let time = self.b.beat(p.x);
        d.groups(self.s, key)
            .find(|(_, g)| g.start <= time && g.end >= time && self.s.grid.depth(g) == depth)
    }
    fn handle(&self, d: &Subdivision, key: u8, p: egui::Pos2) -> Option<Handle> {
        let (group, g) = self.at(d, key, p)?;
        let edges = g.edges();
        let edge = (1..edges.len() - 1).find(|&i| {
            let x = self.b.x(edges[i]);
            (x - p.x).abs()
                < ((x - self.b.x(edges[i - 1])).min(self.b.x(edges[i + 1]) - x) * 0.2).min(4.)
        })?;
        Some(Handle {
            group,
            edge,
            initial: g.clone(),
        })
    }
    fn input(
        &self,
        ui: &Ui,
        resp: &egui::Response,
        d: &mut Subdivision,
        key: u8,
    ) -> Option<(usize, Vec<u16>)> {
        if let Some(pos) = resp.hover_pos().or_else(|| resp.interact_pointer_pos()) {
            let edge = self.handle(d, key, pos);
            if edge.is_some() || d.moving.is_some() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
            if resp.secondary_clicked() {
                d.span = None;
            } else if resp.double_clicked()
                && let Some((_, g)) = self.at(d, key, pos)
            {
                d.span = Some((g.start, g.end));
            } else if resp.is_pointer_button_down_on() || resp.clicked() || resp.drag_stopped() {
                let origin = *d
                    .anchor
                    .get_or_insert_with(|| ui.input(|i| i.pointer.press_origin()).unwrap_or(pos));
                if ui.input(|i| i.pointer.primary_pressed()) {
                    d.moving = edge;
                }
                if let Some(grip) = &d.moving {
                    let w = weights_at(&grip.initial, grip.edge, self.b.beat(pos.x));
                    d.span = Some((grip.initial.start, grip.initial.end));
                    if resp.dragged() {
                        return Some((grip.group, w));
                    }
                } else {
                    d.span = Some(self.select(d, key, origin, pos));
                }
            }
        }
        None
    }
    fn select(&self, d: &Subdivision, key: u8, a: egui::Pos2, z: egui::Pos2) -> (f64, f64) {
        let span = self.at(d, key, a).map(|(_, g)| g);
        let lo = cell(span, self.b.step, self.b.beat(a.x.min(z.x))).0;
        let hi = cell(span, self.b.step, self.b.beat(a.x.max(z.x))).1;
        (lo, hi)
    }
    fn draw(&self, ui: &Ui, d: &Subdivision, key: u8) {
        let p = ui.painter().with_clip_rect(self.rect);
        let r = self.rect;
        p.rect_filled(r, 0, self.ink.canvas);
        let mut start = r.left();
        for (x, beat, bar) in self.b.axis.ticks(self.b.clock, self.b.step) {
            if x > start {
                p.rect_filled(
                    Rect::from_min_max(pos2(start, r.top()), pos2(x - 1., r.top() + self.h - 1.)),
                    2,
                    self.ink.raised,
                );
            }
            if bar || (beat - beat.round()).abs() < 1e-7 {
                p.vline(x, r.top()..=r.top() + self.h, (1.5, self.ink.soft));
            }
            start = x;
        }
        if start < r.right() - 1. {
            p.rect_filled(
                Rect::from_min_max(
                    pos2(start, r.top()),
                    pos2(r.right() - 1., r.top() + self.h - 1.),
                ),
                2,
                self.ink.raised,
            );
        }
        if self.rows == 1 && d.span.is_none() {
            text(
                ui,
                r.shrink2(vec2(9., 0.)),
                Align2::LEFT_CENTER,
                "Drag over cells to subdivide",
                11.,
                self.ink.text,
            );
        }
        self.brackets(ui, d, key);
        if let Some((a, z)) = d.span {
            let selection = Rect::from_x_y_ranges(self.b.x(a)..=self.b.x(z), r.y_range());
            p.rect(
                selection,
                2,
                self.ink.focus.gamma_multiply(0.12),
                (1.5, self.ink.focus),
                egui::StrokeKind::Inside,
            );
        }
    }
    fn brackets(&self, ui: &Ui, d: &Subdivision, key: u8) {
        let r = self.rect;
        let p = ui.painter().with_clip_rect(r);
        let (lo, hi) = self.b.beats();
        for (_, g) in d
            .groups(self.s, key)
            .filter(|(_, g)| g.end > lo && g.start < hi)
        {
            let level = self.s.grid.depth(g) + 1;
            let y = r.top() + level as f32 * self.h;
            let edges = g.edges();
            let tint = self.ink.track(level - 1, None);
            for (i, pair) in edges.windows(2).enumerate() {
                let (a, z) = (self.b.x(pair[0]), self.b.x(pair[1]));
                if z <= a + 0.5 {
                    continue;
                }
                let part = Rect::from_min_max(pos2(a, y), pos2(z, y + self.h)).shrink(0.6);
                p.rect_filled(part, 2, self.ink.raised.lerp_to_gamma(tint, 0.28));
                if i > 0 {
                    p.vline(a, part.y_range(), (1.3, tint));
                }
                if self.h >= 12. && z - a > 24. {
                    let label = if g.weights.iter().all(|&w| w == 1) {
                        format!("{}/{}", i + 1, g.weights.len())
                    } else {
                        g.weights[i].to_string()
                    };
                    text(
                        ui,
                        part.intersect(r),
                        Align2::CENTER_CENTER,
                        label,
                        10.,
                        self.ink.text,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_reweights_only_the_two_neighboring_cells() {
        let g = Division::equal(0., 3., None, 3);
        assert_eq!(weights_at(&g, 1, 1.5), vec![3, 1, 2]);
        let tight = Division {
            weights: vec![65535, 65535, 2],
            ..g
        };
        assert_eq!(weights_at(&tight, 1, 0.1), tight.weights);
    }
}
