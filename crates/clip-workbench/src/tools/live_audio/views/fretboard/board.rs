use super::*;
use egui::Pos2;

#[derive(Clone, Copy, PartialEq)]
pub struct Position {
    pub wire: usize,
    pub fret: i32,
}

pub struct Board {
    pub frets: i32,
    pub lefty: bool,
    pub physical: bool,
    pub selection: Position,
    others: Vec<Position>,
    pub link_courses: bool,
    pub key: Key,
}

impl Default for Board {
    fn default() -> Self {
        Self {
            frets: 22,
            lefty: false,
            physical: false,
            selection: Position { wire: 0, fret: 0 },
            others: Vec::new(),
            link_courses: true,
            key: Key::default(),
        }
    }
}

struct Geometry<'a> {
    neck: &'a Neck,
    area: Rect,
    frets: i32,
    lefty: bool,
    physical: bool,
    span: egui::Rangef,
    pitch: f32,
}

impl<'a> Geometry<'a> {
    fn new(neck: &'a Neck, board: &Board, area: Rect) -> Self {
        let mut geo = Self {
            neck,
            area,
            frets: board.frets,
            lefty: board.lefty,
            physical: board.physical,
            span: egui::Rangef::NOTHING,
            pitch: area.height() / neck.wires.len() as f32,
        };
        for wire in [0, neck.wires.len() - 1] {
            geo.span.min = geo.span.min.min(geo.offset(wire, 0));
            geo.span.max = geo.span.max.max(geo.offset(wire, geo.frets));
        }
        geo
    }

    fn offset(&self, wire: usize, fret: i32) -> f32 {
        let dist = |f: i32| {
            if self.physical {
                1. - 2f32.powf(-f as f32 / 12.)
            } else {
                f as f32
            }
        };
        self.neck.length(wire) * (dist(fret) - dist(self.neck.neutral))
    }

    fn x(&self, wire: usize, fret: i32) -> f32 {
        let t = (self.offset(wire, fret) - self.span.min) / self.span.span();
        self.area.left() + self.area.width() * if self.lefty { 1. - t } else { t }
    }
    fn y(&self, wire: usize) -> f32 {
        self.area.bottom() - self.pitch * (wire as f32 + 0.5)
    }
    fn point(&self, wire: usize, fret: i32) -> Pos2 {
        let x = if fret == 0 {
            if self.lefty {
                self.area.right() + 28.
            } else {
                self.area.left() - 28.
            }
        } else {
            (self.x(wire, fret) + self.x(wire, fret - 1)) * 0.5
        };
        pos2(x, self.y(wire))
    }
    fn hit(&self, pt: Pos2) -> Option<Position> {
        if !self.area.y_range().contains(pt.y) {
            return None;
        }
        let wire =
            (((self.area.bottom() - pt.y) / self.pitch) as usize).min(self.neck.wires.len() - 1);
        let fret = (0..=self.frets).find(|&f| {
            if self.lefty {
                pt.x >= self.x(wire, f)
            } else {
                pt.x <= self.x(wire, f)
            }
        })?;
        Some(Position { wire, fret })
    }

