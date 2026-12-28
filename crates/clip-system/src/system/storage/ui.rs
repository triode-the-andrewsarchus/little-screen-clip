use super::{Layout, Partition, Storage, bytes};
use crate::system::{
    Document,
    model::Outcome,
    overview::{Focus, readouts::percentage, visual},
    strip::{line, map_panel},
};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Align2, Color32, FontId, Rect, Sense, StrokeKind, Ui, pos2, vec2};
use little_clip_core::palette::AppPalette;
use std::path::{Path, PathBuf};

impl Storage {
    pub(in crate::system) fn has_layout(&self) -> bool {
        !self.partitions.is_empty() || !self.dependencies.is_empty() || !self.holders.is_empty()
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
        line(ui, key, label, 11.0, colors.text_secondary);
        line(ui, data, value, 13.0, colors.text_primary);
    }
}

/// Only the top track encodes geometry. Equal-width captions keep small
/// partitions identifiable even when the true extent is below one pixel.
struct DiskMap<'a> {
    storage: &'a Storage,
    c: WorkbenchColors,
    keys: [Color32; 5],
}

impl<'a> DiskMap<'a> {
    fn new(storage: &'a Storage, palette: &AppPalette) -> Self {
        let h = &palette.harmonies;
        let keys = [
            &h.triadic_2,
            &h.triadic_1,
            &h.tetradic_1,
            &h.split_comp_1,
            &h.tetradic_2,
        ]
        .map(|s| clip_ui::hex_to_c32(s));
        Self {
            storage,
            c: WorkbenchColors::from_palette(palette),
            keys,
        }
    }

    fn color(&self, index: usize) -> Color32 {
        let key = if self.storage.partitions[index].selected {
            self.c.accent
        } else {
            self.keys[index % self.keys.len()]
        };
        if self.storage.retained {
            key.gamma_multiply(0.5)
        } else {
            key
        }
    }

