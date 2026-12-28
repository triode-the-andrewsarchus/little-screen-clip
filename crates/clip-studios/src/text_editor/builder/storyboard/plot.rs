use super::*;
use clip_ui::ui_appearance::WorkbenchColors;

mod actions;
mod paint;

const GUTTER: f32 = 10.;
const HEADER: f32 = 45.;
const CARD: f32 = 90.;
const EVENT: f32 = 54.;

struct Layout {
    rect: Rect,
    sections: Vec<Rect>,
    cards: Vec<Rect>,
    events: Vec<Vec<Rect>>,
    scores: Rect,
    axis: Rect,
    stacked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Section(usize),
    Item { group: usize, slot: usize },
    Event(usize, usize),
}

impl Layout {
    fn size(board: &Board, area: Vec2) -> Vec2 {
        let groups = board.groups.len() as f32;
        let columns = board
            .groups
            .iter()
            .map(|g| g.items.len().max(1))
            .sum::<usize>() as f32;
        let (w, h) = match board.kind {
            Kind::Kanban => {
                let n = board
                    .groups
                    .iter()
                    .map(|g| g.items.len())
                    .max()
                    .unwrap_or(0);
                (groups * 202., CARD * n as f32 + 42.)
            }
            Kind::Journey => (28. + columns * 174., 231.),
            Kind::Timeline => {
                let n = board
                    .items
                    .iter()
                    .map(|t| t.events().len())
                    .max()
                    .unwrap_or(0);
                (columns * 180., 160. + n as f32 * EVENT)
            }
        };
        area.max(vec2(w + GUTTER * (groups + 1.), h + HEADER + 2. * GUTTER))
    }

    fn new(board: &Board, rect: Rect, clip: Rect) -> Self {
        let stacked = board.kind == Kind::Kanban;
        let compact = rect.height() < 360.;
        let scores = Rect::from_min_max(
            rect.min + vec2(38., HEADER + if compact { 118. } else { 134. }),
            rect.max - vec2(12., if compact { 24. } else { 31. }),
        );
        let left = rect.left().max(clip.left());
        let axis = if board.kind == Kind::Journey {
            Rect::from_min_max(
                pos2(left, scores.top() - 20.),
                pos2(left + 30., scores.bottom() + 20.),
            )
        } else {
            Rect::NOTHING
        };
        let mut layout = Self {
            rect,
            sections: vec![],
            cards: vec![],
            events: vec![],
            scores,
            axis,
            stacked,
        };
        let left = if board.kind == Kind::Journey { 28. } else { 0. };
        let lanes = |g: &Section| if stacked { 1 } else { g.items.len().max(1) };
        let count = board.groups.iter().map(lanes).sum::<usize>() as f32;
        let width = (rect.width() - left - GUTTER * (board.groups.len() + 1) as f32) / count;
        let mut x = rect.left() + left + GUTTER;
        for group in &board.groups {
            let w = width * lanes(group) as f32;
            let section = Rect::from_min_size(
                pos2(x, rect.top() + GUTTER),
                vec2(w, rect.height() - GUTTER * 2.),
            );
            layout.sections.push(section);
            for (n, i) in group.items.clone().enumerate() {
                let card = layout.item_rect(section, n, width);
                let count = board.items[i].events().len();
                layout.cards.push(card);
                layout.events.push(
                    (0..count)
                        .map(|j| {
                            let pos = card.left_bottom() + vec2(14., 34. + j as f32 * EVENT);
                            Rect::from_min_size(pos, vec2(card.width() - 14., EVENT - 9.))
                        })
                        .collect(),
                );
            }
            x += w + GUTTER;
        }
        layout
    }

    fn item_rect(&self, r: Rect, n: usize, w: f32) -> Rect {
        let delta = if self.stacked {
            vec2(0., n as f32 * CARD)
        } else {
            vec2(n as f32 * w, 0.)
        };
        let start = r.min + vec2(8., HEADER) + delta;
        Rect::from_min_size(start, vec2(w - 16., CARD - 10.))
    }

    fn focus_rect(&self, pick: Pick) -> Rect {
        match pick {
            Pick::Link(i) => {
                let r = self.sections[i];
                Rect::from_min_size(r.min, vec2(r.width().min(180.), HEADER))
            }
            Pick::Port(Port { node, row: Some(j) }) => self.events[node][j],
            Pick::Port(port) => self.cards[port.node],
        }
    }

    fn score_y(&self, n: u8) -> f32 {
        self.scores.bottom() - self.scores.height() * n as f32 / 5.
    }

    fn at_y(&self, y: f32) -> u8 {
        ((self.scores.bottom() - y) / self.scores.height() * 5.)
            .round()
            .clamp(0., 5.) as u8
    }

