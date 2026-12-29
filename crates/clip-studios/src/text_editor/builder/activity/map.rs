//! Place paths in measured columns. A step has exactly one incoming slot,
//! independent of how many paths converge on it. Never route a returning
//! connector out of a terminal, or a loop across its body.
use super::*;

const SPACE: f32 = 29.;
const COLUMN: f32 = 38.;
const BYPASS: f32 = 90.;

pub(super) enum Symbol {
    Step,
    Path(usize, String),
    Join,
    Bar,
    Label(String),
    Task(String),
}

pub(super) struct Face {
    pub target: Target,
    pub rect: Rect,
    pub symbol: Symbol,
}

pub(super) struct Link {
    pub points: Vec<Pos2>,
    pub arrow: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Slot {
    pub gap: Gap,
    pub rect: Rect,
    pub empty: bool,
}

pub(super) struct Map {
    pub faces: Vec<Face>,
    pub frames: Vec<Rect>,
    pub links: Vec<Link>,
    pub slots: Vec<Slot>,
    pub bounds: Rect,
}

impl Map {
    pub(super) fn layout(flow: &Flow, s: &str) -> Self {
        let mut builder = Builder {
            flow,
            s,
            map: Map {
                faces: vec![],
                frames: vec![],
                links: vec![],
                slots: vec![],
                bounds: Rect::NOTHING,
            },
            widths: vec![136.; flow.paths.len()],
            sizes: vec![Vec2::ZERO; flow.steps.len()],
        };
        builder.measure();
        let height = builder.path(0, 0., 0.).y;
        let width = builder.widths[0];
        let mut map = builder.map;
        map.bounds = Rect::from_min_size(pos2(-width / 2., 0.), vec2(width, height)).expand(13.);
        map
    }

    pub(super) fn hit(&self, pt: Pos2) -> Option<Target> {
        self.faces
            .iter()
            .rev()
            .find(|face| face.rect.expand(2.).contains(pt))
            .map(|face| face.target)
    }

    pub(super) fn focus(&self, target: Target) -> Option<Rect> {
        self.faces
            .iter()
            .find(|f| f.target == target && matches!(f.symbol, Symbol::Step | Symbol::Path(..)))
            .map(|f| f.rect)
    }

    pub(super) fn closest(&self, pt: Pos2, dragging: bool) -> Option<Slot> {
        let margin = if dragging { 24. } else { 0. };
        self.slots
            .iter()
            .filter(|slot| slot.rect.expand(margin).contains(pt))
            .min_by(|a, b| {
                a.rect
                    .center()
                    .distance_sq(pt)
                    .total_cmp(&b.rect.center().distance_sq(pt))
            })
            .copied()
    }
}

struct Builder<'a> {
    flow: &'a Flow,
    s: &'a str,
    map: Map,
    widths: Vec<f32>,
    sizes: Vec<Vec2>,
}

struct Tail {
    y: f32,
    live: bool,
}

fn width(t: &str) -> f32 {
    8. * t.chars().take(26).count() as f32 + 32.
}

fn centered(x: f32, y: f32, size: Vec2) -> Rect {
    Rect::from_center_size(pos2(x, y + size.y * 0.5), size)
}

