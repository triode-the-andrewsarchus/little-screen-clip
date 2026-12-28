//! A single symbol picker for the creation toolbar and the selected shape.
//! The toolbar and inspector share gestures and glyphs across native graph editors.
use super::*;
use clip_ui::buttons::{ButtonRole::Secondary, selection_button, toggle};
use egui::{Color32, Painter};

#[derive(Default)]
pub(super) struct Create {
    pub shape: &'static str,
    pub arrow: Arrow,
    pub dashed: bool,
}

impl Create {
    pub(super) fn link_options(&mut self, ui: &mut Ui, p: &AppPalette, message: &mut String) {
        let arrow = match self.arrow {
            Arrow::Forward => "→",
            Arrow::Reverse => "←",
            Arrow::Both => "↔",
            Arrow::Line => "—",
        };
        let summary = if self.dashed { "Dashed" } else { "New link" };
        let button = ui
            .add(
                Secondary
                    .button(format!("{arrow}  {summary}  ▾"), p)
                    .compact(),
            )
            .on_hover_text("Choose direction, label and style for new links");
        egui::Popup::menu(&button)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_min_width(258.);
                ui.strong("New connections");
                ui.horizontal(|ui| {
                    self.arrow.choose(ui, "graph_new_dir");
                    toggle(ui, &mut self.dashed, "Dashed");
                });
                field(ui, message, "Optional label", 252.);
                ui.small("Drag from the starting item to its destination.");
            });
    }
}

impl Graph {
    pub(super) fn valid_title(&self, text: &str) -> bool {
        if self.regions.is_some() {
            block::valid(text)
        } else {
            d2::valid(text)
        }
    }

    pub(super) fn new_item(
        &mut self,
        ui: &mut Ui,
        page: &drawing::plane::Page<'_>,
        view: &mut canvas::View,
    ) -> Option<String> {
        let (s, p) = (page.source, page.palette);
        let (valid, add) = self.item_name(ui, p);
        let port = match self.board.selected {
            Some(Pick::Port(port)) if port.node < self.nodes.len() => Some(port),
            _ => None,
        };
        let insertion = self.selected.filter(|_| self.regions.is_some());
        let follow = self.follow_button(ui, p, valid, insertion.is_some());
        let mut inside = false;
        if let Some(areas) = &self.regions {
            if let Some(next) = areas.header(ui, p, s, self, view) {
                return Some(next);
            }
        } else {
            inside = ui
                .add_enabled(
                    valid && port.is_some_and(|port| !self.nodes[port.node].table(s)),
                    Secondary.button("Add inside", p).compact(),
                )
                .on_disabled_hover_text("Select a parent and name the new child")
                .on_hover_text("Give this shape a child, or add another item inside a group")
                .clicked();
        }
        ui.separator();
        self.create.link_options(ui, p, &mut self.message);
        let (id, next) = if inside {
            self.add_inside(s, port?.node)
        } else if let Some(i) = insertion.filter(|_| follow) {
            self.report_block(self.insert_step(s, i))?
        } else if add || follow {
            self.add(s, port.filter(|_| follow))
        } else {
            return None;
        };
        view.focus = Some(id);
        Some(next)
    }

    fn follow_button(&self, ui: &mut Ui, p: &AppPalette, valid: bool, insert: bool) -> bool {
        let (label, help) = if insert {
            (
                "Insert",
                "Place this node on the selected segment. Both halves inherit the link attributes.",
            )
        } else {
            (
                "Add after",
                "Add a sibling and connect the selected item to it",
            )
        };
        // Inserting on a segment inherits its attributes, independent of the new-link defaults.
        let allowed = if insert {
            self.links.len() < 256
        } else {
            self.can_link() && self.selected_node.is_some()
        };
        ui.add_enabled(valid && allowed, Secondary.button(label, p).compact())
            .on_hover_text(help)
            .on_disabled_hover_text("Name the next item and select a starting point")
            .clicked()
    }

    fn item_name(&mut self, ui: &mut Ui, p: &AppPalette) -> (bool, bool) {
        ui.spacing_mut().item_spacing.x = 5.;
        self.choose_symbol(ui, p);
        let enter = text_field(
            ui,
            &mut self.name,
            "New name",
            &mut self.native.name_focus,
            148.,
            128,
        );
        let valid = self.nodes.len() < 64 && self.valid_title(&self.name);
        let here = self.regions.as_ref().is_some_and(|m| m.active.is_some());
        let add = action(ui, p, if here { "Add here" } else { "Add" }, valid);
        (valid, add || valid && enter)
    }