    fn device_name(&self, ui: &mut Ui, doc: &Document, focus: &mut Focus, path: &Path) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if self.storage.retained
            || (self.storage.disk == path && !self.storage.partitions.iter().any(|p| p.selected))
        {
            ui.label(name);
        } else {
            focus.link(ui, doc, path, &name);
        }
    }

    fn header(&self, ui: &mut Ui, doc: &Document, focus: &mut Focus, geometry_shown: bool) {
        let storage = self.storage;
        let (title, label) = match storage.layout {
            Layout::Flash => ("Flash partition layout", "Flash capacity"),
            Layout::Block => ("Storage topology", "Disk capacity"),
        };
        ui.horizontal_wrapped(|ui| {
            ui.heading(title);
            self.device_name(ui, doc, focus, &storage.disk);
        });
        if storage.retained {
            ui.colored_label(self.c.warning, "Last observed layout");
        }
        ui.horizontal_wrapped(|ui| {
            // The flash panel gives the selected object's size. Keep the
            // parent's capacity alongside a partition's share of that parent.
            if !geometry_shown || storage.partitions.iter().any(|p| p.selected) {
                let capacity = storage
                    .disk_capacity
                    .map(bytes)
                    .unwrap_or_else(|| "Unavailable".into());
                ui.label(format!("{label}  {capacity}"));
            }
            if let Some(number) = doc.observed_raw("Partition number") {
                ui.strong(format!("Partition number  {number}"));
            }
            let color = if storage.coverage == Outcome::Observed {
                self.c.text_secondary
            } else {
                self.c.warning
            };
            ui.colored_label(
                color,
                format!(
                    "Partition inventory  {} · {}",
                    storage.partitions.len(),
                    storage.coverage
                ),
            );
        });
    }

    fn draw(&self, ui: &mut Ui, rect: Rect, focus: Option<usize>) -> Option<usize> {
        let painter = map_panel(ui, rect, self.c, None)?;
        let detailed = focus.is_some();
        let parts = &self.storage.partitions;
        let width = rect.width() / parts.len() as f32;
        let capacity = self.storage.disk_capacity.filter(|n| *n != 0);
        let (track, rest) = rect.split_top_bottom_at_fraction(0.19);
        let (_, captions) = rest.split_top_bottom_at_fraction(if detailed { 0.34 } else { 0.28 });
        if capacity.is_some() {
            painter.rect_filled(track, 1.0, self.c.recessed);
        } else {
            line(
                ui,
                Rect::from_min_max(rect.min, pos2(rect.right(), captions.top())),
                if self.storage.layout == Layout::Flash {
                    "Flash scale unavailable"
                } else {
                    "Disk scale unavailable"
                },
                12.0,
                self.c.text_secondary,
            );
        }
        let mut clicked = None;
        for (index, p) in parts.iter().enumerate() {
            let key = self.color(index);
            let x = rect.left() + index as f32 * width;
            let cell = Rect::from_x_y_ranges(x..=x + width, captions.y_range())
                .shrink2(vec2((width * 0.06).min(2.0), 0.0))
                .intersect(rect);
            if let Some(total) = capacity {
                let at = |offset| {
                    track.left() + (f64::from(track.width()) * offset as f64 / total as f64) as f32
                };
                let range = Rect::from_x_y_ranges(
                    at(p.start)..=at(p.start.saturating_add(p.bytes)),
                    track.y_range(),
                )
                .intersect(track);
                if range.is_positive() {
                    painter.rect_filled(range, 0.0, key);
                }
                let source = range.center_bottom();
                painter.line_segment(
                    [source, cell.center_top()],
                    (if detailed { 1.5 } else { 1.0 }, key),
                );
            }
            let active = focus == Some(index);
            painter.rect_filled(
                cell,
                3.0,
                self.c
                    .panel
                    .lerp_to_gamma(key, if active { 0.19 } else { 0.09 }),
            );
            painter.hline(cell.x_range(), cell.top() + 1.0, (2.0, key));
            let bounds = cell.shrink2(vec2(5.0, 1.0));
            self.caption(ui, bounds, index, detailed);
            if self.interact(ui, cell, p, detailed, active) {
                clicked = Some(index);
            }
        }
        clicked
    }

    fn caption(&self, ui: &mut Ui, cell: Rect, index: usize, detailed: bool) {
        if !cell.is_positive() {
            return;
        }
        let p = &self.storage.partitions[index];
        let disk = self
            .storage
            .disk
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");
        let suffix = p
            .name
            .strip_prefix(disk)
            .filter(|s| !s.is_empty())
            .unwrap_or(&p.name);
        let name = if cell.width() < 84.0 { suffix } else { &p.name };
        if detailed {
            let (top, bottom) = cell.split_top_bottom_at_fraction(0.54);
            line(ui, top, name, 15.0, self.c.text_primary);
            line(ui, bottom, &bytes(p.bytes), 13.0, self.c.text_secondary);
        } else {
            let title = if cell.width() >= 129.0 {
                format!("{name}  ·  {}", bytes(p.bytes))
            } else if cell.width() >= 85.0 {
                format!("{suffix}  ·  {}", bytes(p.bytes))
            } else {
                name.to_owned()
            };
            line(ui, cell, &title, 12.5, self.c.text_primary);
        }
    }

    fn interact(
        &self,
        ui: &mut Ui,
        cell: Rect,
        p: &Partition,
        detailed: bool,
        active: bool,
    ) -> bool {
        let id = ui
            .scope_id()
            .with(("partition", &self.storage.name, &p.path));
        let response = ui.interact(
            cell,
            id,
            if detailed {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let response = if detailed {
            response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Button,
                    ui.is_enabled(),
                    format!("Show {} · {}", p.name, bytes(p.bytes)),
                )
            });
            response.on_hover_cursor(egui::CursorIcon::PointingHand)
        } else {
            response
        };
        if active || p.selected || response.hovered() || response.has_focus() {
            let color = if p.selected {
                self.c.accent
            } else {
                self.c.text_primary
            };
            ui.painter()
                .with_clip_rect(cell.intersect(ui.clip_rect()))
                .rect_stroke(cell, 3.0, (1.6, color), StrokeKind::Inside);
        }
        let clicked = response.clicked();
        if !clip_ui::ui_ext::popup_open(ui.ctx()) {
            response.on_hover_ui(|ui| {
                ui.strong(&p.name);
                ui.monospace(p.path.to_string_lossy());
                ui.label(format!("Start {} bytes · Size {} bytes", p.start, p.bytes,));
                if let Some(fs) = &p.filesystem {
                    ui.label(fs);
                }
                for path in &p.mounts {
                    ui.monospace(path.to_string_lossy());
                }
                ui.weak(if self.storage.layout == Layout::Flash {
                    "Raw flash extent"
                } else {
                    "Block device extent"
                });
                if self.storage.retained {
                    ui.colored_label(self.c.warning, "Last observation");
                }
            });
        }
        clicked
    }
}

