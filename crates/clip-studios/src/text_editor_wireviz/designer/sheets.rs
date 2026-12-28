use super::*;
use clip_harness::model::ConnectorDef;

mod probes;
mod table;
pub(super) use table::Sheet;

impl WireEditor {
    pub(super) fn wiring_grid(&mut self, ui: &mut Ui, m: &Model) {
        let h = m.editable.harness();
        ui.horizontal_wrapped(|ui| {
            if !self.designer.whole
                && let Some(e @ Endpoint::Cable { cable, conductor }) = self.selected
            {
                egui::ComboBox::from_id_salt("terminate_pin")
                    .selected_text(
                        self.designer
                            .picking
                            .and_then(|p| m.report.names.get(&p))
                            .map_or("Choose pin", String::as_str),
                    )
                    .show_ui(ui, |ui| {
                        for (connector, c) in
                            h.connectors.iter().enumerate().filter(|(_, c)| c.used)
                        {
                            for pin in 0..c.pins.len() {
                                let p = Endpoint::Pin { connector, pin };
                                ui.selectable_value(
                                    &mut self.designer.picking,
                                    Some(p),
                                    &m.report.names[&p],
                                );
                            }
                        }
                    });
                if let Some(Endpoint::Pin { connector, pin }) = self.designer.picking {
                    let max = match conductor {
                        Conductor::Wire(i) => (h.cables[cable].wires.len() - i)
                            .min(h.connectors[connector].pins.len() - pin)
                            .min(64),
                        _ => 1,
                    };
                    self.designer.batch = self.designer.batch.clamp(1, max);
                    ui.label("Count");
                    ui.add(egui::DragValue::new(&mut self.designer.batch).range(1..=max));
                    if ui
                        .button("Connect")
                        .on_hover_text("Consecutive pins and cores from this selection")
                        .clicked()
                    {
                        let batch = (0..self.designer.batch)
                            .map(|n| Edit::Connect {
                                from: Endpoint::Pin {
                                    connector,
                                    pin: pin + n,
                                },
                                to: match conductor {
                                    Conductor::Wire(i) => clip_harness::report::core(cable, i + n),
                                    _ => e,
                                },
                            })
                            .collect();
                        self.queue(Change::Batch(batch));
                    }
                }
            } else {
                ui.weak("Select a conductor to edit its terminations.");
            }
        });
        let t = &m.report.wiring;
        if t.rows.is_empty() {
            ui.weak("Add a cable to show its conductors here.");
        }
        if let Some(i) = self.designer.sheet.show(ui, m, t, &self.connected, None) {
            self.pick(t.rows[i].target);
            self.designer.rail = Rail::Inspect;
        }
    }
    pub(super) fn sheet_view(&mut self, ui: &mut Ui, m: &Model) {
        let r = &m.report;
        if self.designer.tab == Tab::Test {
            self.probes(ui, m);
            return;
        }
        let t = match self.designer.tab {
            Tab::Assembly => {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.designer.show_labels, false, "Cut list");
                    ui.selectable_value(&mut self.designer.show_labels, true, "Labels");
                    ui.weak("Select a row for dimensions and tooling notes.");
                });
                if self.designer.show_labels {
                    &r.labels
                } else {
                    &r.cuts
                }
            }
            Tab::Materials => &r.parts,
            _ => {
                for warning in &m.editable.harness().warnings {
                    ui.weak(warning);
                }
                ui.label("Review against the actual part drawings. A clean check does not certify a harness.");
                if r.issues.rows.is_empty() {
                    ui.strong("No detected conflicts");
                }
                &r.issues
            }
        };
        if let Some(i) = self.designer.sheet.show(ui, m, t, &self.connected, None) {
            let e = t.rows[i].target;
            self.pick(e);
            self.designer.tab = Tab::Design;
            self.designer.rail = Rail::Build;
            self.designer.focus = Some(board::Focus::Part(e));
            self.designer.narrow = true;
        }
    }
    pub(super) fn faces_view(&mut self, ui: &mut Ui, m: &Model) {
        let h = m.editable.harness();
        let mut choice = match self.selected {
            Some(Endpoint::Connector(i) | Endpoint::Pin { connector: i, .. }) => i,
            _ => self
                .connected
                .iter()
                .filter_map(|p| {
                    if let Endpoint::Pin { connector, .. } = p {
                        Some(*connector)
                    } else {
                        None
                    }
                })
                .min()
                .or_else(|| h.connectors.iter().position(|c| c.used))
                .unwrap_or(0),
        };
        ui.horizontal_wrapped(|ui| {
            for (i, c) in h.connectors.iter().enumerate().filter(|(_, c)| c.used) {
                if ui.selectable_label(i == choice, &c.name).clicked() {
                    choice = i;
                    self.pick(Endpoint::Connector(i));
                }
            }
        });
        let Some(c) = h.connectors.get(choice) else {
            return;
        };
        let item = m.part(choice);
        if let Some(def) = item.definition() {
            ui.horizontal_wrapped(|ui| {
                ui.strong(def.name);
                if m.suggested[choice].is_some() {
                    self.suggestion(ui, m, choice);
                }
            });
            ui.columns(2, |cols| {
                self.face(&mut cols[0], m, choice, def, ViewFace::Mating, 224.);
                self.face(&mut cols[1], m, choice, def, ViewFace::Solder, 224.);
            });
        } else if ui.button("Bind a housing in Properties").clicked() {
            self.pick(Endpoint::Connector(choice));
            self.designer.rail = Rail::Build;
            self.designer.narrow = true;
        }
        ScrollArea::vertical()
            .id_salt("cavity_table")
            .show(ui, |ui| {
                for (pin, p) in c.pins.iter().enumerate() {
                    let e = Endpoint::Pin {
                        connector: choice,
                        pin,
                    };
                    let ends = m
                        .report
                        .neighbors
                        .get(&e)
                        .into_iter()
                        .flatten()
                        .map(|n| m.report.names[n].as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    if ui
                        .selectable_label(
                            self.connected.contains(&e),
                            format!(
                                "{}     {}    {}",
                                m.report.names[&e],
                                p.label.as_deref().unwrap_or("—"),
                                ends
                            ),
                        )
                        .clicked()
                    {
                        self.pick(e);
                        self.designer.rail = Rail::Inspect;
                    }
                }
            });
    }
    pub(super) fn face(
        &mut self,
        ui: &mut Ui,
        m: &Model,
        connector: usize,
        def: &ConnectorDef,
        face: ViewFace,
        height: f32,
    ) {
        let c = &m.editable.harness().connectors[connector];
        let item = m.part(connector);
        let (rect, resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        let mut opts = faces::RenderOptions {
            gender: item.gender(),
            face,
            ..Default::default()
        };
        for (pin, p) in c.pins.iter().enumerate() {
            if let Some(idx) = item.cavity(&p.id)
                && self.connected.contains(&Endpoint::Pin { connector, pin })
            {
                opts.highlighted_pins
                    .push((idx, ui.visuals().selection.bg_fill));
            }
        }
        let profile = m.suggested[connector]
            .is_none()
            .then(|| def.profile(&item.profile));
        let hits = faces::draw_connector(ui, rect, def, profile, &opts);
        if let Some(pt) = resp.hover_pos()
            && let Some(hit) = hits
                .iter()
                .filter(|h| h.center.distance(pt) <= h.hit_radius)
                .min_by(|a, b| a.center.distance(pt).total_cmp(&b.center.distance(pt)))
            && let Some(pin) = c
                .pins
                .iter()
                .position(|p| item.cavity(&p.id) == Some(hit.pin))
        {
            let e = Endpoint::Pin { connector, pin };
            if resp.clicked() {
                self.pick(e);
            }
            resp.on_hover_text(canvas::endpoint_name(m.editable.harness(), e));
        }
    }
}
