//! Compare only the selected function's matching observations. Transfer
//! rates and lane counts describe the link, never measured throughput.
use super::*;

pub(super) struct Endpoint<'a> {
    doc: &'a Document,
    address: &'a Fact,
}

struct Link {
    label: &'static str,
    query: &'static str,
    description: String,
    fraction: f64,
    lanes: Option<u64>,
}

fn rate(fact: &Fact) -> Option<f64> {
    let mut words = fact.value.as_ref()?.split_ascii_whitespace();
    let n: f64 = words.next()?.parse().ok()?;
    (n.is_finite()
        && n > 0.0
        && words.next()? == "GT/s"
        && matches!(words.next(), None | Some("PCIe"))
        && words.next().is_none())
    .then_some(n)
}

impl Link {
    fn paint(&self, ui: &Ui, rail: Rect, c: WorkbenchColors) {
        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(rail));
        if let Some(n) = self
            .lanes
            .filter(|n| *n <= 32 && rail.width() > *n as f32 * 3.0)
        {
            let width = rail.width() / n as f32;
            for i in 0..n {
                let x = rail.left() + width * i as f32;
                let slot = Rect::from_min_size(
                    egui::pos2(x, rail.top()),
                    vec2(width - 2.0, rail.height()),
                );
                let color = if (i as f64) < self.fraction * n as f64 {
                    c.accent
                } else {
                    c.recessed
                };
                painter.rect_filled(slot, 1.5, color);
            }
        } else {
            super::super::proportion(&painter, rail, self.fraction, c);
        }
    }
}

impl<'a> Endpoint<'a> {
    pub(super) fn new(doc: &'a Document) -> Option<Self> {
        let address = doc.observed_fact("PCI address")?;
        (address.source == doc.shared_object().unwrap_or(&doc.path))
            .then_some(Self { doc, address })
    }

