use super::*;
use canvas::Scene;

impl Board {
    fn mark(&self, sc: &Scene<'_>, p: Place, color: Color32, solid: bool) {
        let grid = &self.grids[p.track];
        if p.end() > grid.limit {
            return;
        }
        for (_, rect) in grid.parts(p) {
            let r = sc.rect(rect).shrink(0.7);
            if solid {
                sc.paint.rect_filled(r, 3., color.gamma_multiply(0.15));
            }
            sc.paint.rect_stroke(
                r,
                3.,
                Stroke::new(if solid { 2.6 } else { 1.4 }, color),
                StrokeKind::Inside,
            );
        }
    }

    fn select(&self, sc: &Scene<'_>, item: &Item, cell: usize) {
        let grid = &self.grids[item.place.track];
        let accent = sc.colors.accent;
        self.mark(sc, item.place, accent, false);
        if item.series() {
            self.mark(
                sc,
                Place {
                    first: item.place.first + cell,
                    size: 1,
                    ..item.place
                },
                accent,
                true,
            )
        }
        if !item.resizable() {
            return;
        }
        for edge in [Edge::Start, Edge::End] {
            let center = sc.xy(grid.handle(item.place, edge));
            let handle = if grid.rack {
                vec2(22., 9.)
            } else {
                vec2(9., 22.)
            };
            sc.paint.rect(
                Rect::from_center_size(center, handle),
                4.,
                accent,
                Stroke::new(1.5, sc.colors.raised),
                StrokeKind::Inside,
            );
        }
    }

    fn describe(&self, sc: &Scene<'_>, book: &Book, plan: Plan) -> String {
        let name = |i: usize| short(&book.items[i].label, 24);
        let color = sc.colors.accent;
        let slot = |i: usize| book.items[i].place;
        let show = |p: Place| p.range(book.format);
        match plan {
            Plan::Set(i, p) => {
                self.preview(sc, p, color, &name(i));
                format!("{}    {}    {}", name(i), show(p), book.span_label(p.size))
            }
            Plan::Insert(p) => {
                self.mark(sc, p, color, true);
                format!("{}    {}", show(p), book.span_label(p.size))
            }
            Plan::Boundary(i, a, j, b) => {
                self.preview(sc, a, color, &name(i));
                self.preview(sc, b, sc.colors.success, &name(j));
                format!(
                    "{}  {}    ·    {}  {}",
                    name(i),
                    book.span_label(a.size),
                    name(j),
                    book.span_label(b.size)
                )
            }
            Plan::Swap(i, j) => {
                let (x, y) = (slot(i), slot(j));
                if book.stream() && x.size != y.size {
                    self.mark(sc, x, color, true);
                    self.mark(sc, y, sc.colors.success, true);
                } else {
                    self.preview(sc, Place { size: y.size, ..x }, sc.colors.success, &name(j));
                    self.preview(sc, Place { size: x.size, ..y }, color, &name(i));
                }
                format!("Swap {} and {}", name(i), name(j))
            }
            Plan::Cells(i, a, b) => {
                let pos = slot(i);
                let first = pos.first;
                self.mark(
                    sc,
                    Place {
                        first: first + b,
                        size: 1,
                        ..pos
                    },
                    sc.colors.success,
                    true,
                );
                format!("Swap bytes {:02x} and {:02x}", first + a, first + b)
            }
        }
    }
}

impl Book {
    pub fn span_label(&self, size: usize) -> String {
        match self.format {
            Format::Rackdiag => format!("{size}U"),
            Format::Packetdiag => units(size, "bit"),
            _ => units(size, "cell"),
        }
    }
}

impl Slots {
    fn hover(&self, ui: &Ui, sc: &Scene<'_>, b: &Board, hit: Hit) -> String {
        match hit {
            Hit::Handle(i, _) => {
                ui.ctx().set_cursor_icon(if self.book.rack() {
                    CursorIcon::ResizeVertical
                } else {
                    CursorIcon::ResizeHorizontal
                });
                format!("Drag to resize  {}", self.book.items[i].label)
            }
            Hit::Item(i, _) => {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
                let item = &self.book.items[i];
                b.mark(sc, item.place, sc.colors.accent, false);
                format!(
                    "{}    {}    ·    Drag to move or swap",
                    short(&item.label, 42),
                    item.address(self.book.format)
                )
            }
            Hit::Empty(k, at) => {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                let p = Place {
                    track: k,
                    first: at,
                    size: 1,
                };
                b.mark(sc, p, sc.colors.accent, true);
                if self.book.stream() {
                    "Click to append a box".into()
                } else if matches!(self.selected, Some(Target::Item(..))) {
                    format!("Click to move here    {}", p.range(self.book.format))
                } else {
                    format!("{}    Drag to reserve a range", p.range(self.book.format))
                }
            }
            Hit::Heading(k) => {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                sc.paint.rect_filled(
                    sc.rect(b.grids[k].title()),
                    4.,
                    sc.colors.accent.gamma_multiply(0.13),
                );
                "Click to edit layout settings".into()
            }
            Hit::Outside => String::new(),
        }
    }
    pub(super) fn feedback(
        &self,
        ui: &mut Ui,
        sc: &Scene<'_>,
        b: &Board,
        pt: Option<Pos2>,
    ) -> Option<Change<Plan>> {
        match self.selected {
            Some(Target::Item(i, cell)) => b.select(sc, &self.book.items[i], cell),
            Some(Target::New) if self.form.place.size > 0 => {
                b.mark(sc, self.form.place, sc.colors.accent, false)
            }
            _ => {}
        }
        if let Some(split) = &self.splitting {
            let (a, c) = split.halves(self.book.items[split.item].place);
            b.preview(sc, a, sc.colors.accent, &self.book.items[split.item].label);
            b.preview(
                sc,
                c,
                sc.colors.success,
                if split.name.trim().is_empty() {
                    "New"
                } else {
                    split.name.trim()
                },
            );
            ui.small("Adjust the first width in the inspector. Green marks the second field.");
            return None;
        }
        let mut hint = String::new();
        let mut plan = None;
        let mut error = self.note;
        if let Some(pt) = pt {
            if self.drag.is_none() {
                hint = self.hover(ui, sc, b, self.hit(b, pt, sc.scale()));
            } else if let Some(drag) = self.drag
                && !matches!(drag, Drag::Pan)
            {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                let cell = b.cell(pt);
                let proposal = cell
                    .ok_or("Release over a target to move.")
                    .and_then(|(k, n)| self.drop_plan(drag, k, n));
                match proposal {
                    Ok(value) => hint = b.describe(sc, &self.book, value),
                    Err(reason) => {
                        error = Some(reason);
                        if let Some((track, first)) = cell {
                            b.mark(
                                sc,
                                Place {
                                    track,
                                    first,
                                    size: 1,
                                },
                                sc.colors.danger,
                                true,
                            )
                        }
                    }
                }
                plan = Some(proposal);
            }
        }
        if let Some(error) = error {
            ui.colored_label(sc.colors.warning, error);
        } else {
            if hint.is_empty() {
                let text = match self.book.format {
                    Format::Rackdiag => {
                        "Drag to move · Select a device to resize · Drag across free units to add"
                    }
                    Format::Packetdiag => {
                        "Drag to move · Drag an edge between selected fields to redistribute bits"
                    }
                    _ => "Select a box to resize · Drop on another box or byte to swap",
                };
                hint = text.into()
            }
            ui.small(hint);
        }
        plan
    }
}