    fn group(&self, pt: Pos2) -> Option<usize> {
        if self.axis.contains(pt) {
            return None;
        }
        self.sections
            .iter()
            .position(|r| r.expand(GUTTER * 0.5).contains(pt))
    }
    fn column(&self, board: &Board, g: usize, pt: Pos2) -> Option<usize> {
        board.groups[g]
            .items
            .clone()
            .find(|&i| self.cards[i].expand(8.).x_range().contains(pt.x))
    }
    fn hit(&self, board: &Board, pt: Pos2) -> Option<Drag> {
        let g = self.group(pt)?;
        let group = &board.groups[g];
        if pt.y < self.sections[g].top() + HEADER || group.items.is_empty() {
            return Some(Drag::Group(g));
        }
        if self.stacked {
            return group
                .items
                .clone()
                .find(|&i| self.cards[i].contains(pt))
                .map(Drag::Item);
        }
        let i = self.column(board, g, pt)?;
        if self.cards[i].contains(pt) {
            return Some(Drag::Item(i));
        }
        if let Details::Step(step) = &board.items[i].body
            && self.scores.expand(18.).contains(pt)
        {
            let center = pos2(self.cards[i].center().x, self.score_y(step.score));
            let offset = if pt.distance(center) <= 18. {
                pt.y - center.y
            } else {
                0.
            };
            return Some(Drag::Score(i, self.at_y(pt.y - offset), offset));
        }
        self.events[i]
            .iter()
            .position(|r| r.contains(pt))
            .map(|j| Drag::Event(i, j))
    }

    fn target(&self, board: &Board, drag: Drag, pt: Pos2) -> Option<Place> {
        let group = self.group(pt)?;
        match drag {
            Drag::Item(from) => {
                let items = &board.groups[group].items;
                let slot = items
                    .clone()
                    .find(|&i| {
                        let c = self.cards[i].center();
                        if self.stacked { pt.y < c.y } else { pt.x < c.x }
                    })
                    .unwrap_or(items.end);
                (board.group(from) != group || !same(from, slot))
                    .then_some(Place::Item { group, slot })
            }
            Drag::Group(from) => {
                board.groups[from].heading.as_ref()?;
                let slot = group + usize::from(pt.x >= self.sections[group].center().x);
                let to = slot - usize::from(from < slot);
                (from != to && board.groups[to].heading.is_some()).then_some(Place::Section(to))
            }
            Drag::Event(i, j) => {
                let dest = self.column(board, group, pt)?;
                let slot = self.events[dest].partition_point(|r| r.center().y < pt.y);
                (i != dest || !same(j, slot)).then_some(Place::Event(dest, slot))
            }
            Drag::Score(..) => None,
        }
    }
}

// Inserting immediately before or after oneself leaves the list unchanged.
fn same(from: usize, slot: usize) -> bool {
    slot == from || slot == from + 1
}

impl Drag {
    fn pick(self) -> Pick {
        match self {
            Self::Item(i) | Self::Score(i, ..) => Pick::from(i),
            Self::Group(i) => Pick::Link(i),
            Self::Event(i, j) => event(i, j),
        }
    }
}