    fn draw(&self, ui: &Ui) {
        let p = ui.painter();
        let last = self.neck.wires.len() - 1;
        let wood = if ui.visuals().dark_mode {
            Color32::from_rgb(58, 44, 36)
        } else {
            Color32::from_rgb(229, 211, 188)
        };
        let ink = ui.visuals().text_color();
        let dim = ui.visuals().weak_text_color();
        let end = |f| {
            [
                pos2(self.x(0, f), self.area.bottom()),
                pos2(self.x(last, f), self.area.top()),
            ]
        };
        let [a, b] = end(0);
        let [c, d] = end(self.frets);
        p.add(egui::Shape::convex_polygon(
            vec![a, b, d, c],
            wood,
            Stroke::NONE,
        ));
        let group = self.neck.layout.partners();
        if group > 1 {
            for first in (0..=last).step_by(2 * group) {
                let last_in_group = first + group - 1;
                let y = self.y(last_in_group) - self.pitch * 0.5;
                let x0 = self.x(first, 0);
                let x1 = self.x(first, self.frets);
                p.rect_filled(
                    Rect::from_min_max(
                        pos2(x0.min(x1), y),
                        pos2(x0.max(x1), y + self.pitch * group as f32),
                    ),
                    0.,
                    Color32::from_black_alpha(34),
                );
            }
        }
        for f in 0..=self.frets {
            let label = if f == 0 {
                "Open".to_owned()
            } else {
                f.to_string()
            };
            let x = self.point(last, f).x;
            let marker = matches!(f % 12, 0 | 3 | 5 | 7 | 9);
            p.text(
                pos2(x, self.area.top() - 15.),
                Align2::CENTER_CENTER,
                label,
                FontId::monospace(13.),
                if marker { ink } else { dim },
            );
            let line: Vec<_> = std::iter::once(end(f)[0])
                .chain((0..=last).map(|i| pos2(self.x(i, f), self.y(i))))
                .chain(std::iter::once(end(f)[1]))
                .collect();
            p.add(egui::Shape::line(
                line,
                Stroke::new(
                    if f == 0 { 4. } else { 1.5 },
                    if f == 0 {
                        ink
                    } else {
                        dim.gamma_multiply(0.74)
                    },
                ),
            ));
            if f > 0 && marker {
                let offsets: &[f32] = if f % 12 == 0 { &[-0.23, 0.23] } else { &[0.] };
                for off in offsets {
                    let center = pos2(
                        egui::lerp(self.point(0, f).x..=x, 0.5 - off),
                        self.area.center().y + self.area.height() * off,
                    );
                    p.circle_filled(
                        center,
                        (self.pitch * 0.19).min(9.),
                        ink.gamma_multiply(0.26),
                    );
                }
            }
        }
        for (i, wire) in self.neck.wires.iter().enumerate() {
            let y = self.y(i);
            let width = (0.7 + wire.gauge * 0.034).min(4.5);
            p.line_segment(
                [pos2(self.x(i, 0), y), pos2(self.x(i, self.frets), y)],
                (width, ink.gamma_multiply(0.48)),
            );
            let side = if self.lefty {
                self.area.left() - 16.
            } else {
                self.area.right() + 16.
            };
            p.text(
                pos2(side, y),
                Align2::CENTER_CENTER,
                self.neck.layout.id(i),
                FontId::monospace(12.),
                dim,
            );
        }
    }
}

impl Board {
    // Keep the most recently picked string in focus for the single-string graph.
    pub(super) fn group(&self, layout: Layout) -> usize {
        if self.link_courses {
            layout.partners()
        } else {
            1
        }
    }

    pub fn select(&mut self, pos: Position, add: bool, layout: Layout) {
        let group = self.group(layout);
        let same = |p: Position| p.wire / group == pos.wire / group;
        if !add {
            self.others.clear();
        } else if same(self.selection) && self.selection.fret == pos.fret {
            if let Some(prev) = self.others.pop() {
                self.selection = prev;
            }
            return;
        } else {
            let remove = self.others.iter().any(|p| same(*p) && p.fret == pos.fret);
            self.others.retain(|p| !same(*p));
            if remove {
                return;
            }
            if !same(self.selection) {
                self.others.push(self.selection);
            }
        }
        self.selection = pos;
    }

