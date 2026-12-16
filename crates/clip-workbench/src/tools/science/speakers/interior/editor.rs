use super::super::{Cabinet, Curves, Study, Units, simulation::Settings};
use super::{
    Divider, Geometry, Interior, Layout, Lining, MAX, Material, Project, Section, drawing::Drawing,
    search::Search,
};
use egui::{Ui, vec2};

#[derive(Default, PartialEq)]
enum Tab {
    #[default]
    Panels,
    Duct,
    Lining,
    Optimize,
}
pub struct Editor {
    tab: Tab,
    drawing: Drawing,
    folds: usize,
    opening: f64,
    search: Search,
    proposed: bool,
}
impl Default for Editor {
    fn default() -> Self {
        Self {
            tab: Tab::Panels,
            drawing: Drawing::default(),
            folds: 1,
            opening: 0.22,
            search: Search::default(),
            proposed: false,
        }
    }
}
impl Editor {
    pub fn sync(&mut self, ui: &Ui, p: Project, settings: Settings) {
        self.search.sync(ui, p, settings);
        self.proposed &= self.search.preview().is_some();
    }
    pub fn controls(&mut self, ui: &mut Ui, p: &mut Project, settings: Settings, u: Units) {
        ui.spacing_mut().button_padding.x = 5.;
        ui.spacing_mut().item_spacing.x = 4.;
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in [
                (Tab::Panels, "Panels"),
                (Tab::Duct, "Duct"),
                (Tab::Lining, "Lining"),
                (Tab::Optimize, "Optimize"),
            ] {
                if ui.selectable_value(&mut self.tab, tab, label).clicked() {
                    self.proposed = false;
                }
            }
        });
        ui.separator();
        match self.tab {
            Tab::Panels => self.panels(ui, p, u),
            Tab::Duct => duct(ui, p, u),
            Tab::Lining => lining(ui, &mut p.interior.lining, u),
            Tab::Optimize => self.search.controls(ui, p, settings, u),
        }
    }
    fn panels(&mut self, ui: &mut Ui, p: &mut Project, u: Units) {
        let inside = &mut p.interior;
        let i = &mut self.drawing.selected;
        *i = (*i).min(inside.count.saturating_sub(1));
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(inside.count < MAX, egui::Button::new("+ Panel"))
                .clicked()
            {
                *i = inside.count;
                let z = 0.55 + 0.045 * (*i as f64);
                inside.push([z, 0.1], [z + 0.08, 0.58], 0.);
            }
            for n in 0..inside.count {
                ui.selectable_value(i, n, (n + 1).to_string());
            }
        });
        if inside.count > 0 {
            let remove = ui
                .horizontal(|ui| {
                    ui.strong(format!("Panel {}", *i + 1));
                    ui.button("Delete").clicked()
                })
                .inner
                || (!ui.ctx().egui_wants_keyboard_input()
                    && ui.input(|i| i.key_pressed(egui::Key::Delete)));
            if remove {
                inside.count -= 1;
                inside.panels.copy_within(*i + 1..=inside.count, *i);
                inside.panels[inside.count] = Divider::default();
                return;
            }
            if let Ok(s) = p.size() {
                let section = p.section(s.depth);
                endpoints(ui, &mut p.interior.panels[*i], section, u);
                ui.weak(format!("All panels displace {}", u.volume(s.panels)));
            }
        } else {
            ui.label("Drag inside the box to draw a panel, or choose a starting layout above the section.");
        }
        ui.separator();
        ui.strong("Layout settings");
        ui.horizontal_wrapped(|ui| {
            ui.label("Fold pairs");
            for n in 1..=3 {
                ui.selectable_value(&mut self.folds, n, n.to_string());
            }
        });
        percent(ui, "Passage", &mut self.opening, 12.0..=32.);
        ui.weak("Choose a layout above the drawing to use these settings.");
        if p.fixed {
            u.edit(ui, "Outside depth", &mut p.depth, 5.0..=10000., 1., "mm");
            if let Some(old) = passage_length(p) {
                let mut length = old;
                u.edit(ui, "Path ≈", &mut length, 50.0..=50000., 1., "mm");
                if length != old {
                    p.depth = depth_for_length(*p, length);
                }
            }
        } else {
            u.edit(ui, "Net volume", &mut p.net, 0.1..=5000., 0.1, "L");
        }
    }
    fn layouts(&mut self, ui: &mut Ui, p: &mut Project) {
        ui.horizontal_wrapped(|ui|{
            ui.label("Layout");
            for (layout,label) in Layout::ALL{
                let help=match layout{
                    Layout::Open=>"Remove dividers and straighten the duct",
                    Layout::Line=>"Replace dividers and braces, fix outside size and install a short front slot",
                    _=>"Replace dividers and braces and straighten the duct",
                };
                if ui.button(label).on_hover_text(help).clicked(){
                    layout.install(p,self.folds,self.opening);
                    self.drawing=Drawing::default();
                    self.tab=Tab::Panels;
                    self.proposed=false;
                }
            }
        });
    }
}
fn passage_length(p: &Project) -> Option<f64> {
    let g = Geometry::new(p, p.size().ok()?);
    Some(super::drawing::path_length(&g.passage()?))
}
// On a fixed box the heights remain constant, and each horizontal run
// varies monotonically with depth. Stop at the first buildable length.
fn depth_for_length(mut p: Project, target: f64) -> f64 {
    let (mut low, mut high) = (5., 10000.);
    let mut best = p.depth;
    for _ in 0..24 {
        p.depth = (low + high) / 2.;
        if let Some(g) = p.size().ok().map(|size| Geometry::new(&p, size))
            && g.faults(&p).is_empty()
            && let Some(points) = g.passage()
            && super::drawing::path_length(&points) >= target
        {
            high = p.depth;
            best = p.depth;
        } else {
            low = p.depth;
        }
    }
    best
}
fn endpoints(ui: &mut Ui, panel: &mut Divider, s: Section, u: Units) {
    ui.weak("From the outer front and top");
    for (label, coord) in ["A", "B"].into_iter().zip(&mut panel.ends) {
        let old = s.point(*coord);
        let mut pos = old;
        u.edit(
            ui,
            &format!("{label} · Depth"),
            &mut pos.x,
            s.wall..=s.end(old.y).max(s.wall),
            0.5,
            "mm",
        );
        u.edit(
            ui,
            &format!("{label} · Down"),
            &mut pos.y,
            s.wall..=s.height - s.wall,
            0.5,
            "mm",
        );
        if pos != old {
            *coord = s.fraction(pos);
        }
    }
    let length = panel.full(s).length();
    let mut gap = panel.gap * length;
    u.edit(
        ui,
        "Center opening",
        &mut gap,
        0.0..=0.9 * length,
        0.5,
        "mm",
    );
    if length > 0. && gap != panel.gap * length {
        panel.gap = (gap / length).min(0.9);
    }
    ui.label(format!(
        "Span {} · {} thick",
        u.length(length),
        u.length(s.wall)
    ));
}
fn percent(ui: &mut Ui, label: &str, value: &mut f64, range: std::ops::RangeInclusive<f64>) {
    let mut pct = *value * 100.;
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        if ui
            .add(egui::Slider::new(&mut pct, range).suffix("%"))
            .changed()
        {
            *value = pct / 100.;
        }
    });
}
fn lining(ui: &mut Ui, l: &mut Lining, u: Units) {
    ui.strong("Wall treatment");
    ui.horizontal_wrapped(|ui| {
        for (mat, label) in [
            (Material::Bare, "Bare"),
            (Material::Polyester, "Polyester"),
            (Material::Foam, "Foam"),
            (Material::Mineral, "Mineral wool"),
        ] {
            ui.selectable_value(&mut l.material, mat, label);
        }
    });
    let Some(res) = l.material.resistivity() else {
        return;
    };
    u.edit(ui, "Thickness", &mut l.thickness, 1.0..=150., 0.5, "mm");
    percent(ui, "Coverage", &mut l.coverage, 0.0..=100.);
    ui.separator();
    ui.strong("Treated faces");
    egui::Grid::new("treated_walls").show(ui, |ui| {
        for (i, (label, on)) in ["Left", "Right", "Top", "Bottom", "Front", "Rear"]
            .into_iter()
            .zip(&mut l.walls)
            .enumerate()
        {
            ui.checkbox(on, label);
            if i % 2 == 1 {
                ui.end_row();
            }
        }
    });
    ui.weak(format!(
        "Nominal flow resistivity {:.0} Pa·s/m². Coverage scales damping on each checked wall.",
        res
    ));
}
fn duct(ui: &mut Ui, p: &mut Project, u: Units) {
    if !p.vented {
        if ui.button("Add front vent").clicked() {
            p.vented = true;
        }
        return;
    }
    ui.strong("Port routing");
    ui.horizontal_wrapped(|ui| {
        for (n, label) in ["Straight", "Turn up", "U return"].into_iter().enumerate() {
            ui.selectable_value(&mut p.interior.bends, n, label);
        }
    });
    if p.fixed {
        u.edit(ui, "Total length", &mut p.length, 1.0..=10000., 1., "mm");
    } else {
        u.edit(ui, "Nominal Fb", &mut p.fb, 5.0..=300., 0.1, "Hz");
    }
    if p.interior.bends > 0 {
        u.edit(
            ui,
            "Turn depth",
            &mut p.interior.turn,
            1.0..=10000.,
            1.,
            "mm",
        );
        if p.interior.bends == 2 {
            u.edit(ui, "Rise", &mut p.interior.rise, 1.0..=10000., 1., "mm");
        }
        ui.weak("Lengths follow the centerline. The last leg takes up the remaining length.");
    }
    if let Ok(size) = p.size() {
        let g = Geometry::new(p, size);
        if let Some(o) = g.openings.iter().find(|o| !o.driver()) {
            ui.separator();
            if g.length <= g.wall {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "No usable duct. Increase port area or lower tuning.",
                );
            } else {
                ui.strong(format!("Total {}", u.length(g.length)));
            }
            if g.folded()
                && let Some(msg) = g.bend_error(*o)
            {
                ui.colored_label(ui.visuals().warn_fg_color, msg);
            }
            for (i, leg) in g.route(*o).legs().enumerate() {
                super::super::read(ui, ["Inward", "Up", "Return"][i], u.length(leg.length()));
            }
            if !g.faults(p).is_empty() {
                if let Some(fit) = fit_bends(p, size) {
                    if ui
                        .button(format!("Fit with {} bend(s)", fit.bends))
                        .clicked()
                    {
                        p.interior = fit;
                    }
                } else {
                    ui.weak("No bend fit found. Try a shorter port or a deeper box.");
                }
            }
        }
    }
}
fn fit_bends(p: &Project, size: super::super::Size) -> Option<Interior> {
    let mut trial = *p;
    for bends in [1, 2] {
        trial.interior.bends = bends;
        for z in (2..=9).rev() {
            trial.interior.turn = (size.depth * z as f64 / 10.).round().max(1.);
            for y in 1..=if bends == 1 { 1 } else { 8 } {
                trial.interior.rise = (p.height * y as f64 / 10.).round().max(1.);
                if Geometry::new(&trial, size).faults(&trial).is_empty() {
                    return Some(trial.interior);
                }
            }
        }
    }
    None
}

