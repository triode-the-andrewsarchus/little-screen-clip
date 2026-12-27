//! The same cell transforms drive trace painting, snapping, hit testing,
//! linked cursor readouts and drop targets. Source order includes pre-roll.
use super::*;
use egui::{CursorIcon, Key, Response};

mod ink;
mod links;
mod trace;

const RULER: f32 = 30.;
const GROUP: f32 = 24.;

struct Track {
    rect: Rect,
    start: f32,
    step: f32,
    count: usize,
    group: bool,
    codes: bool,
}

impl Track {
    fn x(&self, index: usize) -> f32 {
        self.start + self.step * index as f32
    }
    fn index(&self, x: f32) -> usize {
        (((x - self.start) / self.step).floor() as usize).min(self.count.saturating_sub(1))
    }
    fn cell(&self, index: usize) -> Rect {
        Rect::from_min_size(
            pos2(self.x(index), self.rect.top()),
            vec2(self.step, self.rect.height()),
        )
    }
    fn marker(&self, index: usize) -> Pos2 {
        pos2(
            self.x(index) + (self.step * 0.5).min(13.),
            self.rect.bottom() - 13.,
        )
    }
    fn wave(&self) -> Rect {
        Rect::from_min_max(
            self.rect.left_top() + vec2(0., if self.codes { 21. } else { 13. }),
            self.rect.right_bottom() - vec2(0., 28.),
        )
    }
}

struct Grid {
    sheet: Rect,
    visible: Rect,
    body: Rect,
    unit: f32,
    origin: f32,
    tracks: Vec<Track>,
}

