//! Lay out the front panel in the same coordinate system used by the SVG.
use super::{
    Cabinet, Study,
    design::Project,
    geometry::{Geometry, Opening},
    units::Units,
    view,
};
use egui::{Align2, FontId, Pos2, Rect, Sense, StrokeKind, Ui, vec2};

#[derive(Default)]
pub(super) struct Front {
    index: usize,
    grab: Option<[f64; 2]>,
    free: bool,
}

impl Cabinet {
    pub(super) fn build(&mut self, ui: &mut Ui, h: f32, study: &Study) {
        let g = &study.body;
        let u = self.units;
        let height = (h * 0.59).max(280.);
        let wide = ui.available_width() >= 685.;
        if wide {
            ui.horizontal_top(|ui| {
                let total = ui.available_width();
                let show_box = total >= 1320. && height >= 380.;
                let w = if show_box {
                    (total - 360.) * 0.53
                } else {
                    (total * 0.57).min(total - 296.)
                };
                ui.allocate_ui_with_layout(
                    vec2(w, height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        self.front.draw(ui, &mut self.project, g, u, height);
                    },
                );
                if show_box {
                    let preview = total - w - 350. - ui.spacing().item_spacing.x * 2.;
                    ui.allocate_ui_with_layout(
                        vec2(preview, height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| self.preview.show(ui, g, height),
                    );
                }
                ui.vertical(|ui| self.front.controls(ui, &mut self.project, study, u));
            });
        } else {
            self.front.draw(ui, &mut self.project, g, u, height);
            self.front.controls(ui, &mut self.project, study, u);
        }
        ui.separator();
        let ready = study.faults.is_empty()
            && !ui.input(|i| i.pointer.any_down() && i.pointer.is_decidedly_dragging());
        ui.horizontal_wrapped(|ui| {
            ui.strong("Shop drawings");
            ui.add_enabled_ui(ready, |ui| {
                let template = g.clone();
                self.export
                    .bytes_export(ui, "baffle.svg", move |_| Ok(template.svg().into_bytes()));
                let stock = g.clone();
                self.export.bytes_export(ui, "panels.csv", move |_| {
                    Ok(stock.stock_csv().into_bytes())
                });
                view::copy_action(ui, "Copy SVG", true, || g.svg());
                view::copy_action(ui, "Copy CSV", true, || g.stock_csv());
            });
            self.export.export_status(ui, &["baffle.svg", "panels.csv"]);
        });
        if wide {
            ui.columns(2, |cols| {
                stock(&mut cols[0], g, u);
                self.front.schedule(&mut cols[1], g, u);
            });
        } else {
            stock(ui, g, u);
            self.front.schedule(ui, g, u);
        }
        if g.opposed {
            ui.label(
                "Side pairs share one layout. Wire both cones for simultaneous outward travel.",
            );
        }
        if !g.ribs.is_empty() {
            ui.label(format!(
                "Brace front edge   {} from face · template in SVG",
                u.length(g.brace_z)
            ));
        }
        if matches!(
            g.shape,
            super::design::Shape::Wedge | super::design::Shape::Wedge2
        ) {
            let (rise, slope) = g.shape.slope(g.height);
            ui.label(format!("Side profile   ·   top depth {}   ·   slope {:.2}° over {}   ·   trim blanks to fit",u.length(g.depth-rise*slope),slope.atan().to_degrees(),u.length(rise)));
        }
        ui.weak("SVG at 1:1 in mm. Verify mounting dimensions and bevels before cutting. Stock excludes kerf.");
    }
}

fn stock(ui: &mut Ui, g: &Geometry, u: Units) {
    ui.strong(format!("Cut list · {} stock", u.length(g.wall)));
    egui::Grid::new("panels")
        .striped(true)
        .min_col_width(20.)
        .spacing(vec2(11., 6.))
        .show(ui, |ui| {
            ui.weak("Qty");
            ui.weak("Panel");
            ui.weak("Size");
            ui.end_row();
            for part in g.panels() {
                ui.label(part.count.to_string());
                ui.label(part.name);
                ui.monospace(u.dimensions(&[part.w, part.h]));
                ui.end_row();
            }
        });
    let tubes = g.openings.iter().filter(|o| !o.slot && !o.driver()).count();
    if tubes > 0 && g.length > g.wall {
        ui.label(format!(
            "{tubes} × tube · ID {} · length {}",
            u.length(g.bore),
            u.length(g.length)
        ));
    }
}

impl Front {
    fn controls(&mut self, ui: &mut Ui, p: &mut Project, study: &Study, u: Units) {
        let g = &study.body;
        let item = g
            .openings
            .iter()
            .find(|o| o.index == self.index)
            .unwrap_or(&g.openings[0]);
        self.index = item.index;
        ui.spacing_mut().interact_size.y = 25.;
        ui.spacing_mut().item_spacing.y = 4.;
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("hole")
                .selected_text(item.name())
                .show_ui(ui, |ui| {
                    for o in &g.openings {
                        ui.selectable_value(&mut self.index, o.index, o.name());
                    }
                });
            if g.opposed && p.vented {
                if ui.selectable_label(g.side(*item), "Sides").clicked() {
                    self.index = 0;
                }
                if ui.selectable_label(!g.side(*item), "Front").clicked() {
                    self.index = super::MAX_DRIVERS;
                }
            }
            let mut snap = !self.free;
            if ui
                .checkbox(&mut snap, "Snap")
                .on_hover_text(
                    "Snap to center lines and other openings. Hold Shift for fine placement.",
                )
                .changed()
            {
                self.free = !snap;
            }
        });
        let mut center = item.center;
        let horizontal = if g.side(*item) {
            ("Z from front", g.depth)
        } else {
            ("X from left", g.width)
        };
        for (i, (name, bound)) in [horizontal, ("Y from top", g.height)]
            .into_iter()
            .enumerate()
        {
            u.edit(ui, name, &mut center[i], 0.0..=bound, 0.5, "mm");
            p.offsets[item.index][i] += center[i] - item.center[i];
        }
        ui.strong(format!("Cutout   {}", cut(*item, u)));
        ui.horizontal_wrapped(|ui| {
            if ui.button("Recenter").clicked() {
                p.offsets[self.index] = [0.; 2];
            }
            if ui.button("Reset layout").clicked() {
                p.clear_offsets();
            }
            if ui.button("Fit baffle").clicked() {
                p.fit();
            }
        });
        ui.weak("Drag a rim or type its center. The dashed line marks the inside walls.");
        Self::clearances(ui, p, study, u);
    }

    fn clearances(ui: &mut Ui, p: &Project, study: &Study, u: Units) {
        let g = &study.body;
        if study.faults.is_empty() {
            ui.label(format!("Basket clearance   {}", u.length(g.rear_gap(true))));
            if study.size.fb > 0. {
                let gap = g.rear_gap(false);
                let text = format!("Port clearance   {}", u.length(gap));
                if gap < p.vent.equivalent_diameter() {
                    ui.colored_label(ui.visuals().warn_fg_color, text)
                        .on_hover_text("Less than one port diameter of free space.");
                } else {
                    ui.label(text);
                }
            }
        } else {
            for fault in study.faults.iter().take(3) {
                ui.colored_label(ui.visuals().warn_fg_color, fault);
            }
            ui.weak("Resolve the fit issues to export drawings.");
        }
    }

    fn schedule(&mut self, ui: &mut Ui, g: &Geometry, u: Units) {
        let (factor, label) = u.factor("mm");
        ui.strong(if g.opposed {
            format!("Side pairs from front · ports from left · {label}")
        } else {
            format!("Centers from top left · {label}")
        });
        egui::Grid::new("hole_sizes")
            .striped(true)
            .min_col_width(34.)
            .spacing(vec2(10., 4.))
            .show(ui, |ui| {
                for title in [
                    "Opening",
                    if g.opposed { "Z / X" } else { "X" },
                    "Y",
                    "Cutout",
                ] {
                    ui.weak(title);
                }
                ui.end_row();
                for o in &g.openings {
                    ui.selectable_value(&mut self.index, o.index, o.name());
                    for v in o.center {
                        ui.monospace(format!(
                            "{:.*}",
                            if u == Units::Metric { 1 } else { 3 },
                            v / factor
                        ));
                    }
                    ui.monospace(cut(*o, u));
                    ui.end_row();
                }
            });
    }

    pub(super) fn draw(&mut self, ui: &mut Ui, p: &mut Project, g: &Geometry, u: Units, h: f32) {
        let (outer, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click_and_drag());
        let area = outer.shrink2(vec2(44., 26.)).translate(vec2(18., 6.));
        let side = g.opposed && (self.index < super::MAX_DRIVERS || !p.vented);
        let size = vec2(if side { g.depth } else { g.width } as f32, g.height as f32);
        let scale = (area.size() / size).min_elem();
        let panel = Rect::from_center_size(area.center(), size * scale);
        let hover = self.interact(&response, p, g, panel, scale, side);
        let plan = Plan {
            paper: panel,
            scale,
            paint: ui.painter_at(outer),
        };
        plan.background(ui, g, u, outer, side);
        for &o in g.openings.iter().filter(|o| g.side(**o) == side) {
            let clash = !g.fits(p, o)
                || g.openings
                    .iter()
                    .any(|&b| b.index != o.index && g.clash(o, b));
            plan.opening(ui, o, o.index == self.index, hover == Some(o.index), clash);
        }
    }
    fn interact(
        &mut self,
        response: &egui::Response,
        p: &mut Project,
        g: &Geometry,
        panel: Rect,
        scale: f32,
        side: bool,
    ) -> Option<usize> {
        let ui = &response.ctx;
        let world = |v: Pos2| <[f32; 2]>::from((v - panel.min) / scale).map(f64::from);
        let hit = |v| {
            g.openings
                .iter()
                .rev()
                .find(|o| g.side(**o) == side && o.contains(world(v)))
        };
        let hover = response.hover_pos().and_then(hit);
        if response.drag_started() || response.clicked() {
            self.grab = None;
            if let Some(origin) = ui
                .input(|i| i.pointer.press_origin())
                .or(response.interact_pointer_pos())
                && let Some(o) = hit(origin)
            {
                let start = world(origin);
                self.index = o.index;
                self.grab = Some(std::array::from_fn(|i| start[i] - o.center[i]));
            }
        }
        if response.dragged()
            && let Some(pos) = response.interact_pointer_pos()
            && let Some(grab) = self.grab
        {
            let pointer = world(pos);
            let target = std::array::from_fn(|i| pointer[i] - grab[i]);
            let snap = if self.free || ui.input(|i| i.modifiers.shift) {
                0.
            } else {
                5. / f64::from(scale)
            };
            self.place(p, g, target, snap);
        }
        if response.dragged() {
            response.clone().on_hover_cursor(egui::CursorIcon::Grabbing);
        } else if hover.is_some() {
            response.clone().on_hover_cursor(egui::CursorIcon::Grab);
        }
        hover.map(|o| o.index)
    }
    fn place(&self, p: &mut Project, g: &Geometry, target: [f64; 2], snap: f64) {
        let Some(current) = g.openings.iter().find(|o| o.index == self.index) else {
            return;
        };
        for (i, limit) in [if g.side(*current) { g.depth } else { g.width }, g.height]
            .into_iter()
            .enumerate()
        {
            let mut v = target[i].clamp(0., limit);
            let lines = std::iter::once(limit * 0.5).chain(
                g.openings
                    .iter()
                    .filter(|o| o.index != current.index && g.side(**o) == g.side(*current))
                    .map(|o| o.center[i]),
            );
            if let Some(line) = lines.min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs()))
                && (line - v).abs() < snap
            {
                v = line;
            }
            p.offsets[self.index][i] += v - current.center[i];
        }
    }
}

