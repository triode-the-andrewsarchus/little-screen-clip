//! A single sample can contain both the UBI controller and volume. Attribute
//! names alone (especially eraseblock_size) cannot identify their owner.
mod mtd;
mod ubi;

pub(in crate::system) use mtd::{mtd_inspector, partition_strip};
pub(in crate::system) use ubi::ubi_inspector;

use super::{Document, Fact, Layout, Storage, number, volume};
use crate::system::{
    model::Value,
    overview::{Focus, visual},
    strip::{draw_fields, line},
};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Color32, Rect, Sense, Ui, vec2};
use little_clip_core::file_inventory::format_size;
use std::path::Path;

#[derive(Clone, Copy)]
struct Fields<'a> {
    doc: &'a Document,
    root: &'a Path,
    id: &'a str,
}

impl<'a> Fields<'a> {
    fn selected(doc: &'a Document) -> Option<Self> {
        if doc.generation == 0 {
            return None;
        }
        let root = &doc
            .relations
            .iter()
            .find(|r| r.label == "Flash metadata object")?
            .target;
        let id = root.file_name()?.to_str()?;
        Some(Self { doc, root, id })
    }

    fn fact(self, name: &str) -> Option<&'a Fact> {
        self.doc
            .observed_attribute(self.root, name)
            .filter(|f| f.observed_generation == Some(self.doc.generation))
    }

    fn count(self, name: &str) -> Option<u64> {
        self.fact(name)?.unsigned_value()
    }

    fn value(self, name: &str) -> Option<&'a str> {
        self.fact(name)?.value.as_deref().filter(|s| !s.is_empty())
    }

    fn rows(self, labels: &[(&str, &'static str)]) -> Vec<(&'static str, &'a str, &'a str)> {
        labels
            .iter()
            .filter_map(|&(name, caption)| {
                let fact = self.fact(name)?;
                Some((caption, fact.value.as_deref()?, fact.label.as_str()))
            })
            .collect()
    }

    /// Surface explicit flags and nonzero error counts ahead of routine geometry
    /// on narrow rows. Corrected bits and erase counts are not failure signals.
    fn cells(
        self,
        labels: &[(&str, &'static str)],
        c: WorkbenchColors,
    ) -> Vec<(&'static str, String, Color32)> {
        let mut alerts = Vec::new();
        let mut values = Vec::new();
        for &(attr, caption) in labels {
            let Some(fact) = self.fact(attr) else {
                continue;
            };
            let alert = match attr {
                "ecc_failures" | "bad_blocks" | "bad_peb_count" => {
                    fact.unsigned_value().is_some_and(|n| n > 0)
                }
                _ => fact.semantic == Some(Value::Boolean(true)),
            };
            let value = fact.display_value().to_owned();
            if alert {
                alerts.push((caption, value, c.warning));
            } else {
                values.push((caption, value, c.text_primary));
            }
        }
        alerts.extend(values);
        alerts
    }

    fn title(self) -> String {
        [Some(self.id), self.value("name"), self.value("type")]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

/// A size equation for a single logical allocation or major erase unit. It
/// never infers flash extents or divides logical by physical block counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Geometry {
    count: u64,
    size: u64,
    bytes: u64,
}

impl Geometry {
    fn new(count: u64, size: u64) -> Option<Self> {
        let bytes = count.checked_mul(size)?;
        (size > 0).then_some(Self { count, size, bytes })
    }

    fn equation(self) -> String {
        format!(
            "{} × {}  ·  {}",
            self.count,
            format_size(self.size),
            format_size(self.bytes)
        )
    }

    /// Bound painting by display width, even for a very large flash device.
    /// The last group may be smaller, so size each segment by its true count.
    fn tiles(self, ui: &mut Ui, rect: Rect, c: WorkbenchColors) -> u64 {
        if self.count == 0 || !rect.is_positive() {
            return 0;
        }
        let limit = ((rect.width() / 18.0) as u64).clamp(1, 32);
        let group = self.count.div_ceil(limit);
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let mut left = rect.left();
        let mut start = 0;
        while start < self.count {
            let end = start.saturating_add(group).min(self.count);
            let right = rect.left() + rect.width() * (end as f64 / self.count as f64) as f32;
            let tile = Rect::from_x_y_ranges(left..=right, rect.y_range()).shrink2(vec2(1.0, 0.0));
            if tile.is_positive() {
                painter.rect_filled(tile, 2.0, c.panel.lerp_to_gamma(c.accent, 0.18));
                painter.hline(tile.x_range(), tile.top() + 1.0, (2.0, c.accent));
                if tile.width() >= 80.0 && rect.height() >= 22.0 {
                    line(
                        ui,
                        tile.shrink2(vec2(6., 0.)),
                        &format_size((end - start) * self.size),
                        12.,
                        c.text_primary,
                    );
                }
            }
            left = right;
            start = end;
        }
        group
    }

    fn diagram(self, ui: &mut Ui, c: WorkbenchColors, caption: &str) {
        ui.horizontal_wrapped(|ui| {
            ui.strong(caption);
            ui.label(self.equation());
        });
        if self.count == 0 {
            return;
        }
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 25.), Sense::hover());
        let group = self.tiles(ui, rect, c);
        if group > 1 {
            ui.weak(format!("Grouped in sets of up to {group}."));
        }
    }
}

pub(in crate::system) fn headline(doc: &Document) -> Option<String> {
    let fields = Fields::selected(doc)?;
    if let Some(storage) = &doc.storage {
        return fields.mtd_headline(storage);
    }
    fields.ubi_headline()
}

pub(in crate::system) fn strip(
    ui: &mut Ui,
    rect: Rect,
    doc: &Document,
    c: WorkbenchColors,
) -> bool {
    let Some(fields) = Fields::selected(doc) else {
        return false;
    };
    if let Some(storage) = &doc.storage {
        return fields.mtd_strip(ui, rect, storage, c);
    }
    fields.ubi_strip(ui, rect, c)
}