    fn choose_symbol(&mut self, ui: &mut Ui, p: &AppPalette) {
        if let Some(shape) = picker(ui, p, self.shapes(), self.create.shape, |_| true) {
            self.create.shape = shape;
            self.native.name_focus = true;
        }
    }
}

fn label<'a>(shapes: &[(&'a str, &str)], shape: &'a str) -> &'a str {
    if shape.is_empty() {
        return "Box";
    }
    shapes.iter().find(|e| e.1 == shape).map_or(shape, |e| e.0)
}

pub(super) fn picker(
    ui: &mut Ui,
    p: &AppPalette,
    shapes: &'static [(&'static str, &'static str)],
    current: &str,
    permitted: impl Fn(&str) -> bool,
) -> Option<&'static str> {
    let button = ui
        .add(
            Secondary
                .button(format!("{}   ▾", short(label(shapes, current), 16)), p)
                .compact(),
        )
        .on_hover_text("Choose a shape");
    menu(&button, p, shapes, current, permitted)
}

pub(super) fn menu(
    button: &egui::Response,
    p: &AppPalette,
    shapes: &'static [(&'static str, &'static str)],
    current: &str,
    permitted: impl Fn(&str) -> bool,
) -> Option<&'static str> {
    let mut choice = None;
    egui::Popup::menu(button).width(340.).show(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(4.);
        for row in shapes.chunks(4) {
            ui.horizontal(|ui| {
                for &(name, kind) in row {
                    let active = kind == current || current.is_empty() && kind == shapes[0].1;
                    let response = ui
                        .add_enabled_ui(permitted(kind), |ui| {
                            tile(ui, p, name, active, |painter, r, ink| {
                                paint(painter, r, kind, ink)
                            })
                        })
                        .inner
                        .on_disabled_hover_text(
                            "Changing this shape would reinterpret its children.",
                        );
                    if response.clicked() {
                        choice = Some(kind);
                        ui.close();
                    }
                }
            });
        }
    });
    choice
}

pub(super) fn tile(
    ui: &mut Ui,
    p: &AppPalette,
    name: &str,
    active: bool,
    draw: impl FnOnce(&Painter, Rect, Color32),
) -> egui::Response {
    let response = ui.add_sized([80., 65.], selection_button(None, "", active, p));
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), active, name)
    });
    let r = response.rect;
    let ink = ui
        .style()
        .interact_selectable(&response, active)
        .fg_stroke
        .color;
    let glyph = Rect::from_center_size(r.center() - vec2(0., 9.), vec2(36., 24.));
    draw(ui.painter(), glyph, ink);
    ui.painter().text(
        r.center_bottom() - vec2(0., 7.),
        Align2::CENTER_BOTTOM,
        name,
        FontId::proportional(13.),
        ink,
    );
    response
}

fn curves(p: &Painter, r: Rect, kind: &str, stroke: Stroke) {
    let at = |x, y| r.min + r.size() * vec2(x, y);
    let arc = |points| {
        p.add(egui::epaint::CubicBezierShape::from_points_stroke(
            points,
            false,
            Color32::TRANSPARENT,
            stroke,
        ));
    };
    match kind {
        "person" | "actor" => {
            p.circle_stroke(at(0.5, 0.28), 6., stroke);
            arc([at(0.2, 1.), at(0.2, 0.36), at(0.8, 0.36), at(0.8, 1.)]);
            p.line_segment([at(0.2, 1.), at(0.8, 1.)], stroke);
        }
        "queue" => {
            for y in [0., 1.] {
                p.line_segment([at(0.15, y), at(0.85, y)], stroke);
            }
            for (x, edge) in [(0.15, -0.04), (0.85, 1.04), (0.85, 0.66)] {
                arc([at(x, 0.), at(edge, 0.), at(edge, 1.), at(x, 1.)]);
            }
        }
        "document" => {
            p.add(egui::Shape::line(
                vec![at(0., 0.84), r.left_top(), r.right_top(), at(1., 0.84)],
                stroke,
            ));
            arc([at(0., 0.84), at(0.35, 1.31), at(0.65, 0.37), at(1., 0.84)]);
        }
        _ => {
            p.circle_stroke(r.center(), r.height() * 0.5, stroke);
        }
    }
}

