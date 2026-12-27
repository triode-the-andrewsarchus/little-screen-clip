use super::*;
use clip_harness::model::ConnectorDef;

fn table(ui: &mut Ui, t: &Table, focus: &HashSet<Endpoint>, query: &str) -> Option<Endpoint> {
    let mut picked = None;
    let filter = query.trim().to_lowercase();
    let rows = t
        .rows
        .iter()
        .filter(|r| {
            filter.is_empty()
                || r.cells
                    .iter()
                    .any(|cell| cell.to_lowercase().contains(&filter))
        })
        .collect::<Vec<_>>();
    let widths = t
        .columns
        .iter()
        .map(|c| match *c {
            "Qty" | "AWG" | "Pieces" => 60.,
            "Finding" | "Marking" => 470.,
            "Terminations" | "Notes" => 246.,
            "Signal" | "Part no." | "Manufacturer" | "Description" | "Used at" => 148.,
            _ => 106.,
        })
        .collect::<Vec<_>>();
    let height = ui.spacing().interact_size.y.max(26.);
    ScrollArea::both()
        .id_salt(t.columns)
        .auto_shrink([false, false])
        .show_rows(ui, height, rows.len() + 1, |ui, range| {
            for index in range {
                ui.horizontal(|ui| {
                    let row = index.checked_sub(1).map(|j| rows[j]);
                    for (i, &width) in widths.iter().enumerate() {
                        let size = vec2(width, height);
                        let Some(row) = row else {
                            ui.add_sized(
                                size,
                                egui::Label::new(RichText::new(t.columns[i]).strong()),
                            );
                            continue;
                        };
                        let cell = &row.cells[i];
                        let value = match cell.as_str() {
                            "Error" | "Fail" => {
                                RichText::new(cell).color(ui.visuals().error_fg_color)
                            }
                            "" => RichText::new("—").weak(),
                            _ => RichText::new(cell),
                        };
                        let button =
                            egui::Button::selectable(focus.contains(&row.target), value).truncate();
                        if ui.add_sized(size, button).on_hover_text(cell).clicked() {
                            picked = Some(row.target);
                        }
                    }
                });
            }
        });
    picked
}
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
        self.filter(ui, &m.report.wiring);
        if let Some(e) = table(ui, &m.report.wiring, &self.connected, &self.designer.filter) {
            self.pick(e);
            self.designer.rail = Rail::Inspect;
        }
    }
    fn filter(&mut self, ui: &mut Ui, t: &Table) {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.designer.filter)
                    .desired_width(150.)
                    .hint_text("Filter rows"),
            );
            if ui.button("Clear").clicked() {
                self.designer.filter.clear();
            }
            if ui
                .button("Copy CSV")
                .on_hover_text("Copy the entire table")
                .clicked()
            {
                ui.ctx().copy_text(t.csv());
            }
            ui.weak(format!("{} rows", t.rows.len()));
        });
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
        self.filter(ui, t);
        if let Some(e) = table(ui, t, &self.connected, &self.designer.filter) {
            self.pick(e);
            self.designer.tab = Tab::Design;
            self.designer.rail = Rail::Build;
        }
    }
    fn probes(&mut self, ui: &mut Ui, m: &Model) {
        let r = &m.report;
        if r.probes.is_empty() {
            ui.label("Connect pins to build a test plan.");
            return;
        }
        if r.stale {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Connections or parts changed. Recording starts a new test run.",
            );
        }
        let i = self.designer.probe.min(r.probes.len() - 1);
        let row = &r.test.rows[i];
        let (a, z) = r.probes[i];
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!(
                "{} / {}   {}    {}  ↔  {}",
                i + 1,
                r.probes.len(),
                row.cells[0],
                row.cells[1],
                row.cells[2]
            ));
            ui.label(&row.cells[3]);
            if ui.button("Previous").clicked() {
                self.designer.probe = i.saturating_sub(1);
            }
            if ui.button("Next").clicked() {
                self.designer.probe = (i + 1) % r.probes.len();
            }
            for status in ["Pass", "Fail", "Pending"] {
                if ui.button(status).clicked() {
                    self.save_build(|b| {
                        if b.revision != r.revision {
                            b.results.clear();
                            b.revision = r.revision.clone();
                        }
                        b.results.insert(i.to_string(), status.into());
                    });
                    self.designer.probe = (i + 1) % r.probes.len();
                }
            }
            if ui.button("Copy report").clicked() {
                ui.ctx().copy_text(r.test.csv());
            }
        });
        ui.small("Manual record · check continuity or isolation with the assembly disconnected and unpowered.");
        ui.columns(2, |cols| {
            for (ui, e) in cols.iter_mut().zip([a, z]) {
                let Endpoint::Pin { connector, pin } = e else {
                    continue;
                };
                let c = &m.editable.harness().connectors[connector];
                let d = &m.build.items[&c.name];
                ui.strong(format!(
                    "{}   {}",
                    r.names[&e],
                    c.pins[pin].label.as_deref().unwrap_or_default()
                ));
                if let Some(def) = d.definition() {
                    let (rect, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 175.), Sense::hover());
                    faces::draw_connector(
                        ui,
                        rect,
                        def,
                        def.profile(&d.profile),
                        &faces::RenderOptions {
                            gender: d.gender(),
                            selected_pin: d.cavity(&c.pins[pin].id),
                            dim_unhighlighted: true,
                            ..Default::default()
                        },
                    );
                }
            }
        });
        let mut selection = None;
        ScrollArea::vertical().id_salt("probe_list").show_rows(
            ui,
            25.,
            r.test.rows.len(),
            |ui, range| {
                for j in range {
                    let cells = &r.test.rows[j].cells;
                    if ui
                        .selectable_label(i == j, format!("{}    {}", j + 1, cells.join("     ")))
                        .clicked()
                    {
                        selection = Some(j);
                    }
                }
            },
        );
        if let Some(j) = selection {
            self.designer.probe = j;
            self.pick(r.probes[j].0);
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