fn cut(o: Opening, u: Units) -> String {
    if o.slot {
        u.dimensions(&o.cut)
    } else {
        format!("Ø {}", u.length(o.cut[0]))
    }
}
struct Plan {
    paper: Rect,
    scale: f32,
    paint: egui::Painter,
}
impl Plan {
    fn background(&self, ui: &Ui, g: &Geometry, u: Units, outer: Rect, side: bool) {
        let r = self.paper;
        let p = &self.paint;
        let ink = ui.visuals().text_color();
        let grid = view::plot_grid(ui);
        p.rect_filled(outer, 6., view::plot_bg(ui));
        let outline = |inset| {
            (if side {
                g.side_profile(inset)
            } else {
                g.profile(inset)
            })
            .into_iter()
            .map(|[x, y]| r.min + vec2(x as f32, y as f32) * self.scale)
            .collect::<Vec<_>>()
        };
        p.add(egui::Shape::convex_polygon(
            outline(0.),
            ui.visuals().panel_fill,
            (1.4, ink),
        ));
        let mut inside = outline(g.wall);
        inside.push(inside[0]);
        p.extend(egui::Shape::dashed_line(&inside, (1., ink), 5., 4.));
        p.hline(r.x_range(), r.center().y, (1., grid));
        p.vline(r.center().x, r.y_range(), (1., grid));
        p.text(
            r.center_top() - vec2(0., 14.),
            Align2::CENTER_CENTER,
            if side {
                format!("Sides · front at left · {}", u.length(g.depth))
            } else if g.opposed {
                format!("Front · {}", u.length(g.width))
            } else {
                u.length(g.width)
            },
            FontId::monospace(12.),
            ink,
        );
        let mid = r.left_center();
        let text = p.layout_no_wrap(u.length(g.height), FontId::monospace(12.), ink);
        let at = mid + vec2(-16. - text.size().y * 0.5, text.size().x * 0.5);
        p.add(egui::epaint::TextShape::new(at, text, ink).with_angle(-std::f32::consts::FRAC_PI_2));
    }
    fn opening(&self, ui: &Ui, o: Opening, selected: bool, hovered: bool, clash: bool) {
        let c = self.paper.min + vec2(o.center[0] as f32, o.center[1] as f32) * self.scale;
        let p = &self.paint;
        let ink = if clash {
            ui.visuals().error_fg_color
        } else if selected {
            ui.visuals().hyperlink_color
        } else {
            ui.visuals().text_color()
        };
        let edge = if selected || hovered { 2.5 } else { 1.2 };
        let bg = view::plot_bg(ui);
        let draw = |a: [f64; 2], fill, width| {
            let size = vec2(a[0] as f32, a[1] as f32) * self.scale;
            if o.slot {
                p.rect(
                    Rect::from_center_size(c, size),
                    0.,
                    fill,
                    (width, ink),
                    StrokeKind::Middle,
                );
            } else {
                p.circle(c, size.x * 0.5, fill, (width, ink));
            }
        };
        draw(o.outer, ink.lerp_to_gamma(bg, 0.72), edge);
        draw(o.cut, bg, if o.cut == o.outer { edge } else { 1. });
        p.hline(c.x - 4.0..=c.x + 4., c.y, (1., ink));
        p.vline(c.x, c.y - 4.0..=c.y + 4., (1., ink));
        if o.cut[0].min(o.cut[1]) as f32 * self.scale > 49. {
            p.text(
                c + vec2(0., 15.),
                Align2::CENTER_CENTER,
                o.name(),
                FontId::proportional(12.),
                ink,
            );
        }
    }
}