fn symbol_path(kind: &str) -> &'static [(f32, f32)] {
    match kind {
        "callout" => &[
            (0., 0.),
            (1., 0.),
            (1., 0.7),
            (0.72, 0.7),
            (0.46, 1.),
            (0.46, 0.7),
            (0., 0.7),
        ],
        "step" => &[
            (0., 0.),
            (0.76, 0.),
            (1., 0.5),
            (0.76, 1.),
            (0., 1.),
            (0.24, 0.5),
        ],
        "parallelogram" | "flowchart.input" => &[(0.2, 0.), (1., 0.), (0.8, 1.), (0., 1.)],
        "flowchart.loopin" => &[
            (0.25, 0.),
            (0.75, 0.),
            (1., 0.25),
            (1., 1.),
            (0., 1.),
            (0., 0.25),
        ],
        "flowchart.loopout" => &[
            (0., 0.),
            (1., 0.),
            (1., 0.75),
            (0.75, 1.),
            (0.25, 1.),
            (0., 0.75),
        ],
        "hexagon" => &[
            (0., 0.5),
            (0.2, 0.),
            (0.8, 0.),
            (1., 0.5),
            (0.8, 1.),
            (0.2, 1.),
        ],
        "triangle" => &[(0.5, 0.), (1., 1.), (0., 1.)],
        "package" | "folder" => &[
            (0., 0.),
            (0.5, 0.),
            (0.5, 0.21),
            (1., 0.21),
            (1., 1.),
            (0., 1.),
        ],
        _ => &[],
    }
}

fn paint(p: &Painter, r: Rect, kind: &str, ink: Color32) {
    let fill = ink.gamma_multiply(0.09);
    let stroke = Stroke::new(1.3, ink);
    let points = symbol_path(kind);
    if !points.is_empty() {
        let points = points
            .iter()
            .map(|&(x, y)| r.min + r.size() * vec2(x, y))
            .collect();
        p.add(egui::Shape::closed_line(points, stroke));
        return;
    }
    match kind {
        "actor" | "person" | "queue" | "circle" | "document" => return curves(p, r, kind, stroke),
        "beginpoint" | "endpoint" => {
            p.circle_filled(r.center(), 7., ink);
            if kind == "endpoint" {
                p.circle_stroke(r.center(), 11., stroke);
            }
            return;
        }
        "" => {
            let border = [
                r.left_top(),
                r.right_top(),
                r.right_bottom(),
                r.left_bottom(),
                r.left_top(),
            ];
            p.extend(egui::Shape::dashed_line(&border, stroke, 4., 2.));
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                "N",
                FontId::proportional(15.),
                ink,
            );
            return;
        }
        "doublecircle" => {
            for radius in [9., 12.] {
                p.circle_stroke(r.center(), radius, stroke);
            }
            return;
        }
        "plaintext" => {
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                "Aa",
                FontId::proportional(19.),
                ink,
            );
            return;
        }
        "square" => {
            let square = Rect::from_center_size(r.center(), Vec2::splat(r.height()));
            p.rect(square, 1., fill, stroke, StrokeKind::Inside);
            return;
        }
        "roundedbox" => {
            p.rect(r, 6., fill, stroke, StrokeKind::Inside);
            return;
        }
        "mail" => {
            p.rect_stroke(r, 1., stroke, StrokeKind::Inside);
            p.add(egui::Shape::line(
                vec![r.left_top(), r.center(), r.right_top()],
                stroke,
            ));
            return;
        }
        _ => {}
    }
    let symbol = properties::shape(kind);
    symbol.paint(p, r, fill, stroke, 0.5);
    if kind == "record" {
        p.hline(r.x_range(), r.center().y, stroke);
        p.vline(r.center().x, r.center().y..=r.bottom(), stroke);
    } else if matches!(kind, "class" | "sql_table") {
        for y in [r.top() + 8., r.top() + 16.] {
            p.hline(r.x_range(), y, stroke);
        }
        if kind == "sql_table" {
            p.vline(r.left() + 10., r.top() + 8. ..=r.bottom(), stroke);
        }
    }
}
