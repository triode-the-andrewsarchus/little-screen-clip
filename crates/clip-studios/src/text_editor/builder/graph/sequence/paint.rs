//! Sticky lifelines and independent hit targets for structure, messages
//! and participant headings. Screen and pointer positions share this grid.
use super::*;
use crate::text_editor::builder::drawing::drag_arrow;
use clip_ui::{ui_appearance::WorkbenchColors, ui_ext::trace_ink};
use egui::Painter;
mod handles;

struct Row {
    hit: Drag,
    rect: Rect,
}
struct Grid {
    rect: Rect,
    top: f32,
    step: f32,
    scale: f32,
    xs: Vec<f32>,
    rows: Vec<Row>,
    groups: Vec<Rect>,
}

impl Grid {
    fn allocate(ui: &mut Ui, lanes: &Lanes, scale: f32, height: f32) -> (Self, egui::Response) {
        let n = lanes.order.len();
        let zoom = scale;
        let header = if lanes.teams.is_empty() { 54. } else { 81. };
        let mut y = header;
        let mut rows = vec![];
        for event in &lanes.events {
            let (hit, h) = match *event {
                Event::Message(i) => (
                    Drag::Message(i),
                    if lanes.messages[i].note.is_some() {
                        84.
                    } else {
                        58.
                    },
                ),
                Event::Band(i) => (
                    Drag::Band(i),
                    match lanes.bands[i].kind {
                        BandKind::Note => 42.,
                        BandKind::End => 23.,
                        _ => 34.,
                    },
                ),
            };
            let rect = Rect::from_min_size(pos2(0., y), vec2(0., h));
            rows.push(Row { hit, rect });
            y += h;
        }
        let fit = ((height - 2.) / (y + 16.))
            .min((ui.available_width() - 32.) / (184. * n as f32))
            .clamp(0.83, 1.);
        let scale = (fit * zoom).max(0.66);
        // Keep all three common lifelines visible even beside a narrow
        // inspector. Further columns scroll with headers and rows together.
        let natural = ((ui.available_width() - 32.) / n as f32).clamp(96., 184. * fit);
        let width = (natural * zoom * n as f32 + 32.).max(ui.available_width());
        let step = (width - 32.) / n as f32;
        let (rect, response) = ui.allocate_exact_size(
            vec2(width, ((y + 16.) * scale).max(height - 1.)),
            Sense::click_and_drag(),
        );
        for row in &mut rows {
            row.rect = Rect::from_min_size(
                rect.min + vec2(0., row.rect.top() * scale),
                vec2(width, row.rect.height() * scale),
            );
        }
        let mut xs = vec![0.; n];
        for (slot, &i) in lanes.order.iter().enumerate() {
            xs[i] = rect.left() + 32. + step * (slot as f32 + 0.5);
        }
        let top = ui.clip_rect().top().max(rect.top()) + header * scale;
        let mut grid = Self {
            rect,
            top,
            step,
            scale,
            xs,
            rows,
            groups: vec![],
        };
        grid.groups = lanes
            .teams
            .iter()
            .map(|team| {
                let rect = team
                    .members
                    .iter()
                    .map(|&i| grid.header(i))
                    .fold(Rect::NOTHING, Rect::union);
                rect.translate(vec2(0., -34. * scale))
                    .shrink2(vec2(0., 9. * scale))
            })
            .collect();
        (grid, response)
    }
    fn header(&self, i: usize) -> Rect {
        Rect::from_center_size(
            pos2(self.xs[i], self.top - 26. * self.scale),
            vec2(self.step.min(218. * self.scale) - 12., 40. * self.scale),
        )
    }
    fn pick(&self, at: Pos2) -> Option<Drag> {
        if !self.rect.contains(at) {
            return None;
        }
        if let Some(i) = self.groups.iter().position(|r| r.contains(at)) {
            return Some(Drag::Team(i));
        }
        if at.y <= self.top {
            return (0..self.xs.len())
                .find(|&i| self.header(i).contains(at))
                .map(Drag::Participant);
        }
        self.rows
            .iter()
            .find(|r| r.rect.contains(at))
            .map(|r| r.hit)
    }