pub fn paint(ui: &mut Ui, rect: Rect, storage: &Storage, palette: &AppPalette) {
    if !storage.partitions.is_empty() {
        DiskMap::new(storage, palette).draw(ui, rect, None);
        return;
    }
    let c = WorkbenchColors::from_palette(palette);
    let message = (!storage.has_layout()).then_some("No partition ranges observed");
    if map_panel(ui, rect, c, message).is_some() {
        paint_layers(ui, rect, storage, c);
    }
}

/// Keep adjacent starts distinct even when the intervening extent is tiny.
fn partition_offset(start: u64) -> String {
    if start != 0 && start.is_multiple_of(1 << 20) {
        format!("{} MiB", start >> 20)
    } else if start != 0 && start.is_multiple_of(1 << 10) {
        format!("{} KiB", start >> 10)
    } else {
        format!("{start} B")
    }
}

fn partition_map(ui: &mut Ui, map: &DiskMap<'_>, doc: &Document, focus: &mut Focus) {
    let parts = &map.storage.partitions;
    let id = ui.make_persistent_id(("view-partition", &map.storage.disk, &map.storage.name));
    let selected = ui.data(|store| store.get_temp::<PathBuf>(id));
    let mut index = parts
        .iter()
        .position(|p| Some(&p.path) == selected.as_ref())
        .or_else(|| parts.iter().position(|p| p.selected))
        .or_else(|| parts.iter().position(|p| !p.mounts.is_empty()))
        .unwrap_or(0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 95.0), Sense::hover());
    if let Some(next) = map.draw(ui, rect, Some(index)) {
        ui.data_mut(|store| store.insert_temp(id, parts[next].path.clone()));
        ui.ctx().request_repaint();
        index = next;
    }
    let (medium, share_label) = match map.storage.layout {
        Layout::Flash => ("flash", "Share of flash"),
        Layout::Block => ("disk", "Share of disk"),
    };
    let capacity = map.storage.disk_capacity.filter(|&n| n > 0);
    if capacity.is_some() {
        ui.weak(format!("The top bar shows {medium} offsets to scale. Gaps indicate unobserved ranges. Choose a label for details."));
    }
    let p = &parts[index];
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        let (key, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
        ui.painter().rect_filled(key, 2.0, map.color(index));
        ui.strong(&p.name);
        if p.selected {
            ui.label("Selected partition");
        } else if !map.storage.retained {
            focus.link(ui, doc, &p.path, "Open partition");
        }
        if let Some(fs) = &p.filesystem {
            ui.label(fs);
        }
        if let Some(label) = &p.label {
            ui.label(label);
        }
    });
    let start = partition_offset(p.start);
    let size = bytes(p.bytes);
    let share = capacity.map(|n| percentage(p.bytes as f64 / n as f64));
    let mut metrics = vec![
        ("Start offset", start.as_str(), ""),
        ("Size", size.as_str(), ""),
    ];
    if let Some(share) = &share {
        metrics.push((share_label, share.as_str(), ""));
    }
    visual::metrics(ui, map.c, focus, &metrics);
    if let Some(uuid) = &p.uuid {
        ui.horizontal_wrapped(|ui| {
            ui.weak("Filesystem UUID");
            ui.monospace(uuid);
        });
    }
    for (i, mounted) in parts
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.mounts.is_empty())
    {
        ui.horizontal_wrapped(|ui| {
            if i != index {
                let (key, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                ui.painter().rect_filled(key, 2.0, map.color(i));
                ui.label(&mounted.name);
            }
            ui.weak("Mounted at");
            for path in &mounted.mounts {
                ui.monospace(path.to_string_lossy());
            }
        });
    }
}

