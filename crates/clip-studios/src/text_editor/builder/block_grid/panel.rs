use super::*;
use ButtonRole::{Destructive, Secondary};
use edit::{Command, New, Place, STENCILS};
use tools::Form;

mod popup;

fn palette(ui: &mut Ui, p: &AppPalette, current: &str) -> Option<usize> {
    let mut chosen = None;
    let c = clip_ui::ui_appearance::WorkbenchColors::from_palette(p);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4., 4.);
        let size = vec2(((ui.available_width() - 29.) / 8.).clamp(31., 49.), 28.);
        for (k, shape) in STENCILS.iter().enumerate() {
            let on = shape.key == current || (current == "na" && k == 0);
            let r = ui
                .add_sized(size, selection_button(None, "", on, p))
                .on_hover_text(shape.label);
            let rect = Rect::from_center_size(r.rect.center(), vec2(size.x - 11., 15.));
            let ink = if on { c.recessed } else { c.text_primary };
            paint::glyph(
                ui.painter(),
                rect,
                shape.key,
                &[],
                ink.gamma_multiply(0.14),
                Stroke::new(1.2, ink),
                0.29,
            );
            if r.clicked() {
                chosen = Some(k)
            }
        }
    });
    chosen
}

fn counter(
    ui: &mut Ui,
    p: &AppPalette,
    label: &str,
    current: usize,
    min: usize,
    max: usize,
) -> Option<usize> {
    ui.label(label);
    let button = |ic| Secondary.button_with_icon(Some(ic), "", p).compact();
    let down = ui.add_enabled(current > min, button(Icon::Minus)).clicked();
    let mut value = current;
    let response = egui::ComboBox::from_id_salt(label)
        .selected_text(current.to_string())
        .width(54.)
        .show_ui(ui, |ui| {
            for n in min..=max {
                ui.selectable_value(&mut value, n, n.to_string());
            }
        });
    response.response.on_hover_text("Choose an exact count");
    let up = ui.add_enabled(current < max, button(Icon::Plus)).clicked();
    if down {
        Some((current - 1).min(max))
    } else if up {
        Some(current + 1)
    } else {
        (value != current).then_some(value)
    }
}

impl Blocks {
    pub(super) fn toolbar(&mut self, ui: &mut Ui, p: &AppPalette, view: &mut View) {
        ui.horizontal_wrapped(|ui| {
            let active = self.tools.adding;
            let shape = match active {
                Some(New::Shape(k)) => New::Shape(k),
                _ => New::Shape(0),
            };
            for (new, icon) in [
                (shape, Icon::ShapeRect),
                (New::Group, Icon::Layers),
                (New::Gap, Icon::Grid),
            ] {
                let button = selection_button(Some(icon), new.title(), active == Some(new), p)
                    .sense(Sense::click_and_drag());
                let response = ui
                    .add(button)
                    .on_hover_text("Click to place or drag onto the grid");
                if response.clicked() || response.drag_started() {
                    self.tools.arm(new, response.drag_started())
                }
                if new == shape {
                    let more = ui.add(Secondary.button("Shapes…", p).compact());
                    egui::Popup::menu(&more).show(|ui| {
                        ui.set_width(304.);
                        let current = match active {
                            Some(New::Shape(i)) => STENCILS[i].key,
                            _ => "",
                        };
                        if let Some(k) = palette(ui, p, current) {
                            self.tools.arm(New::Shape(k), false);
                            ui.close();
                        }
                    });
                }
            }
            if ui
                .add(selection_button(
                    Some(Icon::Link),
                    "Connect",
                    self.tools.connect,
                    p,
                ))
                .on_hover_text("Choose a source and a destination")
                .clicked()
            {
                let on = !self.tools.connect;
                self.cancel();
                self.tools.connect = on;
            }
            ui.separator();
            view.controls(ui, p);
        });
    }

    fn column_controls(&self, ui: &mut Ui, p: &AppPalette, i: usize) -> Option<Command> {
        let item = &self.grid.items[i];
        let fixed = item.cols.is_some();
        let min = item
            .children
            .iter()
            .map(|&j| &self.grid.items[j])
            .filter(|node| !node.gap())
            .map(|node| node.span)
            .max()
            .unwrap_or(1);
        let value = self.map.tiles[i].columns;
        ui.horizontal_wrapped(|ui| {
            let n = counter(ui, p, "Columns", value, min, MAX_COLUMNS);
            if ui
                .add(selection_button(None, "Auto", !fixed, p))
                .on_hover_text("Use one row for this grid")
                .clicked()
            {
                Some(Command::Columns(
                    i,
                    (!fixed).then_some(value.min(MAX_COLUMNS)),
                ))
            } else {
                n.map(|count| Command::Columns(i, Some(count)))
            }
        })
        .inner
    }