    fn row_y(&self, k: usize) -> f32 {
        self.rows.get(k).map_or_else(
            || self.rows.last().map_or(self.top, |r| r.rect.bottom()),
            |r| r.rect.top(),
        )
    }

    fn arrow_path(&self, [a, b]: [Pos2; 2], handles: bool) -> (Vec<Pos2>, Pos2, f32) {
        let (mut points, center, width) = if a.x == b.x {
            let sign = if self.rect.right() - a.x < 86. * self.scale {
                -1.
            } else {
                1.
            };
            let turn = vec2(sign * 48. * self.scale, 0.);
            (vec![a, a + turn, b + turn, b], a, self.step - 8.)
        } else {
            (
                vec![a, b],
                a.lerp(b, 0.5),
                (a.x - b.x).abs() - 14. * self.scale,
            )
        };
        if handles {
            // Terminate the shaft on the grip rim so the arrowhead remains visible.
            let last = points.len() - 1;
            points[0] = a + (points[1] - a).normalized() * 7.;
            points[last] = b + (points[last - 1] - b).normalized() * 7.;
        }
        (points, center, width)
    }

    fn reveal(&self, ui: &mut Ui, target: Drag, graph: &Graph) {
        let rect = match target {
            Drag::Team(i) => self.groups[i],
            Drag::Participant(i) => self.header(i),
            _ => {
                let Some(row) = self.rows.iter().find(|r| r.hit == target) else {
                    return;
                };
                let mut r = row.rect;
                r.min.y -= self.top - ui.clip_rect().top();
                r.min.x = ui.clip_rect().left();
                r.max.x = ui.clip_rect().right();
                if let Drag::Message(i) = target {
                    let e = &graph.links[i];
                    let (x, y) = (self.xs[e.from], self.xs[e.to]);
                    r.min.x = x.min(y) - 44.;
                    r.max.x = x.max(y) + 44.;
                    if r.width() > ui.clip_rect().width() {
                        r.min.x = x - 64.;
                        r.max.x = x + 64.;
                    }
                }
                r
            }
        };
        ui.scroll_to_rect(rect, None);
    }
}

struct Stage<'a> {
    grid: &'a Grid,
    paint: Painter,
    graph: &'a Graph,
    s: &'a str,
    hover: Option<Drag>,
    column: Option<usize>,
    colors: WorkbenchColors,
}
impl Graph {
    pub(super) fn timeline(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        v: &mut View,
        height: f32,
    ) -> Option<String> {
        let zoom = 1.13_f32.powi(v.steps as i32);
        let (grid, response) = Grid::allocate(ui, &self.lanes, zoom, height);
        if let Some(target) = self.lanes.reveal.take() {
            grid.reveal(ui, target, self);
            response.request_focus();
        }
        let pointer =
            clip_ui::ui_ext::drag_position(ui, &response).or_else(|| response.hover_pos());
        let hover = pointer
            .filter(|pt| ui.clip_rect().contains(*pt))
            .and_then(|pt| grid.pick(pt));
        let plus = pointer.and_then(|pt| grid.plus_at(self, ui.clip_rect(), pt));
        if response.dragged() {
            drawing::scroll_edges(ui, &response);
        }
        if hover.is_some() || self.lanes.handle.is_some() {
            ui.ctx().set_cursor_icon(if response.dragged() {
                egui::CursorIcon::Grabbing
            } else if plus.is_some() || self.board.connect.is_some() {
                egui::CursorIcon::PointingHand
            } else {
                egui::CursorIcon::Grab
            });
        }
        let edit = self.interact_timeline(ui, s, v, &grid, &response, hover);
        let stage = Stage {
            paint: ui.painter_at(grid.rect),
            grid: &grid,
            graph: self,
            s,
            hover,
            column: pointer
                .filter(|p| ui.clip_rect().contains(*p))
                .and_then(|p| grid.column(p)),
            colors: WorkbenchColors::from_palette(p),
        };
        stage.draw();
        if let Some(pt) = pointer
            && (response.dragged() || self.board.connect.is_some())
        {
            stage.feedback(pt, v.moving);
        } else if let Some(i) = plus {
            response.on_hover_text(if self.lanes.messages[i].kind == Delivery::Call {
                "Send from the receiver inside this call"
            } else {
                "Continue from the receiver after this message"
            });
        } else if let Some(target) = hover {
            stage.tip(&response, target, v.moving);
        }
        edit
    }
}

