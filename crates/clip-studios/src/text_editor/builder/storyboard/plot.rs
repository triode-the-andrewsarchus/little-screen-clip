use super::*;
use clip_ui::ui_appearance::WorkbenchColors;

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
    stacked: bool,
}

#[derive(Clone, Copy)]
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
            Kind::Journey => (columns * 165., 301.),
            Kind::Timeline => {
                let n = board
                    .items
                    .iter()
                    .map(|t| t.events().len())
                    .max()
                    .unwrap_or(0);
                (columns * 174., 146. + n as f32 * EVENT)
            }
        };
        area.max(vec2(w + GUTTER * (groups + 1.), h + HEADER + 2. * GUTTER))
    }

    fn new(board: &Board, rect: Rect) -> Self {
        let stacked = board.kind == Kind::Kanban;
        let mut layout = Self {
            rect,
            sections: vec![],
            cards: vec![],
            events: vec![],
            scores: Rect::from_min_max(
                rect.min + vec2(38., HEADER + 134.),
                rect.max - vec2(12., 31.),
            ),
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
        if board.kind == Kind::Journey && self.scores.expand(17.).contains(pt) {
            return Some(Drag::Score(i, self.at_y(pt.y)));
        }
        self.events[i]
            .iter()
            .position(|r| r.contains(pt))
            .map(|j| Drag::Event(i, j))
    }

    fn target(&self, board: &Board, drag: Drag, pt: Pos2) -> Option<Place> {
        let group = self.group(pt)?;
        match drag {
            Drag::Item(_) => {
                let items = &board.groups[group].items;
                let slot = items
                    .clone()
                    .find(|&i| {
                        let c = self.cards[i].center();
                        if self.stacked { pt.y < c.y } else { pt.x < c.x }
                    })
                    .unwrap_or(items.end);
                Some(Place::Item { group, slot })
            }
            Drag::Group(_) => board.groups[group]
                .heading
                .as_ref()
                .map(|_| Place::Section(group)),
            Drag::Event(..) => {
                let dest = self.column(board, group, pt)?;
                let slot = self.events[dest].partition_point(|r| r.center().y < pt.y);
                Some(Place::Event(dest, slot))
            }
            Drag::Score(..) => None,
        }
    }
}

impl Drag {
    fn pick(self) -> Pick {
        match self {
            Self::Item(i) | Self::Score(i, _) => Pick::from(i),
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
        let available = vec2(ui.available_width().max(100.), drawing::height(ui, view));
        let size = Layout::size(self, available);
        egui::ScrollArea::both()
            .id_salt("mermaid_sections")
            .max_height(available.y)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
                let layout = Layout::new(self, rect);
                let pt = response
                    .interact_pointer_pos()
                    .or_else(|| response.hover_pos());
                let hover = pt.and_then(|point| layout.hit(self, point));
                if std::mem::take(&mut self.reveal) {
                    ui.scroll_to_rect(layout.focus_rect(self.selected).expand(7.), None);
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
                    hover: hover.map(Drag::pick),
                };
                display.paint(target, pt);
                let cursor = match self.drag.or(hover) {
                    Some(Drag::Score(..)) => egui::CursorIcon::ResizeVertical,
                    Some(_) if self.drag.is_some() => egui::CursorIcon::Grabbing,
                    Some(_) => egui::CursorIcon::Grab,
                    None => egui::CursorIcon::Default,
                };
                response.on_hover_cursor(cursor);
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
        if let Some(pt) = drawing::press(ui, response) {
            if let Some(hit) = layout.hit(self, pt) {
                self.select(hit.pick());
                if response.clicked() {
                    if let Drag::Score(i, n) = hit {
                        return self.score(s, i, n, view);
                    }
                } else {
                    self.drag = Some(hit);
                }
            } else if let Some(g) = layout.group(pt) {
                self.select(Pick::Link(g));
            }
        }
        if response.dragged() && !matches!(self.drag, None | Some(Drag::Score(..))) {
            Self::scroll_edges(ui, response);
        }
        self.finish_drag(layout, response, s, view)
    }

    fn scroll_edges(ui: &Ui, response: &egui::Response) {
        let Some(pt) = response.interact_pointer_pos() else {
            return;
        };
        let edge = Rect::from_center_size(pt, Vec2::splat(54.));
        let clip = ui.clip_rect();
        if clip.contains(pt) && !clip.contains_rect(edge) {
            ui.scroll_to_rect_animation(edge, None, egui::style::ScrollAnimation::none());
            ui.ctx().request_repaint();
        }
    }

    fn finish_drag(
        &mut self,
        layout: &Layout,
        response: &egui::Response,
        s: &str,
        view: &mut View,
    ) -> Option<String> {
        let drag = self.drag?;
        if response.drag_stopped() {
            self.cancel();
            let pt = response.interact_pointer_pos()?;
            if let Drag::Score(i, _) = drag {
                return self.score(s, i, layout.at_y(pt.y), view);
            }
            return self.place(s, view, drag, layout.target(self, drag, pt)?);
        }
        if let Drag::Score(i, _) = drag
            && let Some(pt) = response.interact_pointer_pos()
        {
            self.drag = Some(Drag::Score(i, layout.at_y(pt.y)));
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