pub fn inspector(
    ui: &mut Ui,
    storage: &Storage,
    palette: &AppPalette,
    doc: &Document,
    focus: &mut Focus,
) {
    let map = DiskMap::new(storage, palette);
    let c = map.c;
    let flash = storage.layout == Layout::Flash;
    let geometry = flash && crate::system::flash::ui::mtd_inspector(ui, doc, storage, c, focus);
    visual::panel(ui, c, |ui| {
        map.header(ui, doc, focus, geometry);
        let loop_view = super::loops::view::device(ui, doc, storage, c, focus);
        if !storage.partitions.is_empty() {
            partition_map(ui, &map, doc, focus);
        } else if !loop_view && !geometry {
            // The title and capacity row already identify a bare device.
            if !storage.mounts.is_empty() || storage.capacity != storage.disk_capacity {
                ui.label(storage.summary());
            }
            if storage.has_layout() {
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
                paint(ui, rect, storage, palette);
            }
        }
    });
    let identity = if doc.observed_fact("Storage model").is_some() {
        ("Model", "Storage model")
    } else {
        ("Device", "Device number")
    };
    let fields: Vec<_> = [
        identity,
        ("Logical sector", "Logical sector"),
        ("Physical sector", "Physical sector"),
        ("Device read only", "Read only"),
        ("Mapped name", "Mapped name"),
    ]
    .into_iter()
    .filter_map(|(name, key)| Some((name, doc.observed_fact(key)?.display_value(), key)))
    .collect();
    if !fields.is_empty() {
        ui.add_space(4.0);
        visual::panel(ui, c, |ui| visual::metrics(ui, c, focus, &fields));
    }
    for (label, targets) in [
        ("Backing block devices", &storage.dependencies),
        ("Holders", &storage.holders),
    ] {
        if !targets.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.strong(label);
                for path in targets {
                    map.device_name(ui, doc, focus, path);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_core::config::WorkbenchAppearance;
    use std::path::Path;

    fn uneven_disk() -> Storage {
        let mut layout = super::super::tests::storage(Path::new("/example/nvme0n1"));
        let total = 4u64 << 40;
        let tiny = 16u64 << 20;
        layout.capacity = Some(total);
        layout.disk_capacity = Some(total);
        for (i, (start, bytes)) in [(0, tiny), (tiny, total - 2 * tiny), (total - tiny, tiny)]
            .into_iter()
            .enumerate()
        {
            let name = format!("nvme0n1p{}", i + 1);
            layout.partitions.push(Partition {
                path: layout.disk.join(&name),
                name,
                start,
                bytes,
                selected: i == 1,
                filesystem: None,
                label: Some(format!("Label {}", i + 1)),
                uuid: None,
                mounts: vec![],
            });
        }
        layout.partitions[1].mounts.push("/example/mount".into());
        layout
    }

    #[test]
    fn start_offsets_never_round_adjacent_partitions_to_the_same_position() {
        assert_eq!(partition_offset(2049 << 20), "2049 MiB");
        assert_eq!(partition_offset(2065 << 20), "2065 MiB");
        assert_eq!(partition_offset(2052 << 10), "2052 KiB");
        assert_eq!(partition_offset(1536), "1536 B");
        assert_eq!(partition_offset(0), "0 B");
    }

    #[test]
    fn tiny_partitions_keep_distinct_keys_without_exaggerating_the_disk_track() {
        let storage = uneven_disk();
        for frame in
            crate::system::overview::testing::strips([64., 204., 765.], |ui, rect, _, palette| {
                paint(ui, rect, &storage, palette)
            })
        {
            let width = frame.rect.width();
            assert!(frame.shapes.iter().any(|s|matches!(&s.shape, egui::Shape::Rect(bar) if bar.fill==frame.colors.accent && (bar.rect.width()-width).abs()<0.01)));
            let titles = frame.labels;
            assert_eq!(titles.len(), 3);
            assert!(titles[0].contains("p1") && titles[2].contains("p3"));
            if width > 500. {
                assert!(titles[0].contains("16.0 MiB"));
                assert!(titles[1].contains("4.0 TiB"));
            }
        }
    }

    #[test]
    fn choosing_a_different_range_keeps_the_mounted_location_and_original_selection() {
        let storage = uneven_disk();
        let doc = crate::system::retained_provenance_fixture();
        let palette = AppPalette::for_appearance(WorkbenchAppearance::Dark);
        let ctx = egui::Context::default();
        let draw = |events| {
            let frame = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(650.0, 700.0))),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        inspector(ui, &storage, &palette, &doc, &mut Focus::default())
                    });
                },
            );
            frame
                .shapes
                .into_iter()
                .filter_map(|s| match s.shape {
                    egui::Shape::Text(t) => Some((t.galley.job.text.clone(), t.pos)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let initial = draw(vec![]);
        assert!(initial.iter().any(|(s, _)| s == "Label 2"));
        let pos = initial.iter().find(|(s, _)| s == "nvme0n1p1").unwrap().1 + vec2(9.0, 6.0);
        let click = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(vec![egui::Event::PointerMoved(pos), click(true)]);
        draw(vec![click(false)]);
        let after = draw(vec![]);
        assert!(after.iter().any(|(s, _)| s == "Label 1"));
        assert!(after.iter().any(|(s, _)| s == "/example/mount"));
        assert!(storage.partitions[1].selected);
    }
}