impl Stage<'_> {
    fn draw(&self) {
        let g = self.grid;
        let c = &self.colors;
        self.paint.rect_filled(g.rect, 5., c.recessed);
        for &x in &g.xs {
            self.paint.extend(egui::Shape::dashed_line(
                &[pos2(x, g.top), pos2(x, g.rect.bottom())],
                Stroke::new(1., c.text_muted.gamma_multiply(0.6)),
                5.,
                4.,
            ));
        }
        let lanes = &self.graph.lanes;
        let projected = self
            .column
            .filter(|_| lanes.handle.is_some() && !lanes.triggers.is_empty())
            .map(|to| self.graph.activities(vec![], Some(to)));
        for a in projected.as_deref().unwrap_or(&lanes.activations) {
            self.activation(a);
        }
        for row in &g.rows {
            if row.rect.bottom() <= g.top || !self.paint.clip_rect().intersects(row.rect) {
                continue;
            }
            match row.hit {
                Drag::Band(i) => self.band(row, i),
                Drag::Message(i) => self.arrow(row, i),
                _ => {}
            }
        }
        self.row_controls();
        self.timing_marker();
        self.headers();
    }
    fn activation(&self, a: &Activity) {
        if a.start >= a.end {
            return;
        }
        let g = self.grid;
        let x = g.xs[a.lane] + a.depth.min(5) as f32 * 6. * g.scale;
        let color = self.colors.accent;
        let top = g.row_y(a.start) + if a.start == 0 { 0. } else { 24. * g.scale };
        let bottom = g.row_y(a.end) - 10. * g.scale;
        let r = Rect::from_min_max(pos2(x - 5. * g.scale, top), pos2(x + 5. * g.scale, bottom));
        self.paint.rect_filled(r, 2., self.colors.raised);
        self.paint.rect(
            r,
            2.,
            color.gamma_multiply(0.18),
            Stroke::new(1., color.gamma_multiply(0.7)),
            StrokeKind::Inside,
        );
    }

    fn headers(&self) {
        let g = self.grid;
        let k = g.scale;
        let c = &self.colors;
        let visible = self.paint.clip_rect();
        self.paint
            .rect_filled(g.rect.with_max_y(g.top), 5., c.recessed);
        self.paint
            .hline(g.rect.x_range(), g.top, Stroke::new(1., c.border_subtle));
        for (i, team) in self.graph.lanes.teams.iter().enumerate() {
            let region = g.groups[i];
            if !region.is_positive() {
                continue;
            }
            let bg = Color32::from_hex(Properties::text(self.s, &team.color)).unwrap_or(c.raised);
            self.paint.rect_filled(region, 3., bg);
            self.text(region, &team.name, 12., trace_ink(bg, c.text_primary));
            if self.hover == Some(Drag::Team(i)) || self.graph.lanes.selected_team == Some(i) {
                self.paint
                    .rect_stroke(region, 3., Stroke::new(2., c.accent), StrokeKind::Inside);
            }
        }
        for (i, node) in self.graph.nodes.iter().enumerate() {
            let r = g.header(i);
            if !visible.intersects(r) {
                continue;
            }
            let origin = self.graph.board.connect.is_some_and(|p| p.node == i);
            let selected = self.graph.selected_node == Some(i)
                || self.hover == Some(Drag::Participant(i))
                || origin;
            let bg = Color32::from_hex(Properties::text(self.s, &node.effective().fill))
                .unwrap_or(c.raised);
            let fg = trace_ink(bg, c.text_primary);
            let stroke = if selected {
                Stroke::new(if origin { 3. } else { 2. }, trace_ink(bg, c.accent))
            } else {
                Stroke::new(1., c.border)
            };
            let actor = self.graph.lanes.actors.contains(&i);
            let shape = if actor { Shape::Actor } else { Shape::Box };
            shape.paint(&self.paint, r, bg, stroke, k);
            let label = if actor {
                r.with_min_x(r.left() + 30. * k)
            } else {
                r
            };
            self.text(label, &node.name, 14., fg);
        }
    }

    fn text(&self, r: Rect, text: &str, size: f32, ink: Color32) {
        let mut job = egui::text::LayoutJob::simple_singleline(
            short(text, 140),
            FontId::proportional((size * self.grid.scale).max(12.)),
            ink,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width((r.width() - 12.).max(16.));
        let galley = self.paint.layout_job(job);
        self.paint
            .galley(r.center() - galley.size() * 0.5, galley, ink);
    }

    fn band(&self, row: &Row, i: usize) {
        let b = &self.graph.lanes.bands[i];
        let c = &self.colors;
        let active = self.hover == Some(row.hit) || self.graph.lanes.selected_band == Some(i);
        let ink = if b.kind == BandKind::Note {
            c.warning
        } else {
            c.accent
        };
        let r = row.rect.shrink2(vec2(5., 3.));
        let shade = if active {
            0.25
        } else if b.kind == BandKind::End {
            0.05
        } else {
            0.13
        };
        self.paint.rect_filled(r, 3., c.recessed);
        self.paint.rect_filled(r, 3., ink.gamma_multiply(shade));
        self.paint.rect_filled(r.with_max_x(r.left() + 3.), 1., ink);
        let text = if b.kind == BandKind::End {
            format!("End {}", b.title.trim_start_matches("end"))
        } else {
            b.title.clone()
        };
        let fg = if b.kind == BandKind::End {
            c.text_secondary
        } else {
            c.text_primary
        };
        self.text(r.intersect(self.paint.clip_rect()), &text, 12., fg);
    }

    fn arrow(&self, row: &Row, i: usize) {
        let g = self.grid;
        let c = &self.colors;
        let k = g.scale;
        let e = &self.graph.links[i];
        let meta = &self.graph.lanes.messages[i];
        let selected = self.graph.selected.is_some_and(|start| {
            i == start
                || self.graph.lanes.grouping && (start..=self.graph.lanes.through).contains(&i)
        });
        let r = row.rect;
        let paired = meta.mate.is_some() && meta.mate == self.graph.selected;
        if paired {
            let marker = Rect::from_center_size(pos2(r.left() + 16., r.center().y), vec2(23., 22.));
            self.paint
                .rect_filled(marker, 5., c.accent.gamma_multiply(0.26));
            self.paint.rect_stroke(
                r.shrink(1.),
                4.,
                Stroke::new(1.5, c.accent.gamma_multiply(0.65)),
                StrokeKind::Inside,
            );
        }
        if self.hover == Some(row.hit) || selected {
            self.paint.rect_filled(
                r.shrink(1.),
                4.,
                c.accent.gamma_multiply(if selected { 0.16 } else { 0.08 }),
            );
        }
        let ink = Color32::from_hex(Properties::text(self.s, &e.props.stroke))
            .map_or(c.accent, |ink| trace_ink(c.recessed, ink));
        let ends = g.grips(self.graph.preview_ends(i, self.column), r);
        let handles =
            self.graph.selected == Some(i) && self.graph.editable_ends_for_message(i).is_some();
        let (points, center, width) = g.arrow_path(ends, handles);
        let stroke = Stroke::new(if selected { 2.8 } else { 1.8 }, ink);
        self.line(&points, e, meta, stroke);
        let number = pos2(r.left() + 16., ends[0].y - 9. * k);
        self.paint.text(
            number,
            Align2::CENTER_CENTER,
            i + 1,
            FontId::monospace((11. * k).max(10.5)),
            c.text_secondary,
        );
        let label = Rect::from_center_size(center - vec2(0., 14.) * k, vec2(width, 20. * k));
        let label = label.intersect(self.paint.clip_rect().shrink2(vec2(30., 0.)));
        if !e.label.is_empty() && label.width() >= 30. {
            self.paint
                .rect_filled(label, 3., c.recessed.gamma_multiply(0.94));
            self.text(label, &e.label, 13.5, c.text_primary);
        }
        if let Some(note) = meta.note_text(self.s) {
            let r = Rect::from_center_size(
                pos2(center.x, row.rect.bottom() - 14. * k),
                vec2(width, 22. * k),
            );
            self.paint.rect_filled(r, 3., c.raised);
            self.paint.rect_filled(r, 3., c.warning.gamma_multiply(0.2));
            self.text(r, note, 12., c.text_primary);
        }
    }
    fn line(&self, points: &[Pos2], e: &Link, meta: &Message, stroke: Stroke) {
        if e.reply {
            self.paint
                .extend(egui::Shape::dashed_line(points, stroke, 6., 4.));
        } else {
            self.paint.add(egui::Shape::line(points.to_vec(), stroke));
        }
        let head = |tip: Pos2, other: Pos2| {
            let along = (other - tip).normalized() * 10. * self.grid.scale;
            let side = along.rot90() * 0.46;
            let end = tip + along;
            if meta.asynchronous {
                self.paint.line_segment([tip, end - side], stroke);
            } else {
                self.paint.add(egui::Shape::convex_polygon(
                    vec![tip, end - side, end + side],
                    stroke.color,
                    Stroke::NONE,
                ));
            }
        };
        let n = points.len();
        if e.arrow != Arrow::Line {
            head(points[n - 1], points[n - 2]);
        }
        if e.arrow == Arrow::Both {
            head(points[0], points[1]);
        }
    }

    fn feedback(&self, pt: Pos2, moving: bool) {
        let g = self.grid;
        let stroke = Stroke::new(2., self.colors.accent);
        if self.graph.lanes.handle.is_some()
            && let Some(i) = self.graph.selected
        {
            self.rewire(i);
            return;
        }
        let armed = self.graph.board.connect.map(|p| Drag::Participant(p.node));
        match self.graph.lanes.drag.or(armed) {
            Some(Drag::Participant(i)) if moving => {
                let x = g.header(i).center().x;
                let r = g.header(i).translate(vec2(pt.x - x, 0.));
                self.paint.rect_filled(r, 5., self.colors.raised);
                self.paint.rect_stroke(r, 5., stroke, StrokeKind::Inside);
                self.text(r, &self.graph.nodes[i].name, 14., self.colors.text_primary);
            }
            Some(Drag::Participant(i)) => {
                self.send_preview(i, pt, stroke);
            }
            Some(Drag::Message(_)) => {
                self.paint.hline(g.rect.x_range(), pt.y, stroke);
            }
            _ => {}
        }
    }
    fn send_preview(&self, i: usize, pt: Pos2, stroke: Stroke) {
        let header = self.grid.header(i);
        if let Some(Drag::Participant(j)) = self.hover
            && j != i
        {
            let other = self.grid.header(j);
            let y = header.bottom() + 8.;
            let a = pos2(header.center().x, y);
            let b = pos2(other.center().x, y);
            self.paint.line_segment([header.center_bottom(), a], stroke);
            self.paint.line_segment([other.center_bottom(), b], stroke);
            drag_arrow(&self.paint, a, b, stroke);
        } else if !header.contains(pt) && self.graph.lanes.drag.is_some() {
            let start = header.intersects_ray_from_center((pt - header.center()).normalized());
            drag_arrow(&self.paint, start, pt, stroke);
        }
    }

    fn tip(&self, response: &egui::Response, target: Drag, moving: bool) {
        let text = match target {
            Drag::Participant(i) => {
                let help = if moving {
                    "Drag to reorder"
                } else {
                    "Drag to send a message"
                };
                format!("{} · {help}", self.graph.nodes[i].name)
            }
            Drag::Message(i) => {
                let e = &self.graph.links[i];
                format!(
                    "{} → {}   {}",
                    self.graph.nodes[e.from].name,
                    self.graph.nodes[e.to].name,
                    short(&e.label, 160)
                )
            }
            Drag::Band(i) => short(&self.graph.lanes.bands[i].title, 160),
            Drag::Team(i) => format!("{} · Edit group", self.graph.lanes.teams[i].name),
        };
        response.clone().on_hover_text(text);
    }
}