impl Board {
    pub(super) fn canvas(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        let available = vec2(
            ui.available_width().max(100.),
            drawing::canvas_height(ui, view),
        );
        let size = Layout::size(self, available);
        egui::ScrollArea::both()
            .id_salt("mermaid_sections")
            .max_height(available.y)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
                let layout = Layout::new(self, rect, ui.clip_rect());
                let pt = drawing::drag_position(ui, &response)
                    .or_else(|| response.hover_pos())
                    .filter(|pt| ui.clip_rect().contains(*pt));
                let hover = pt.and_then(|point| layout.hit(self, point));
                if std::mem::take(&mut self.reveal) {
                    response.request_focus();
                    ui.scroll_to_rect_animation(
                        layout.focus_rect(self.selected).expand(7.),
                        None,
                        egui::style::ScrollAnimation::none(),
                    );
                }
                let change = self.pointer(ui, &response, &layout, s, view);
                let target = self
                    .drag
                    .zip(pt)
                    .and_then(|(drag, pos)| layout.target(self, drag, pos));
                let display = paint::Scene {
                    board: self,
                    layout: &layout,
                    paint: ui.painter_at(rect),
                    palette: p,
                    colors: WorkbenchColors::from_palette(p),
                    hover,
                };
                display.paint(target, pt);
                if self.drag.is_none() {
                    self.insert_buttons(ui, &layout, p);
                }
                self.affordance(response, hover, target);
                change
            })
            .inner
    }

    fn pointer(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        layout: &Layout,
        s: &str,
        view: &mut View,
    ) -> Option<String> {
        if self.key(ui, response, layout) {
            return None;
        }
        if let Some(pt) = drawing::press(ui, response) {
            if let Some(hit) = layout.hit(self, pt) {
                let rename = response.double_clicked() && self.selected == hit.pick();
                self.select(hit.pick());
                if response.clicked() {
                    if let Drag::Score(i, n, _) = hit {
                        return self.score(s, i, n, view);
                    }
                    if rename {
                        self.begin(
                            Entry::Rename(hit.pick()),
                            layout.anchor(hit.pick(), ui.clip_rect()),
                        );
                    }
                } else {
                    self.drag = Some(hit);
                }
            } else if let Some(g) = layout.group(pt) {
                self.select(Pick::Link(g));
            }
        }
        if response.dragged() && !matches!(self.drag, None | Some(Drag::Score(..))) {
            drawing::scroll_edges(ui, response);
        }
        self.finish_drag(ui, layout, response, s, view)
    }

    fn finish_drag(
        &mut self,
        ui: &Ui,
        layout: &Layout,
        response: &egui::Response,
        s: &str,
        view: &mut View,
    ) -> Option<String> {
        let drag = self.drag?;
        if response.drag_stopped() {
            self.cancel();
            let pt =
                drawing::drag_position(ui, response).filter(|pt| ui.clip_rect().contains(*pt))?;
            if let Drag::Score(i, _, offset) = drag {
                return self.score(s, i, layout.at_y(pt.y - offset), view);
            }
            return self.place(s, view, drag, layout.target(self, drag, pt)?);
        }
        if let Drag::Score(i, _, offset) = drag
            && let Some(pt) = response.interact_pointer_pos()
        {
            self.drag = Some(Drag::Score(i, layout.at_y(pt.y - offset), offset));
        }
        None
    }
    fn place(&mut self, s: &str, view: &mut View, drag: Drag, target: Place) -> Option<String> {
        match (drag, target) {
            (Drag::Group(from), Place::Section(to)) => self.move_group(s, view, from, to),
            (Drag::Item(i), Place::Item { group, slot }) => self.move_item(s, view, i, group, slot),
            (Drag::Event(i, j), Place::Event(a, b)) => {
                self.move_event(s, view, (i, j), Some((a, b)))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board_layout(source: &str) -> (Board, Layout) {
        let b = Board::read(source).unwrap();
        let size = Layout::size(&b, vec2(300., 260.));
        let layout = Layout::new(&b, Rect::from_min_size(Pos2::ZERO, size), Rect::EVERYTHING);
        (b, layout)
    }

    #[test]
    fn scrolled_score_scale_blocks_hidden_hits_and_preserves_face_offset() {
        let (b, initial) = board_layout("journey\n  A: 5\n  B: 4\n  C: 3\n");
        let clip = Rect::from_min_size(pos2(221., 0.), vec2(300., 296.));
        let layout = Layout::new(&b, initial.rect, clip);
        let center = pos2(layout.cards[1].center().x, layout.score_y(4));
        let edge = center + vec2(0., 14.);
        assert_eq!(layout.at_y(edge.y), 3);
        assert_eq!(layout.hit(&b, edge), Some(Drag::Score(1, 4, 14.)));
        assert_eq!(layout.hit(&b, pos2(236., edge.y)), None);
    }

    #[test]
    fn section_marker_uses_the_nearest_gap_and_skips_the_origin() {
        let (b, layout) = board_layout("kanban\n  Alpha\n    a\n  Beta\n  Gamma\n    c\n");
        let source = Drag::Group(0);
        let left = |i: usize| layout.sections[i].left_center() + vec2(10., 0.);
        let right = |i: usize| layout.sections[i].right_center() - vec2(10., 0.);
        assert_eq!(layout.target(&b, source, left(1)), None);
        assert_eq!(layout.target(&b, source, right(1)), Some(Place::Section(1)));
        assert_eq!(layout.target(&b, source, left(2)), Some(Place::Section(1)));
        assert_eq!(
            layout.target(&b, Drag::Group(2), right(0)),
            Some(Place::Section(1))
        );
        assert_eq!(layout.target(&b, Drag::Item(0), right(0)), None);
        assert_eq!(
            layout.target(&b, Drag::Item(0), right(1)),
            Some(Place::Item { group: 1, slot: 1 })
        );
    }

    #[test]
    fn dropping_an_event_on_either_side_of_itself_is_a_noop() {
        let (b, layout) = board_layout("timeline\n  section S\n    May : One : Two\n    June\n");
        let source = Drag::Event(0, 1);
        let r = layout.events[0][1];
        assert_eq!(layout.target(&b, source, r.center_top()), None);
        assert_eq!(layout.target(&b, source, r.center_bottom()), None);
        assert_eq!(
            layout.target(&b, source, layout.cards[1].center()),
            Some(Place::Event(1, 0))
        );
        assert_eq!(layout.target(&b, source, pos2(-1., -1.)), None);
    }
}
