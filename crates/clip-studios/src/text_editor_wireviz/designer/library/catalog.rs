//! A row previews the actual mating face. Click to configure or drag the
//! pictured end, with its default signal profile, straight to the workspace.
use super::*;
use clip_harness::model::{ALL_FAMILIES, Family};
use std::sync::LazyLock;

struct Entry {
    def: &'static ConnectorDef,
    terms: String,
}

static INDEX: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    connectors()
        .iter()
        .map(|def| {
            let mut fields = vec![
                def.id,
                def.name,
                def.short_name,
                def.keywords,
                def.family.label(),
            ];
            for g in [Gender::Plug, Gender::Receptacle] {
                if let Some(p) = product(def.id, g) {
                    fields.extend([p.make, p.housing, p.mate, p.contact]);
                }
            }
            for p in def.profiles {
                fields.extend([p.id, p.name]);
                fields.extend(p.signals.iter().map(|s| s.name));
            }
            Entry {
                def,
                terms: fields.join(" ").to_lowercase(),
            }
        })
        .collect()
});

#[derive(Default)]
pub(super) struct Catalog {
    query: String,
    family: Option<Family>,
}

impl Catalog {
    fn matches(&self) -> Vec<&'static ConnectorDef> {
        let q = self.query.to_lowercase();
        INDEX
            .iter()
            .filter(|e| self.family.is_none_or(|f| f == e.def.family))
            .filter(|e| q.split_whitespace().all(|k| e.terms.contains(k)))
            .map(|e| e.def)
            .collect()
    }

    pub(super) fn browse(&mut self, ui: &mut Ui, drag: bool) -> Option<(Item, bool)> {
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("Part number, signal or name")
                    .desired_width((ui.available_width() - 50.).max(40.)),
            );
            if ui
                .add_enabled(
                    self.family.is_some() || !self.query.is_empty(),
                    ButtonRole::Secondary.for_ui(ui, "Clear"),
                )
                .clicked()
            {
                *self = Self::default();
            }
        });
        let mut parts = vec![];
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("part_family")
                .selected_text(self.family.map_or("All families", Family::label))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.family, None, "All families");
                    for &f in ALL_FAMILIES {
                        ui.selectable_value(&mut self.family, Some(f), f.label());
                    }
                });
            parts = self.matches();
            ui.small(format!("{} results", parts.len()));
        });
        if parts.is_empty() {
            ui.weak("No matching parts. Clear the filters to see the entire library.");
            return None;
        }
        if drag {
            ui.weak("Click to configure or drag to place.");
        }
        ScrollArea::vertical()
            .id_salt(("connector_list", self.family, &self.query))
            .auto_shrink([false, false])
            .show_rows(ui, 54., parts.len(), |ui, rows| {
                for i in rows {
                    let def = parts[i];
                    let r = row(ui, def, drag);
                    let dragging = drag && r.drag_started_by(egui::PointerButton::Primary);
                    if r.clicked() || dragging {
                        let item = Item::physical(def, def.canonical_gender, def.profiles[0].id);
                        return Some((item, dragging));
                    }
                }
                None
            })
            .inner
    }
}

fn row(ui: &mut Ui, def: &ConnectorDef, drag: bool) -> egui::Response {
    let sense = if drag {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let (area, r) = ui.allocate_exact_size(vec2(ui.available_width(), 54.), sense);
    if ui.is_rect_visible(area) {
        if r.hovered() || r.has_focus() || r.dragged() {
            ui.painter()
                .rect_filled(area, 4., ui.style().interact(&r).bg_fill);
        }
        let side = def.canonical_gender;
        let width = area.width().min(75.);
        let art = Rect::from_min_size(area.min, vec2(width, area.height())).shrink(3.);
        faces::thumbnail(ui, art, def, side);
        let mut text = area;
        text.min.x += width + 4.;
        let mut ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(text.shrink2(vec2(0., 5.)))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        ui.add(
            egui::Label::new(RichText::new(def.name).strong())
                .truncate()
                .selectable(false),
        );
        let caption = format!(
            "{} contacts · {}",
            contacts(def),
            def.gender_labels.label(side)
        );
        ui.add(
            egui::Label::new(RichText::new(caption).small().weak())
                .truncate()
                .selectable(false),
        );
    }
    let cursor = if drag {
        egui::CursorIcon::Grab
    } else {
        egui::CursorIcon::PointingHand
    };
    r.on_hover_cursor(cursor).on_hover_text(format!(
        "{}\n{}\nDefault profile · {}",
        def.name, def.description, def.profiles[0].name
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filter_terms_can_cross_housing_end_product_and_signal_fields() {
        let mut c = Catalog {
            query: "xlR NC3FXX".into(),
            family: None,
        };
        assert!(c.matches().iter().any(|d| d.id == "xlr_3"));
        c.family = Some(Family::MemoryCards);
        assert!(c.matches().is_empty());
        c.family = None;
        let xlr = clip_harness::catalog::find_connector("xlr_3").unwrap();
        c.query = format!(
            "xlr {} {}",
            xlr.profiles[0].signals[1].name, xlr.profiles[0].id
        );
        assert!(c.matches().iter().any(|d| d.id == "xlr_3"));
    }
}