    fn driver(&self) -> Option<&'a Path> {
        self.doc
            .relations
            .iter()
            .find(|r| r.label == "driver" && r.system)
            .map(|r| r.target.as_path())
    }

    fn identity(&self, key: &str) -> Option<&'a str> {
        self.doc
            .facts
            .iter()
            .find(|f| {
                f.source == self.address.source
                    && f.label == key
                    && !f.retained
                    && f.outcome == Outcome::Observed
            })
            .map(Fact::display_value)
    }

    fn local(&self, label: &str) -> Option<&'a Fact> {
        self.doc
            .observed_fact(label)
            .filter(|f| f.source.parent() == Some(&self.address.source))
    }

    fn pair(&self, current: &str, maximum: &str) -> Option<(&Fact, &Fact)> {
        let pair = self.doc.comparison_pair(current, maximum)?;
        (pair.0.source.parent() == Some(&self.address.source)).then_some(pair)
    }

    fn lanes(&self) -> Option<Link> {
        let (current, limit) = self.pair("Negotiated link width", "Maximum link width")?;
        let (width, max) = (current.unsigned_value()?, limit.unsigned_value()?);
        (width > 0 && width <= max).then(|| Link {
            label: "PCIe lanes",
            query: "link width",
            description: format!("×{width} / ×{max}"),
            fraction: width as f64 / max as f64,
            lanes: Some(max),
        })
    }

    fn speed(&self) -> Option<Link> {
        let (current, limit) = self.pair("Negotiated link speed", "Maximum link speed")?;
        let (speed, max) = (rate(current)?, rate(limit)?);
        (speed <= max).then(|| Link {
            label: "Signaling rate",
            query: "link speed",
            description: format!("{speed} / {max} GT/s"),
            fraction: speed / max,
            lanes: None,
        })
    }

    pub(super) fn headline(&self) -> String {
        let mut text = self.address.display_value().to_owned();
        if let Some(model) = self
            .identity("Model (device database)")
            .or_else(|| self.identity("Vendor (device database)"))
        {
            text.push_str(&format!(" · {model}"));
        }
        if let Some(driver) = self.driver() {
            text.push_str(&format!(" · {}", leaf(driver)));
        }
        text
    }

    pub(super) fn strip(&self, ui: &mut Ui, rect: Rect, c: WorkbenchColors) {
        let links: Vec<_> = [self.lanes(), self.speed()].into_iter().flatten().collect();
        let mut fields = Vec::new();
        if let Some(group) = self.doc.reading("IOMMU group number") {
            fields.push(("IOMMU group", group));
        }
        for key in [
            "PCI vendor ID",
            "PCI device ID",
            "PCI class",
            "PCI revision",
        ] {
            if let Some(f) = self.local(key) {
                fields.push((key, f.display_value()));
            }
        }
        if links.is_empty() && fields.is_empty() {
            line(
                ui,
                rect,
                "No link or identity readings available",
                13.0,
                c.text_secondary,
            );
        }
        cells(
            ui,
            rect,
            c,
            links.len() + fields.len(),
            |ui, mut cell, i| {
                if let Some(link) = links.get(i) {
                    if cell.height() >= 38.0 {
                        let rail = cell
                            .split_top_bottom_at_y(cell.bottom() - 5.0)
                            .1
                            .shrink2(vec2(6.0, 1.0));
                        link.paint(ui, rail, c);
                        cell.max.y -= 5.0;
                    }
                    pair(ui, cell, c, link.label, &link.description);
                } else {
                    let (label, value) = fields[i - links.len()];
                    pair(ui, cell, c, label, value);
                }
            },
        );
    }

    pub(super) fn show(&self, ui: &mut Ui, c: WorkbenchColors, focus: &mut Focus) {
        let model = self.identity("Model (device database)");
        ui.heading(model.unwrap_or_else(|| self.address.display_value()));
        if let Some(vendor) = self.identity("Vendor (device database)") {
            ui.label(vendor);
        }
        ui.horizontal_wrapped(|ui| {
            if model.is_some() {
                ui.monospace(self.address.display_value());
            }
            if let Some(path) = self.driver() {
                ui.label("Driver");
                focus.link(ui, self.doc, path, leaf(path));
            } else {
                ui.weak("No driver observed");
            }
        });
        let address: Vec<_> = [
            ("Domain", "PCI domain"),
            ("Bus", "PCI bus"),
            ("Device", "PCI device number"),
            ("Function", "PCI function"),
        ]
        .into_iter()
        .filter_map(|(label, key)| Some((label, self.identity(key)?, key)))
        .collect();
        if !address.is_empty() {
            ui.collapsing("Address fields", |ui| {
                visual::metrics(ui, c, focus, &address)
            });
        }
        let fields: Vec<_> = [
            "PCI vendor ID",
            "PCI device ID",
            "PCI class",
            "PCI revision",
        ]
        .into_iter()
        .filter_map(|key| Some((key, self.local(key)?.display_value(), key)))
        .collect();
        visual::metrics(ui, c, focus, &fields);
        self.group(ui, c, focus);
        self.comparison(ui, c, focus);
        self.resources(ui, c, focus);
    }

    fn group(&self, ui: &mut Ui, c: WorkbenchColors, focus: &mut Focus) {
        let Some(group) = self.doc.observed_fact("IOMMU group number") else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.strong("IOMMU membership");
            focus.link(
                ui,
                self.doc,
                &group.source,
                &format!("Group {}", group.display_value()),
            );
            ui.label(membership(self.doc));
        });
        if let Some(field) = self
            .doc
            .facts
            .iter()
            .find(|f| f.label == "IOMMU membership" && f.incomplete())
        {
            ui.colored_label(
                c.warning,
                format!("Incomplete membership · {}", field.outcome),
            );
        }
        ui.weak("Group membership does not establish VM assignment.");
    }

    fn comparison(&self, ui: &mut Ui, c: WorkbenchColors, focus: &mut Focus) {
        let links = [self.lanes(), self.speed()];
        if links.iter().all(Option::is_none) {
            return;
        }
        ui.separator();
        ui.strong("PCIe link · negotiated / maximum");
        for link in links.iter().flatten() {
            ui.horizontal_wrapped(|ui| {
                if ui.link(link.label).clicked() {
                    focus.query = link.query.into();
                }
                ui.strong(&link.description);
            });
            let (rail, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 10.0), egui::Sense::hover());
            link.paint(ui, rail, c);
        }
        ui.weak("Link settings can change with power state. Traffic was not measured.");
    }

    fn resources(&self, ui: &mut Ui, c: WorkbenchColors, focus: &mut Focus) {
        let rows: Vec<_> = self
            .doc
            .facts
            .iter()
            .filter(|f| {
                f.label == "Resource/BAR metadata"
                    && f.source.parent() == Some(&self.address.source)
                    && !f.retained
                    && f.outcome == Outcome::Observed
            })
            .filter_map(|f| Some((f, f.unsigned_value()?)))
            .collect();
        let Some(peak) = rows
            .iter()
            .map(|(_, size)| *size)
            .max()
            .filter(|value| *value > 0)
        else {
            return;
        };
        ui.separator();
        ui.collapsing(format!("Resource windows · {}", rows.len()), |ui| {
            ui.weak(
                "Allocated range sizes relative to the largest shown. Device memory was not read.",
            );
            for (field, size) in rows {
                if ui.link(field.display_value()).clicked() {
                    focus.query.clone_from(&field.origin);
                }
                let (rail, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 6.0), egui::Sense::hover());
                super::super::proportion(ui.painter(), rail, size as f64 / peak as f64, c);
            }
        });
    }
}