impl Grid {
    fn allocate(ui: &mut Ui, timing: &Timing, available: Vec2, view: &View) -> (Self, Response) {
        let doc = &timing.doc;
        let gutter = (available.x * 0.21).clamp(98., 148.);
        let mut bounds = 0.0_f64..1.;
        let mut y = RULER;
        let mut rows = vec![];
        for (i, lane) in doc.lanes.iter().enumerate() {
            let start = -lane.phase / doc.hscale;
            bounds.start = bounds.start.min(start);
            bounds.end = bounds
                .end
                .max(start + lane.period * lane.samples.len() as f64);
            let group = !lane.groups.is_empty() && (i == 0 || !lane.sibling_of(&doc.lanes[i - 1]));
            y += if group {
                GROUP
            } else if lane.spacer_before {
                18.
            } else {
                0.
            };
            rows.push((y, group, start));
        }
        let height = ((available.y - y) / rows.len() as f32).clamp(64., 86.);
        let cycles = (bounds.end - bounds.start) as f32;
        let fit = (available.x - gutter - 26.) / cycles;
        let scale = if view.manual && view.steps == 0 {
            fit
        } else {
            fit.clamp(14., 120.) * 1.25f32.powi(view.steps.into())
        };
        let unit = scale.min(2_000_000. / cycles);
        let size =
            vec2(gutter + 26. + unit * cycles, y + height * rows.len() as f32).max(available);
        let (sheet, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let visible = sheet.intersect(ui.clip_rect());
        let body = Rect::from_min_max(visible.min + vec2(gutter, RULER), visible.max);
        let origin = sheet.left() + gutter + 12. - unit * bounds.start as f32;
        let tracks = rows
            .into_iter()
            .enumerate()
            .map(|(i, (y, group, start))| {
                let lane = &doc.lanes[i];
                let top = sheet.top() + y + height * i as f32;
                Track {
                    rect: Rect::from_min_size(pos2(sheet.left(), top), vec2(sheet.width(), height)),
                    start: origin + unit * start as f32,
                    step: (unit * lane.period as f32).max(0.0001),
                    count: lane.samples.len(),
                    group,
                    codes: timing.codes,
                }
            })
            .collect();
        (
            Self {
                sheet,
                visible,
                body,
                unit,
                origin,
                tracks,
            },
            response,
        )
    }

    fn row_at(&self, point: Pos2) -> Option<usize> {
        if !self.visible.contains(point) || point.y < self.body.top() {
            return None;
        }
        self.tracks
            .iter()
            .position(|track| track.rect.contains(point))
    }

    fn cell_at(&self, point: Pos2) -> Option<Cell> {
        let row = self.row_at(point)?;
        let track = &self.tracks[row];
        (self.body.contains(point) && point.x >= track.start && point.x < track.x(track.count))
            .then(|| Cell {
                row,
                index: track.index(point.x),
            })
    }

    fn hit(&self, timing: &Timing, point: Pos2) -> Option<Hit> {
        if self.body.contains(point)
            && !matches!(timing.tool, Tool::Paint(_))
            && let Some(hit) = self.link_hit(timing, point)
            && (timing.tool == Tool::Select || matches!(hit, Hit::Edge(_)))
        {
            return Some(hit);
        }
        let row = self.row_at(point)?;
        if point.x < self.body.left() {
            return Some(Hit::Lane(row));
        }
        let cell = self.cell_at(point)?;
        let track = &self.tracks[row];
        let edge = ((point.x - track.start) / track.step).round() as usize;
        let dist = (point.x - track.x(edge)).abs();
        let samples = &timing.doc.lanes[row].samples;
        if timing.tool == Tool::Select
            && edge > 0
            && dist < 7f32.min(track.step * 0.3)
            && samples.get(edge).is_some_and(|s| !s.hold())
        {
            return Some(Hit::Boundary(Cell { row, index: edge }));
        }
        Some(Hit::Cell(cell))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Lane(usize),
    Cell(Cell),
    Boundary(Cell),
    Marker(Cell),
    Edge(usize),
}

impl Hit {
    fn tip(self, doc: &Document) -> String {
        match self {
            Self::Boundary(_) => "Drag this boundary to retime the neighboring intervals".into(),
            Self::Lane(row) => format!(
                "{}   ·   Drag within its group to reorder",
                short(&doc.lanes[row].name, 48)
            ),
            Self::Marker(_) => "Drag the marker to move it with all connected links".into(),
            Self::Edge(index) => format!("{}   ·   Edit link", short(&doc.edges[index].label, 64)),
            Self::Cell(at) => {
                let lane = &doc.lanes[at.row];
                let time = doc.tick + at.index as f64 * lane.period - lane.phase / doc.hscale;
                let sample = &lane.samples[run_start(&lane.samples, at.index).unwrap_or(at.index)];
                let label = sample
                    .label
                    .as_deref()
                    .map_or(String::new(), |text| format!("   ·   {}", short(text, 80)));
                format!(
                    "{}   ·   Cell {}   ·   Cycle {}   ·   {}{label}",
                    short(&lane.name, 36),
                    at.index + 1,
                    numbers::compact_number(time, 54.),
                    char::from(sample.code)
                )
            }
        }
    }
    fn cursor(self, tool: Tool) -> CursorIcon {
        match self {
            Hit::Lane(_) | Hit::Marker(_) => CursorIcon::Grab,
            Hit::Boundary(_) => CursorIcon::ResizeHorizontal,
            Hit::Cell(_) if tool != Tool::Select => CursorIcon::Crosshair,
            _ => CursorIcon::PointingHand,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Motion {
    Paint(u8),
    Boundary,
    Connect,
    Marker,
    Reorder,
}

pub(super) struct Gesture {
    start: Cell,
    motion: Motion,
    target: Option<Cell>,
    preview: Option<Vec<Sample>>,
}

impl Gesture {
    fn target_at(&self, grid: &Grid, point: Pos2) -> Option<Cell> {
        let row = self.start.row;
        let track = &grid.tracks[row];
        match self.motion {
            Motion::Connect | Motion::Marker => grid.cell_at(point),
            Motion::Reorder => grid.row_at(point).map(|row| Cell {
                row,
                index: self.start.index,
            }),
            Motion::Paint(_) => Some(Cell {
                row,
                index: track.index(point.x),
            }),
            Motion::Boundary => Some(Cell {
                row,
                index: track.index(point.x + track.step * 0.5),
            }),
        }
    }
    fn change(&self) -> Option<Edit> {
        let a = self.start;
        let b = self.target?;
        Some(match self.motion {
            Motion::Paint(code) => Edit::Trace(a.row, TraceEdit::Paint(a.index, b.index, code)),
            _ if a == b => return None,
            Motion::Boundary => Edit::Trace(a.row, TraceEdit::Move(a.index, b.index)),
            Motion::Connect => Edit::Link(LinkEdit::Connect(a, b)),
            Motion::Marker => Edit::Link(LinkEdit::Move(a, b)),
            Motion::Reorder => Edit::Signal(a.row, SignalEdit::MoveTo(b.row)),
        })
    }
}

impl Timing {
    fn press(&mut self, hit: Hit, double: bool) {
        let motion = match hit {
            Hit::Lane(row) => {
                self.select(
                    Cell {
                        row,
                        index: self.cell.index,
                    },
                    Pane::Signal,
                );
                Some(Motion::Reorder)
            }
            Hit::Cell(at) => {
                let pane = if self.tool == Tool::Connect {
                    Pane::Links
                } else {
                    Pane::Cell
                };
                self.select(at, pane);
                match self.tool {
                    Tool::Select => None,
                    Tool::Paint(code) => Some(Motion::Paint(code)),
                    Tool::Connect => Some(Motion::Connect),
                }
            }
            Hit::Boundary(at) => {
                self.select(at, Pane::Cell);
                Some(Motion::Boundary)
            }
            Hit::Marker(at) => {
                self.select(at, Pane::Links);
                Some(Motion::Marker)
            }
            Hit::Edge(index) => {
                self.select_edge(index);
                None
            }
        };
        self.focus_text = double && self.tool == Tool::Select;
        self.drag = motion.map(|motion| Gesture {
            start: self.cell,
            motion,
            target: None,
            preview: None,
        });
    }

    fn update_drag(&mut self, grid: &Grid, point: Pos2) {
        let Some(drag) = &mut self.drag else { return };
        let to = drag.target_at(grid, point);
        if to == drag.target {
            return;
        }
        drag.target = to;
        drag.preview = None;
        self.error = None;
        if let Some(Edit::Trace(row, change)) = drag.change() {
            match self.doc.lanes[row].preview(&change) {
                Ok(samples) => drag.preview = Some(samples),
                Err(error) => self.error = Some(error),
            }
        }
    }

    fn interact(&mut self, ui: &Ui, response: &Response, grid: &Grid) -> Option<Edit> {
        if let Some(start) = drawing::press(ui, response)
            && let Some(hit) = grid.hit(self, start)
        {
            self.press(hit, response.double_clicked());
        }
        if let Some(point) = response.interact_pointer_pos() {
            self.update_drag(grid, point);
        }
        if self.drag.is_some() && !ui.input(|i| i.pointer.primary_down()) {
            let action = self.drag.take()?.change();
            ui.ctx().request_repaint();
            return action;
        }
        if self.drag.is_some() {
            drawing::scroll_edges(ui, response);
        } else if response.has_focus() {
            let arrows = egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, arrows));
            return self.keys(ui, grid);
        }
        None
    }

    fn keys(&mut self, ui: &Ui, grid: &Grid) -> Option<Edit> {
        let (key, text) = ui.input_mut(|input| {
            if input.modifiers.command || input.modifiers.alt {
                return (None, None);
            }
            let text = input.events.iter().find_map(|event| match event {
                egui::Event::Text(value) if value.len() == 1 => Some(value.as_bytes()[0]),
                _ => None,
            });
            let key = [
                Key::ArrowLeft,
                Key::ArrowRight,
                Key::ArrowUp,
                Key::ArrowDown,
                Key::Insert,
                Key::Delete,
            ]
            .into_iter()
            .find(|&key| input.consume_key(egui::Modifiers::NONE, key));
            (key, text)
        });
        let Cell { row, index } = self.cell;
        if let Some(code) = text
            && b"01.xz=23456789pPnNhHlLuUdD|".contains(&code)
        {
            return Some(Edit::Trace(row, TraceEdit::Paint(index, index, code)));
        }
        match key? {
            Key::ArrowLeft => self.cell.index = index.saturating_sub(1),
            Key::ArrowRight => self.cell.index += 1,
            Key::ArrowUp => self.cell.row = row.saturating_sub(1),
            Key::ArrowDown => self.cell.row += 1,
            Key::Insert => return Some(Edit::Trace(row, TraceEdit::Insert(index + 1))),
            Key::Delete => return Some(Edit::Trace(row, TraceEdit::Delete(index))),
            _ => return None,
        }
        self.select(self.cell, Pane::Cell);
        let next = grid.tracks[self.cell.row].cell(self.cell.index);
        if !grid.body.contains_rect(next) {
            ui.scroll_to_rect(next, Some(egui::Align::Center));
        }
        None
    }

    pub(super) fn sheet(&mut self, ui: &mut Ui, p: &AppPalette, view: &View) -> Option<Edit> {
        let available = vec2(
            ui.available_width().max(156.),
            (drawing::height(ui, view) - 43.).max(116.),
        );
        egui::ScrollArea::both()
            .id_salt("wave_timeline")
            .max_height(available.y)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let (grid, response) = Grid::allocate(ui, self, available, view);
                if std::mem::take(&mut self.reveal) {
                    let target = grid.tracks[self.cell.row].cell(self.cell.index);
                    ui.scroll_to_rect_animation(
                        target,
                        Some(egui::Align::Center),
                        egui::style::ScrollAnimation::none(),
                    );
                }
                let edit = self.interact(ui, &response, &grid);
                let point = response.hover_pos();
                let hover = point.and_then(|pos| grid.hit(self, pos));
                grid.draw(&ui.painter_at(grid.sheet), p, self, hover);
                if let Some(hit) = hover {
                    response
                        .on_hover_cursor(hit.cursor(self.tool))
                        .on_hover_text(hit.tip(&self.doc));
                }
                edit
            })
            .inner
    }
}