    pub fn notes(&self, layout: Layout) -> impl Iterator<Item = Position> + '_ {
        let group = self.group(layout);
        std::iter::once(self.selection)
            .chain(self.others.iter().copied())
            .flat_map(move |pos| {
                let first = pos.wire / group * group;
                (first..first + group).map(move |wire| Position { wire, ..pos })
            })
    }

    pub fn controls(&mut self, ui: &mut Ui, layout: Layout) {
        ui.label("Frets");
        ui.add(
            egui::DragValue::new(&mut self.frets)
                .min_size(number_size(ui, "88"))
                .range(5..=30),
        );
        self.limit_frets();
        ui.checkbox(&mut self.physical, "True spacing")
            .on_hover_text("Use actual fret distances instead of even columns");
        ui.checkbox(&mut self.lefty, "Left-handed");
        if layout.partners() > 1
            && ui
                .checkbox(&mut self.link_courses, "Play whole course")
                .on_hover_text(
                    "Play all partners at the same fret. Turn off to select individual strings.",
                )
                .changed()
        {
            self.select(self.selection, false, layout);
        }
    }

    fn limit_frets(&mut self) {
        self.selection.fret = self.selection.fret.min(self.frets);
        self.others.retain(|p| p.fret <= self.frets);
    }

    pub fn show(&mut self, ui: &mut Ui, neck: &Neck, reference: f32) -> bool {
        let rows = neck.wires.len() as f32;
        let pitch = ((ui.available_height() - 315.).min(ui.available_height() * 0.51) / rows)
            .clamp(if rows > 8. { 23. } else { 29. }, 136.);
        let (outer, response) = ui.allocate_exact_size(
            vec2(ui.available_width(), rows * pitch + 33.),
            Sense::click_and_drag(),
        );
        let (l, r) = if self.lefty { (32., 56.) } else { (56., 32.) };
        let area = Rect::from_min_max(outer.min + vec2(l, 27.), outer.max - vec2(r, 6.));
        let g = Geometry::new(neck, self, area);
        g.draw(ui);
        let clicked = response.clicked();
        let hovered = response.hover_pos().and_then(|pt| g.hit(pt));
        if let Some(pos) = hovered {
            let wire = neck.wires[pos.wire];
            let midi = wire.note + pos.fret;
            if response.clicked() || response.dragged() {
                self.select(pos, clicked && ui.input(|i| i.modifiers.shift), neck.layout);
            }
            if response.secondary_clicked() {
                self.key.root = midi.rem_euclid(12) as usize;
            }
            response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("{}   ·   {:.2} Hz   ·   fret {}\nShift-click to add or remove a note · Space to pluck\nRight-click to set key",tuner::label(midi),wire.hz(pos.fret,reference),pos.fret));
        }
        let highlight = hovered.map(|p| neck.wires[p.wire].note + p.fret);
        for (wire, s) in neck.wires.iter().enumerate() {
            for fret in 0..=self.frets {
                let pos = Position { wire, fret };
                self.dot(ui, &g, pos, s.note + fret, highlight);
            }
        }
        clicked && hovered.is_some()
    }

    fn dot(&self, ui: &Ui, g: &Geometry, pos: Position, note: i32, highlight: Option<i32>) {
        let Position { wire, fret } = pos;
        let degree = self.key.degree(note);
        let selected = self.selection == pos;
        let member = self.notes(g.neck.layout).any(|p| p == pos);
        let lit = highlight == Some(note) || member;
        let in_key = self.key.degrees[degree];
        if !(in_key || lit || fret == 0) {
            return;
        }
        let width = if fret == 0 {
            46.
        } else {
            (g.x(wire, fret) - g.x(wire, fret - 1)).abs()
        };
        let radius = (width.min(g.pitch) * 0.415).min(34.);
        let center = g.point(wire, fret);
        let p = ui.painter();
        let (fill, ink) = if !in_key {
            (plot_bg(ui), ui.visuals().text_color())
        } else {
            (scales::interval_color(degree), Color32::BLACK)
        };
        p.circle_filled(center, radius, fill);
        if lit {
            p.circle_stroke(
                center,
                radius + 1.5,
                (
                    2.,
                    if selected {
                        trace_color(ui, BLUE)
                    } else if member {
                        trace_color(ui, GOLD)
                    } else {
                        ui.visuals().text_color()
                    },
                ),
            );
        }
        let caption = if fret == 0 {
            self.key.spelling(note)
        } else {
            self.key.caption(note).to_owned()
        };
        let size = if fret == 0 {
            (radius * 1.1).clamp(10., 15.)
        } else {
            (radius * 1.12).min(24.)
        };
        p.text(
            center,
            Align2::CENTER_CENTER,
            caption,
            FontId::proportional(size),
            ink,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chord_tracks_focus_and_allows_only_one_fret_per_physical_string() {
        let mut board = Board::default();
        let layout = Layout {
            bass: false,
            count: 6,
        };
        let pos = |wire, fret| Position { wire, fret };
        board.select(pos(0, 3), false, layout);
        board.select(pos(1, 2), true, layout);
        board.select(pos(2, 0), true, layout);
        board.select(pos(1, 7), true, layout);
        assert_eq!(board.notes(layout).count(), 3);
        assert!(!board.notes(layout).any(|p| p == pos(1, 2)));
        board.select(pos(2, 0), true, layout);
        assert!(board.selection == pos(1, 7));
        board.select(pos(1, 7), true, layout);
        assert!(board.selection == pos(0, 3));
        board.select(pos(1, 12), true, layout);
        board.select(pos(2, 8), true, layout);
        board.frets = 5;
        board.limit_frets();
        assert!(board.notes(layout).all(|p| p.fret <= 5));
        board.select(pos(4, 4), false, layout);
        assert_eq!(board.notes(layout).count(), 1);
    }

    #[test]
    fn fanned_frets_align_at_neutral_and_all_notes_hit_their_own_targets() {
        let mut neck = Neck::new(Layout {
            bass: true,
            count: 12,
        });
        neck.fan = true;
        for lefty in [true, false] {
            let board = Board {
                lefty,
                physical: true,
                ..Default::default()
            };
            let g = Geometry::new(
                &neck,
                &board,
                Rect::from_min_size(pos2(55., 30.), vec2(810., 276.)),
            );
            assert_eq!(g.x(0, 7), g.x(11, 7));
            assert_ne!(g.x(0, 0), g.x(11, 0));
            for i in 0..12 {
                for f in 0..=board.frets {
                    let pos = g.hit(g.point(i, f)).unwrap();
                    assert_eq!((pos.wire, pos.fret), (i, f));
                }
            }
        }
    }
}