    fn header(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) {
        let p = panel.palette;
        let mut back = false;
        ui.horizontal_wrapped(|ui| match self.tools.selected {
            None => {
                ui.strong("Grid");
                let n = self.grid.items.iter().skip(1).filter(|i| !i.gap()).count();
                ui.small(format!(
                    "{}   ·   {}",
                    units(n, "block"),
                    units(self.grid.links.len(), "link")
                ));
                panel.line(ui, self.grid.items[0].token.whole.clone());
            }
            Some(pick) => {
                back = ui
                    .add(
                        Secondary
                            .button_with_icon(Some(Icon::Grid), "Grid", p)
                            .compact(),
                    )
                    .clicked();
                let (title, span) = match pick {
                    Pick::Port(port) => {
                        let item = &self.grid.items[port.node];
                        let title = if item.named() {
                            &item.data.id
                        } else {
                            item.caption()
                        };
                        (short(title, 17), item.token.whole.clone())
                    }
                    Pick::Link(i) => {
                        let link = &self.grid.links[i];
                        (
                            format!(
                                "{} → {}",
                                short(&link.data.start, 9),
                                short(&link.data.end, 9)
                            ),
                            link.extent(),
                        )
                    }
                };
                ui.strong(title);
                panel.line(ui, span);
            }
        });
        if back {
            self.select(panel.source, None, false)
        }
    }

    fn rename(&mut self, ui: &mut Ui, panel: &Inspector<'_>, pick: Pick) -> Option<Command> {
        let current = self.grid.text(panel.source, pick);
        let link = matches!(pick, Pick::Link(_));
        let draft = &mut self.tools.draft;
        let valid = edit::valid(draft) || link && draft.is_empty();
        let changed = valid && current != draft.trim();
        let response = ui.horizontal(|ui| {
            let text = ui.add(
                egui::TextEdit::singleline(draft)
                    .hint_text(if link {
                        "Link label (optional)"
                    } else {
                        "Label"
                    })
                    .desired_width((ui.available_width() - 82.).clamp(72., 238.))
                    .char_limit(200),
            );
            action(ui, panel.palette, "Apply", changed)
                || changed && text.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
        });
        if !valid {
            ui.small("Use one line without double quotes.");
        }
        response.inner.then(|| Command::Label(pick, draft.clone()))
    }