impl Cabinet {
    pub(in super::super) fn interior_page(&mut self, ui: &mut Ui, h: f32, study: &Study) {
        let top = ui.cursor().top();
        let e = &mut self.editor;
        e.layouts(ui, &mut self.project);
        let proposal = e.search.proposal();
        ui.horizontal_wrapped(|ui| {
            ui.strong("Side section");
            if proposal.is_some() {
                ui.selectable_value(&mut e.proposed, false, "Current");
                ui.selectable_value(&mut e.proposed, true, "Proposed");
            }
            if let Some(error) = study.faults.first() {
                ui.colored_label(ui.visuals().warn_fg_color, error);
            } else if e.proposed
                && let Some(curve) = e.search.preview()
            {
                curve.mode_caption(ui);
            } else {
                study.caption(ui);
            }
        });
        let alternative = proposal
            .filter(|_| e.proposed)
            .and_then(|p| p.size().ok().map(|s| Geometry::new(&p, s)));
        let g = alternative.as_ref().unwrap_or(&study.body);
        let remaining = h - (ui.cursor().top() - top);
        let upper = (remaining * 0.60).min(remaining - 191.).max(224.);
        let w = ui.available_width();
        let mut section = |ui: &mut Ui| {
            if e.drawing.show(
                ui,
                &mut self.project,
                g,
                self.units,
                upper,
                alternative.is_none(),
            ) {
                e.tab = Tab::Panels;
            }
        };
        if w > 1000. && upper > 280. {
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(w * 0.53, upper),
                    egui::Layout::top_down(egui::Align::Min),
                    &mut section,
                );
                ui.vertical(|ui| self.preview.show(ui, g, upper));
            });
        } else {
            section(ui);
        }
        let proposed = e.search.preview();
        let pinned = self
            .saved
            .filter(|_| proposed.is_none() && study.status.is_none())
            .and_then(|p| self.comparison.study(ui, p, self.settings).ok())
            .filter(|s| s.status.is_none());
        let curves = Curves {
            current: &study.curve,
            pinned: proposed.or_else(|| pinned.as_ref().map(|s| s.curve.as_ref())),
            complete: study.status.is_none(),
            proposed: proposed.is_some(),
        };
        self.charts.show(
            ui,
            &curves,
            (h - (ui.cursor().top() - top) - 2.).max(184.),
            true,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn path_edit_resizes_the_cabinet_and_keeps_the_port() {
        let mut p = Project::default();
        Layout::Line.install(&mut p, 1, 0.22);
        let target = passage_length(&p).unwrap() + 200.;
        let slot = p.length;
        p.depth = depth_for_length(p, target);
        assert!((passage_length(&p).unwrap() - target).abs() < 0.01);
        assert_eq!(p.length, slot);
        assert!(Geometry::new(&p, p.size().unwrap()).faults(&p).is_empty());
    }
    #[test]
    fn fit_bends_keeps_a_long_port_inside_without_retuning() {
        let mut p = Project {
            fixed: true,
            depth: 425.,
            length: 585.,
            ..Default::default()
        };
        let s = p.size().unwrap();
        assert!(!Geometry::new(&p, s).faults(&p).is_empty());
        p.interior = fit_bends(&p, s).unwrap();
        assert!(Geometry::new(&p, s).faults(&p).is_empty());
        assert_eq!(p.size().unwrap().fb, s.fb);
    }
}