impl Builder<'_> {
    // Source order is pre-order. Measuring backwards visits every child
    // before its owner without recursing once per ancestor and path.
    fn measure(&mut self) {
        for (id, step) in self.flow.steps.iter().enumerate().rev() {
            let mut w = width(self.flow.label(self.s, Target::Step(id))).max(144.);
            let mut h = 40.;
            match step.kind {
                Start | Stop | End => {
                    w = 20.;
                    h = 20.;
                }
                Fork | Split => {
                    w = 104.;
                    h = 26.;
                }
                Decision | While | Repeat | Switch => {
                    w += 30.;
                    h = 44.;
                }
                Group => h = 30.,
                _ => {}
            }
            if let Some(lane) = step.lane.filter(|_| self.lane_visible(id)) {
                w = w.max(width(&self.s[self.flow.lanes[lane].clone()]));
                h += 17.;
            }
            self.sizes[id] = vec2(w, h);
            if step.attribute(self.s, "Arrow").is_some() {
                w = w.max(244.);
            }
            let children = match step.kind {
                While | Repeat => self.widths[step.arms[0]].max(w) + 248.,
                Group => self.widths[step.arms[0]] + 42.,
                kind if kind.branches() => self.branches_width(step),
                _ => 0.,
            };
            self.widths[step.path] = self.widths[step.path].max(w.max(children));
        }
    }

    fn lane_visible(&self, i: usize) -> bool {
        matches!(
            self.flow.steps[i].kind,
            Action | Decision | Switch | While | Repeat
        )
    }

    fn branches_width(&mut self, step: &Step) -> f32 {
        let mut total = -COLUMN;
        for &arm in &step.arms {
            let label = self.flow.label(self.s, Target::Path(arm));
            self.widths[arm] = self.widths[arm].max(width(label));
            total += self.widths[arm] + COLUMN;
        }
        if self.bypass(step) {
            total += BYPASS + COLUMN;
        }
        total
    }

    fn bypass(&self, step: &Step) -> bool {
        step.kind == Decision && !self.flow.otherwise(*step.arms.last().unwrap())
    }

    fn slot(&mut self, gap: Gap, x: f32, y: f32) {
        let empty = self.flow.paths[gap.path].items.is_empty();
        let rect = centered(x, y, vec2(104., SPACE));
        self.map.slots.push(Slot { gap, rect, empty });
    }

    fn line(&mut self, points: impl Into<Vec<Pos2>>, arrow: bool) {
        self.map.links.push(Link {
            points: points.into(),
            arrow,
        });
    }

    fn path(&mut self, path: usize, x: f32, mut y: f32) -> Tail {
        let items = &self.flow.paths[path].items;
        let mut live = true;
        for (index, &id) in items.iter().enumerate() {
            let gap = Gap { path, index };
            if self.flow.available(gap) {
                self.slot(gap, x, y);
                if live && (path != 0 || index > 0) {
                    self.line([pos2(x, y), pos2(x, y + SPACE)], true);
                }
                y += SPACE;
            }
            let end = self.step(id, x, y);
            y = end.y;
            live = end.live;
        }
        if live {
            self.slot(
                Gap {
                    path,
                    index: items.len(),
                },
                x,
                y,
            );
            y += SPACE;
        }
        Tail { y, live }
    }

    fn face(&mut self, target: Target, rect: Rect, symbol: Symbol) {
        self.map.faces.push(Face {
            target,
            rect,
            symbol,
        });
    }

    fn step(&mut self, id: usize, x: f32, y: f32) -> Tail {
        let step = &self.flow.steps[id];
        let rect = centered(x, y, self.sizes[id]);
        let target = Target::Step(id);
        if let Some(label) = step.attribute(self.s, "Arrow") {
            self.tag(target, pos2(x - 66., y - SPACE / 2.), label);
        }
        if step.kind != Repeat {
            self.face(target, rect, Symbol::Step);
        }
        match step.kind {
            Group => {
                let tail = self.path(step.arms[0], x, rect.bottom());
                let h = tail.y + 12. - y;
                let frame = centered(x, y, vec2(self.widths[step.arms[0]] + 42., h));
                self.map.frames.push(frame);
                if tail.live {
                    self.line([pos2(x, tail.y - SPACE), frame.center_bottom()], false);
                }
                Tail {
                    y: frame.bottom(),
                    live: tail.live,
                }
            }
            While | Repeat => self.cycle(id, rect),
            kind if kind.branches() => self.branches(id, rect),
            _ => Tail {
                y: rect.bottom(),
                live: !step.kind.terminal(),
            },
        }
    }

    fn tag(&mut self, target: Target, pt: Pos2, label: &str) {
        let rect = Rect::from_center_size(pt, vec2(width(label).clamp(46., 102.), 21.));
        self.face(target, rect, Symbol::Label(short(label, 12)));
    }

    fn cycle(&mut self, i: usize, header: Rect) -> Tail {
        let step = &self.flow.steps[i];
        let target = Target::Step(i);
        let x = header.center().x;
        let path = step.arms[0];
        let side = self.widths[path].max(header.width()) / 2. + 87.;
        let repeat = step.kind == Repeat;
        let start = if let Some(entry) = step.attribute(self.s, "Entry") {
            self.face(target, header, Symbol::Task(short(entry, 22)));
            header
        } else if repeat {
            let join = centered(x, header.top(), Vec2::splat(16.));
            self.face(target, join, Symbol::Join);
            join
        } else {
            header
        };
        let tail = self.path(path, x, start.bottom());
        let end = if repeat {
            let test = centered(x, tail.y, header.size());
            self.face(target, test, Symbol::Step);
            if tail.live {
                self.line([pos2(x, tail.y - SPACE), test.center_top()], true);
            }
            test
        } else {
            let exit = centered(x, tail.y + 10., Vec2::splat(14.));
            self.face(target, exit, Symbol::Join);
            let left = start.left_center();
            self.line(
                [
                    left,
                    pos2(x - side, left.y),
                    pos2(x - side, exit.center().y),
                    exit.left_center(),
                ],
                true,
            );
            exit
        };
        let back = start.right_center();
        let turn = if repeat {
            end.right_center()
        } else {
            pos2(x, tail.y)
        };
        if tail.live {
            if !repeat {
                self.line([pos2(x, tail.y - SPACE), turn], false);
            }
            self.line(
                [turn, pos2(x + side, turn.y), pos2(x + side, back.y), back],
                true,
            );
        }
        self.loop_labels(i, start, end, side);
        Tail {
            y: end.bottom(),
            live: true,
        }
    }

    fn loop_labels(&mut self, id: usize, start: Rect, end: Rect, side: f32) {
        let step = &self.flow.steps[id];
        let target = Target::Step(id);
        let x = start.center().x;
        let mid = (start.center().y + end.center().y) * 0.5;
        let repeat = step.attribute(self.s, "Repeat").unwrap_or("");
        let exit = step.attribute(self.s, "Exit").unwrap_or("");
        let back = step.attribute(self.s, "Backward");
        let outgoing = if step.kind == While {
            pos2(x - side, mid)
        } else {
            end.center_bottom() + vec2(64., SPACE / 2.)
        };
        if !exit.is_empty() {
            self.tag(target, outgoing, exit);
        }
        if !repeat.is_empty() {
            let point = if step.kind == While {
                start.center_bottom() + vec2(64., SPACE / 2.)
            } else {
                pos2(x + side, if back.is_none() { mid } else { end.center().y })
            };
            self.tag(target, point, repeat);
        }
        if let Some(label) = back {
            let rect = Rect::from_center_size(pos2(x + side, mid), vec2(116., 32.));
            self.face(target, rect, Symbol::Task(short(label, 16)));
        }
    }

    fn branches(&mut self, id: usize, header: Rect) -> Tail {
        let step = &self.flow.steps[id];
        let target = Target::Step(id);
        let origin = header.center_bottom();
        let y = origin.y + 24.;
        let mut left = origin.x - self.branches_width(step) / 2.;
        let mut exits = Vec::new();
        let mut bottom = y;
        for (n, &arm) in step.arms.iter().enumerate() {
            let w = self.widths[arm];
            let x = left + w / 2.;
            let caption = self.flow.arm_label(self.s, id, n);
            let rect = centered(x, y, vec2(width(&caption).clamp(62., w), 23.));
            self.face(Target::Path(arm), rect, Symbol::Path(n, caption));
            self.distribute(origin, rect.center_top());
            let tail = self.path(arm, x, rect.bottom());
            bottom = bottom.max(tail.y);
            if tail.live {
                exits.push(pos2(x, tail.y - SPACE));
            }
            left += w + COLUMN;
        }
        if self.bypass(step) {
            let x = left + BYPASS * 0.5;
            self.distribute(origin, pos2(x, y));
            self.tag(target, pos2(x, y + 11.), "else");
            exits.push(pos2(x, y));
        }
        if exits.is_empty() {
            return Tail {
                y: bottom,
                live: false,
            };
        }
        let merge = pos2(origin.x, bottom);
        for &pt in &exits {
            self.line([pt, pos2(pt.x, bottom), merge], false);
        }
        if matches!(step.kind, Fork | Split) {
            let w = (left - COLUMN - origin.x) * 2.;
            for center in [origin + vec2(0., 12.), merge] {
                self.face(
                    target,
                    Rect::from_center_size(center, vec2(w, 6.)),
                    Symbol::Bar,
                );
            }
        } else {
            self.face(
                target,
                Rect::from_center_size(merge, Vec2::splat(16.)),
                Symbol::Join,
            );
        }
        Tail {
            y: bottom + 7.,
            live: true,
        }
    }

    fn distribute(&mut self, start: Pos2, end: Pos2) {
        let y = start.y + 12.;
        self.line([start, pos2(start.x, y), pos2(end.x, y), end], false);
    }
}