    fn link_controls(&mut self, ui: &mut Ui, panel: &Inspector<'_>, i: usize) -> Option<Command> {
        let p = panel.palette;
        let edge = &self.grid.links[i];
        let mut command = None;
        ui.horizontal_wrapped(|ui| {
            let current = edge.marker(panel.source);
            for (name, marker) in [
                ("Arrow", "-->"),
                ("Two-way", "<-->"),
                ("Line", "---"),
                ("Dotted", "-.->"),
                ("Heavy", "==>"),
            ] {
                if ui
                    .add(selection_button(None, name, current == marker, p))
                    .clicked()
                    && marker != current
                {
                    command = Some(Command::Marker(i, marker))
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(
                    Secondary
                        .button_with_icon(Some(Icon::Swap), "Reverse", p)
                        .compact(),
                )
                .clicked()
            {
                command = Some(Command::Reverse(i))
            }
            if ui
                .add(Destructive.button("Remove link", p).compact())
                .clicked()
            {
                command = Some(Command::Delete(Pick::Link(i)))
            }
        });
        command
    }

    fn shape_controls(&self, ui: &mut Ui, p: &AppPalette, i: usize) -> Option<Command> {
        let item = &self.grid.items[i];
        let mut command = None;
        if item.group() {
            command = self.column_controls(ui, p, i)
        } else if !item.gap() {
            let kind = &item.data.block_type;
            if let Some(k) = palette(ui, p, kind)
                && STENCILS[k].key != kind
            {
                command = Some(Command::Shape(i, k))
            }
            if kind == "block_arrow" {
                ui.horizontal_wrapped(|ui| {
                    for (arrow, d) in [
                        ("←", "left"),
                        ("→", "right"),
                        ("↑", "up"),
                        ("↓", "down"),
                        ("↔", "x"),
                        ("↕", "y"),
                    ] {
                        if ui
                            .add(selection_button(
                                None,
                                arrow,
                                item.data.directions == [d],
                                p,
                            ))
                            .clicked()
                        {
                            command = Some(Command::Direction(i, d))
                        }
                    }
                });
            }
        }
        command
    }
    fn item_controls(&mut self, ui: &mut Ui, p: &AppPalette, i: usize) -> Option<Command> {
        let mut command = self.shape_controls(ui, p, i);
        let item = &self.grid.items[i];
        let limit = self.span_limit(i);
        let gap = item.gap();
        let group = item.group();
        ui.horizontal_wrapped(|ui| {
            if let Some(n) = counter(
                ui,
                p,
                if item.gap() { "Gap" } else { "Span" },
                item.span,
                1,
                limit,
            ) {
                command = Some(Command::Span(i, n))
            }
            if item.named()
                && ui
                    .add(
                        Secondary
                            .button_with_icon(Some(Icon::Link), "Link", p)
                            .compact(),
                    )
                    .clicked()
            {
                self.tools.connect = true;
                self.tools.from = Some(i);
            }
        });
        if item.named() {
            let current = item
                .tint
                .map(|c| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b()))
                .unwrap_or_default();
            if let Some(color) =
                drawing::paint_picker(ui, "Fill", &current, crate::text_editor::FILLS)
            {
                command = Some(Command::Fill(i, color));
            }
        }
        let mut remove = false;
        ui.horizontal_wrapped(|ui| {
            if group {
                if ui.add(Secondary.button("Ungroup", p).compact()).clicked() {
                    command = Some(Command::Unpack(i))
                }
            } else if gap {
                if ui.add(Secondary.button("Fill", p).compact()).clicked() {
                    self.open_form(Form::Add(Place::Gap(i, 0), New::Shape(0)))
                }
            } else {
                if ui.add(Secondary.button("Group", p).compact()).clicked() {
                    command = Some(Command::Group(i))
                }
                if ui.add(Secondary.button("Duplicate", p).compact()).clicked() {
                    command = Some(Command::Duplicate(i))
                }
            }
            remove = ui.add(Destructive.button("Remove", p).compact()).clicked();
        });
        if remove {
            return self.delete_selected();
        }
        command
    }

    fn outline(&mut self, ui: &mut Ui, s: &str, p: &AppPalette) {
        ui.separator();
        outline_heading(ui, "item", self.grid.items.len() - 1, self.grid.links.len());
        let mut selected = None;
        for (i, item) in self.grid.items.iter().enumerate().skip(1) {
            let icon = if item.group() {
                Icon::Layers
            } else if item.gap() {
                Icon::Grid
            } else {
                Icon::ShapeRect
            };
            let title = if item.gap() {
                units(item.span, "empty cell")
            } else {
                short(item.caption(), 29)
            };
            if ui
                .add(selection_button(
                    Some(icon),
                    title,
                    self.tools.node() == Some(i),
                    p,
                ))
                .clicked()
            {
                selected = Some(i.into())
            }
        }
        for (i, l) in self.grid.links.iter().enumerate() {
            let title = format!("{} → {}", short(&l.data.start, 13), short(&l.data.end, 13));
            if ui
                .add(selection_button(
                    Some(Icon::Link),
                    title,
                    self.tools.selected == Some(Pick::Link(i)),
                    p,
                ))
                .clicked()
            {
                selected = Some(Pick::Link(i))
            }
        }
        if selected.is_some() {
            self.cancel();
            self.select(s, selected, true);
        }
    }

    pub(super) fn inspector(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        self.header(ui, panel);
        let p = panel.palette;
        let command = if let Some(pick) = self.tools.selected {
            let gap = self.tools.node().is_some_and(|i| self.grid.items[i].gap());
            let label = if gap {
                None
            } else {
                self.rename(ui, panel, pick)
            };
            let next = match pick {
                Pick::Link(i) => self.link_controls(ui, panel, i),
                Pick::Port(port) => self.item_controls(ui, p, port.node),
            };
            label.or(next)
        } else {
            let columns = self.column_controls(ui, p, 0);
            ui.label("Place a shape");
            let key = match self.tools.adding {
                Some(New::Shape(k)) => STENCILS[k].key,
                _ => "",
            };
            if let Some(k) = palette(ui, p, key) {
                self.tools.arm(New::Shape(k), false)
            }
            columns
        };
        self.outline(ui, panel.source, p);
        self.execute(panel.source, panel.view, command?)
    }
}
