use super::{Layout, Storage, bytes};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Align2, FontId, Rect, Sense, Ui, pos2, vec2};

impl Storage {
    pub(in crate::system) fn has_layout(&self) -> bool {
        !self.partitions.is_empty()
            || self.backing.is_some()
            || !self.dependencies.is_empty()
            || !self.holders.is_empty()
    }
}

fn paint_layers(ui: &mut Ui, rect: Rect, storage: &Storage, colors: WorkbenchColors) {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let mut layers = Vec::new();
    let names = |paths: &[std::path::PathBuf]| {
        paths
            .iter()
            .map(|p| p.file_name().unwrap_or_default().to_string_lossy())
            .collect::<Vec<_>>()
            .join(", ")
    };
    if let Some(file) = &storage.backing {
        layers.push((
            "Backing file",
            file.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        ));
    }
    if !storage.dependencies.is_empty() {
        layers.push(("Backing devices", names(&storage.dependencies)));
    }
    layers.push(("Selected", storage.name.clone()));
    if !storage.holders.is_empty() {
        layers.push(("Holders", names(&storage.holders)));
    }
    let width = rect.width() / layers.len() as f32;
    for (index, (label, value)) in layers.iter().enumerate() {
        let x = rect.left() + index as f32 * width;
        let layer =
            Rect::from_min_size(pos2(x + 9.0, rect.top()), vec2(width - 18.0, rect.height()));
        if index > 0 {
            painter.text(
                pos2(x, rect.center().y),
                Align2::CENTER_CENTER,
                "→",
                FontId::proportional(15.0),
                colors.text_secondary,
            );
        }
        let (key, data) = layer.split_top_bottom_at_fraction(0.4);
        super::super::strip::line(ui, key, label, 11.0, colors.text_secondary);
        super::super::strip::line(ui, data, value, 13.0, colors.text_primary);
    }
}

pub fn paint(
    ui: &mut Ui,
    rect: Rect,
    storage: &Storage,
    palette: &little_clip_core::palette::AppPalette,
) {
    let colors = WorkbenchColors::from_palette(palette);
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));

    painter.rect_filled(rect, 3.0, colors.panel);
    if storage.partitions.is_empty() && storage.has_layout() {
        paint_layers(ui, rect, storage, colors);
        return;
    }
    let Some(capacity) = storage.disk_capacity.filter(|value| *value != 0) else {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Layout unavailable",
            FontId::proportional(12.0),
            colors.text_secondary,
        );
        return;
    };
    if storage.partitions.is_empty() {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "No partition ranges observed",
            FontId::proportional(12.0),
            colors.text_secondary,
        );
    }
    for (index, partition) in storage.partitions.iter().enumerate() {
        let left =
            rect.left() + (partition.start as f64 / capacity as f64 * rect.width() as f64) as f32;
        let right = rect.left()
            + ((partition.start.saturating_add(partition.bytes)) as f64 / capacity as f64
                * rect.width() as f64) as f32;
        let bar = Rect::from_min_max(
            pos2(left, rect.top()),
            pos2(right.max(left + 0.5).min(rect.right()), rect.bottom()),
        );
        if !bar.is_positive() || partition.bytes == 0 {
            continue;
        }
        let color = if partition.selected {
            colors.accent
        } else if index % 2 == 0 {
            colors.link.gamma_multiply(0.70)
        } else {
            colors.text_secondary.gamma_multiply(0.65)
        };
        let fill = if storage.retained {
            color.gamma_multiply(0.5)
        } else {
            color
        };
        painter.rect_filled(bar, 1.0, fill);
        if bar.width() > 70.0 {
            let label_color = clip_ui::ui_ext::contrast_text_c32_on(
                fill,
                colors.panel,
                Some(colors.text_primary),
                palette,
            );
            painter.with_clip_rect(bar.intersect(rect)).text(
                bar.center(),
                Align2::CENTER_CENTER,
                if bar.width() > 165.0 {
                    format!("{} · {}", partition.name, bytes(partition.bytes))
                } else {
                    partition.name.clone()
                },
                FontId::proportional(11.0),
                label_color,
            );
        }
        if !clip_ui::ui_ext::popup_open(ui.ctx()) {
            ui.interact(
                bar,
                ui.scope_id().with(("partition-preview", &partition.path)),
                Sense::hover(),
            )
            .on_hover_text(partition_hover(partition, storage));
        }
    }
    if !clip_ui::ui_ext::popup_open(ui.ctx()) {
        ui.interact(rect, ui.scope_id().with(("partition-layout", &storage.disk)), Sense::hover())
            .on_hover_text(format!("{}\nCapacity: {}\nCoverage: {}\nGray areas are outside observed partition ranges, not a free-space measurement.", storage.disk.display(), bytes(capacity), storage.coverage));
    }
}
fn partition_hover(partition: &super::Partition, storage: &Storage) -> String {
    let geometry = format!(
        "{}\n{}\nStart: {} · Size: {}",
        partition.name,
        partition.path.display(),
        bytes(partition.start),
        bytes(partition.bytes)
    );
    if storage.layout == Layout::Flash {
        return format!(
            "{geometry}\nObserved raw-flash extent, not filesystem usage or per-block health.{}",
            if storage.retained {
                " Last observation."
            } else {
                ""
            }
        );
    }
    format!(
        "{geometry}\nFilesystem metadata: {} · label {} · UUID {}\nMounts: {}\n{}",
        partition.filesystem.as_deref().unwrap_or("unavailable"),
        partition.label.as_deref().unwrap_or("unavailable"),
        partition.uuid.as_deref().unwrap_or("unavailable"),
        partition
            .mounts
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join(", "),
        if storage.retained {
            "Last observed layout"
        } else {
            "Observed sysfs extent; not filesystem usage"
        }
    )
}
pub fn inspector(ui: &mut Ui, storage: &Storage, palette: &little_clip_core::palette::AppPalette) {
    ui.heading(if storage.layout == Layout::Flash {
        "Flash partition layout"
    } else {
        "Storage topology"
    });
    ui.label(storage.summary());
    if storage.retained {
        ui.colored_label(
            WorkbenchColors::from_palette(palette).warning,
            "Last observed layout",
        );
    }
    if storage.has_layout() {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
        paint(ui, rect, storage, palette);
    }
    ui.label(format!(
        "Partition inventory: {} · disk {}",
        storage.coverage,
        storage.disk.display()
    ));
    if !storage.partitions.is_empty() {
        ui.small("Ranges show disk offsets. Gaps are outside observed extents and do not measure free space.");
        for p in &storage.partitions {
            ui.horizontal_wrapped(|ui| {
                if p.selected {
                    ui.strong(format!("{} · selected", p.name));
                } else {
                    ui.strong(&p.name);
                }
                ui.monospace(bytes(p.bytes));
                ui.weak(format!("at {}", bytes(p.start)));
                if let Some(fs) = &p.filesystem {
                    ui.label(fs);
                }
                if let Some(label) = &p.label {
                    ui.label(label);
                }
                for path in &p.mounts {
                    ui.monospace(path.display().to_string());
                }
            })
            .response
            .on_hover_text(partition_hover(p, storage));
        }
    }
    for (label, targets) in [
        ("Backing block devices", &storage.dependencies),
        ("Holders", &storage.holders),
    ] {
        if !targets.is_empty() {
            ui.label(format!(
                "{label}: {}",
                targets
                    .iter()
                    .map(|path| path.file_name().unwrap_or_default().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    ui.separator();
}
