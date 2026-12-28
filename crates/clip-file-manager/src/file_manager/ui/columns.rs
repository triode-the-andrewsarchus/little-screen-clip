//! Column navigation shares the browser's listings, history and preview cache.
use super::super::filesystem::Entry;
use super::*;
use std::path::Path;

const WIDTH: f32 = 230.0;
const DIVIDER: f32 = 6.0;
mod path_bar;

// Ancestors remain real columns; horizontal scrolling changes visibility, not
// the folder chain. Archive labels resolve back to the same held snapshots.
fn parents(path: &Path) -> Vec<&Path> {
    let mut route: Vec<_> = path.ancestors().skip(1).collect();
    route.reverse();
    route
}
fn column_width(ui: &Ui, path: &Path, default: f32) -> f32 {
    ui.ctx()
        .data(|data| data.get_temp::<f32>(Id::unique(("miller-column-width", path))))
        .unwrap_or(default)
}
fn divider(ui: &mut Ui, path: &Path, width: f32, height: f32, colors: WorkbenchColors) {
    let (rect, _) = ui.allocate_exact_size(vec2(DIVIDER, height), Sense::hover());
    // Directory loads and preview widgets change automatic widget IDs. Keep
    // the active resize gesture attached to its folder across those frames.
    let response = ui.interact(
        rect,
        Id::unique(("miller-divider", path)),
        Sense::click_and_drag(),
    );
    let response = response
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
        .on_hover_text("Drag to resize column; double-click to reset width");
    let id = Id::unique(("miller-column-width", path));
    if response.double_clicked() {
        ui.ctx().data_mut(|data| data.remove::<f32>(id));
    } else if response.dragged() {
        let resized = (width + response.drag_delta().x).clamp(160.0, 960.0);
        ui.ctx().data_mut(|data| data.insert_temp(id, resized));
    }
    ui.painter().vline(
        rect.center().x,
        rect.y_range(),
        egui::Stroke::new(
            if response.hovered() || response.dragged() {
                2.0_f32
            } else {
                1.0_f32
            },
            if response.hovered() || response.dragged() {
                colors.accent
            } else {
                colors.text_secondary.gamma_multiply(0.3)
            },
        ),
    );
}

fn heading(ui: &mut Ui, path: &Path) {
    ui.add_sized(
        vec2(ui.available_width(), ROW_HEIGHT),
        egui::Label::new(
            path.file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy(),
        )
        .truncate(),
    )
    .on_hover_text(display_path(path));
    ui.separator();
}

fn row(ui: &mut Ui, entry: &Entry, selected: bool, colors: WorkbenchColors) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), ROW_HEIGHT),
        Sense::click_and_drag(),
    );
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    if selected || response.hovered() {
        painter.rect_filled(
            rect,
            3.0,
            if selected {
                colors.accent.gamma_multiply(0.22)
            } else {
                colors.recessed
            },
        );
    }
    let icon_rect = Rect::from_min_size(rect.min + vec2(4.0, 6.0), vec2(16.0, 16.0));
    if entry.system.is_none()
        && entry.document_format() == Some(super::super::document_format::Format::Cartridge)
    {
        super::super::cartridge::paint_icon(ui, icon_rect, &entry.path, None);
    } else {
        entry_icon(entry).paint(&painter, icon_rect, colors.text_secondary);
    }
    paint_text(
        ui,
        rect,
        26.0,
        rect.width() - 48.0,
        &entry.name,
        colors.text_primary,
    );
    if entry.directory || super::super::container_preview::inventory::archive(&entry.path) {
        Icon::ArrowRight.paint(
            &painter,
            Rect::from_center_size(rect.right_center() - vec2(12.0, 0.0), vec2(12.0, 12.0)),
            colors.text_secondary,
        );
    }
    response.on_hover_text(display_path(&entry.path))
}

impl FileManager {
    // Both kinds of column share clipping, allocation and background drops.
    fn column_panel<R>(
        &mut self,
        ui: &mut Ui,
        path: &Path,
        width: f32,
        height: f32,
        content: impl FnOnce(&mut Self, &mut Ui) -> R,
    ) -> egui::InnerResponse<R> {
        let panel = ui.allocate_ui_with_layout(
            vec2(width, height),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_min_size(vec2(width, height));
                ui.set_clip_rect(ui.clip_rect().intersect(ui.max_rect()));
                content(self, ui)
            },
        );
        if ui.is_enabled() {
            self.drop_targets.push((
                panel.response.rect.intersect(ui.clip_rect()),
                path.to_path_buf(),
            ));
        }
        panel
    }

    pub(super) fn column_shortcuts(&mut self, ctx: &egui::Context) {
        if self.view == super::super::BrowserView::Columns {
            if key(ctx, Modifiers::NONE, Key::ArrowLeft) {
                let child = self
                    .archive_context()
                    .filter(|snapshot| snapshot.root == self.path())
                    .map_or_else(
                        || self.path().to_path_buf(),
                        |snapshot| snapshot.source.path().to_path_buf(),
                    );
                self.parent();
                if self.pending.is_some() {
                    self.reveal_target = Some(child);
                }
            }
            if key(ctx, Modifiers::NONE, Key::ArrowRight) {
                let folder = self
                    .location()
                    .and_then(|location| location.selected.as_ref())
                    .is_some_and(|path| {
                        self.directory.as_ref().is_some_and(|directory| {
                            directory.entries.iter().any(|entry| {
                                &entry.path == path
                                    && (entry.directory
                                        || super::super::container_preview::inventory::archive(
                                            &entry.path,
                                        ))
                            })
                        })
                    });
                if folder {
                    self.open_selected();
                }
            }
        }
    }

    pub(super) fn columns_ui(
        &mut self,
        ui: &mut Ui,
        colors: WorkbenchColors,
        palette: &AppPalette,
    ) {
        let current = self.path().to_path_buf();
        let logical = self
            .archives
            .label(&current)
            .unwrap_or_else(|| current.clone());
        let viewport = ui.available_size();
        let viewport_id = ui.scope_id().with("miller-viewport");
        let (path_or_view_changed, resized) = ui.ctx().data_mut(|data| {
            let old = data.get_temp::<(PathBuf, egui::Vec2, u64)>(viewport_id);
            let next = (current.clone(), viewport, self.view_epoch);
            data.insert_temp(viewport_id, next.clone());
            match old {
                None => (true, false),
                Some((old_path, old_size, old_epoch)) => (
                    old_path != current || old_epoch != self.view_epoch,
                    old_size != viewport,
                ),
            }
        });
        let changed = path_or_view_changed || resized;
        // History owns its saved vertical offset. A window resize can reveal
        // the active row, but returning through history must not replace it.
        self.reveal_selection |= changed && !self.restore_scroll;
        let mut navigation = None;
        let logical_route = parents(&logical);
        let route: Vec<_> = logical_route
            .iter()
            .map(|path| self.archives.resolve(path))
            .collect();
        let widths: Vec<_> = route
            .iter()
            .map(|path| column_width(ui, path, WIDTH))
            .collect();
        let primary_width = column_width(
            ui,
            &current,
            (viewport.x * 0.6).clamp(320.0, 760.0).min(viewport.x),
        );
        let content_width =
            widths.iter().map(|width| width + DIVIDER).sum::<f32>() + primary_width + DIVIDER;
        let height = (viewport.y - 30.0).max(0.0);
        let mut area = egui::ScrollArea::horizontal()
            .id_salt("miller-columns")
            .max_height(height)
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible);
        if path_or_view_changed || resized {
            area = area.horizontal_scroll_offset((content_width - viewport.x).max(0.0));
        }
        let mut shelf_drop = None;
        area.show_viewport(ui, |ui, viewport| {
            ui.set_min_width(content_width);
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.horizontal_top(|ui| {
                for (index, (parent, width)) in route.iter().zip(&widths).enumerate() {
                    let panel = ui.push_id(parent, |ui| {
                        let selected = logical_route.get(index + 1).copied().unwrap_or(&logical);
                        let selected = parent.join(selected.file_name().unwrap_or_default());
                        self.column_panel(ui, parent, *width, viewport.height(), |browser, ui| {
                            if let Some(target) =
                                browser.column_ancestor(ui, parent, &selected, resized, colors)
                            {
                                navigation = Some(target);
                            }
                        })
                    });
                    if ui.is_enabled()
                        && ui.rect_contains_pointer(panel.response.rect)
                        && ui.input(|input| input.pointer.any_released())
                        && let Some(drag) = egui::DragAndDrop::take_payload::<
                            super::super::shelf::ShelfDrag,
                        >(ui.ctx())
                    {
                        shelf_drop = Some((drag.as_ref().clone(), parent.to_path_buf()));
                    }
                    divider(ui, parent, *width, viewport.height(), colors);
                }
                // Keep the shared rich List as the last column, rather than a
                // second preview pane with different readers and interactions.
                ui.push_id("miller-current-column", |ui| {
                    self.column_panel(
                        ui,
                        &current,
                        primary_width,
                        viewport.height(),
                        |browser, ui| {
                            if ui.clip_rect().intersects(ui.max_rect()) {
                                browser.list_ui(ui, colors, palette);
                            } else {
                                browser.previews.retain(&Default::default());
                                browser.music_previews.retain(&Default::default());
                                browser.video_previews.clear();
                                browser.containers.retire();
                            }
                        },
                    )
                });
                divider(ui, &current, primary_width, viewport.height(), colors);
            });
        });
        if let Some((drag, destination)) = shelf_drop {
            self.place_shelf_drag(drag, destination);
        }
        if let Some(path) = self.column_path_bar(ui, colors) {
            navigation = Some((path, true));
        }
        if let Some((path, directory)) = navigation {
            if !directory && super::super::container_preview::inventory::archive(&path) {
                self.open_archive(path);
                return;
            }
            let target = if directory {
                path.clone()
            } else {
                path.parent().unwrap_or(&current).to_path_buf()
            };
            self.navigate(target, Navigation::New);
            if !directory {
                self.reveal_target = Some(path);
            }
        }
    }

    fn column_ancestor(
        &mut self,
        ui: &mut Ui,
        parent: &Path,
        current: &Path,
        reveal: bool,
        colors: WorkbenchColors,
    ) -> Option<(PathBuf, bool)> {
        if !ui.clip_rect().intersects(ui.max_rect()) {
            return None;
        }
        self.tree
            .branches
            .entry(parent.to_path_buf())
            .or_default()
            .expanded = true;
        heading(
            ui,
            &self
                .archives
                .label(parent)
                .unwrap_or_else(|| parent.to_path_buf()),
        );
        let branch = self.tree.branches.get(parent);
        let Some(directory) = branch.and_then(|branch| branch.directory.as_ref()) else {
            let error = branch.and_then(|branch| branch.error.as_deref());
            let loading_visible = clip_ui::ui_ext::debounced_busy(
                ui.ctx(),
                Id::unique(("fm_column_loading", parent)),
                error.is_none(),
                clip_ui::ui_ext::LOADING_SHOW_DELAY_SECS,
            );
            ui.allocate_ui_with_layout(
                ui.available_size().max(vec2(1.0, 80.0)),
                egui::Layout::centered_and_justified(egui::Direction::TopDown),
                |ui| {
                    if let Some(error) = error {
                        ui.colored_label(colors.danger, error);
                    } else if loading_visible {
                        ui.vertical_centered(|ui| {
                            ui.add(egui::Spinner::new().size(clip_ui::ui_ext::CONTROL_ICON_SIZE));
                            ui.small("Loading folder…");
                        });
                    }
                },
            );
            return None;
        };
        let entries: Vec<_> = directory
            .entries
            .iter()
            .filter(|entry| !entry.hidden || self.show_hidden)
            .collect();
        let mut target = None;
        let route_id = ui.scope_id().with("ancestor-route");
        let changed_route = ui.ctx().data_mut(|data| {
            let changed = data.get_temp::<PathBuf>(route_id).as_deref() != Some(current);
            data.insert_temp(route_id, current.to_path_buf());
            changed
        });
        let salt = "ancestor";
        let mut area = egui::ScrollArea::vertical()
            .id_salt(salt)
            .auto_shrink([false, false]);
        if (reveal || changed_route)
            && let Some(index) = entries
                .iter()
                .position(|entry| current.starts_with(&entry.path))
        {
            let id = ui.make_persistent_id(egui::IdSalt::new(salt));
            let spacing = ui.spacing().item_spacing.y;
            let stride = ROW_HEIGHT + spacing;
            let height = ui.available_height();
            let top = index as f32 * stride;
            let max = (entries.len() as f32 * stride - spacing - height).max(0.0);
            let target_offset = match egui::scroll_area::State::load(ui.ctx(), id) {
                Some(state) => {
                    let current_y = state.clamped_offset().y;
                    let clamped = current_y
                        .clamp((top + ROW_HEIGHT - height).max(0.0).min(top), top)
                        .min(max);
                    (clamped != state.unclamped_offset().y).then_some(clamped)
                }
                None => (top + ROW_HEIGHT > height)
                    .then(|| (top - (height - ROW_HEIGHT) * 0.5).clamp(0.0, max)),
            };
            if let Some(offset) = target_offset {
                egui::scroll_area::State::default().store(ui.ctx(), id);
                area = area.vertical_scroll_offset(offset);
            }
        }
        area.show_rows(ui, ROW_HEIGHT, entries.len(), |ui, range| {
            for entry in &entries[range] {
                let on_route = current.starts_with(&entry.path);
                let response = row(ui, entry, on_route, colors);
                if response.clicked() {
                    target = Some((entry.path.clone(), entry.directory));
                }
            }
        });
        target
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn divider_drag_resizes_inside_horizontal_scroll_area() {
        let ctx = egui::Context::default();
        let path = Path::new("/parent");
        let mut center = pos2(0.0, 0.0);
        for events in [
            vec![],
            vec![
                egui::Event::PointerMoved(pos2(110.0, 50.0)),
                egui::Event::PointerButton {
                    pos: pos2(110.0, 50.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
            vec![egui::Event::PointerMoved(pos2(150.0, 50.0))],
            vec![egui::Event::PointerMoved(pos2(190.0, 50.0))],
        ] {
            let _ = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 220.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            egui::ScrollArea::horizontal()
                                .horizontal_scroll_offset(200.0)
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    ui.horizontal_top(|ui| {
                                        let width = column_width(ui, path, 300.0);
                                        ui.allocate_space(vec2(width, 160.0));
                                        center = ui.cursor().min + vec2(3.0, 40.0);
                                        divider(
                                            ui,
                                            path,
                                            width,
                                            160.0,
                                            WorkbenchColors::from_palette(&AppPalette::default()),
                                        );
                                        ui.allocate_space(vec2(300.0, 160.0));
                                    });
                                });
                        })
                    });
                },
            );
        }
        assert!(
            ctx.data(|d| d.get_temp::<f32>(Id::unique(("miller-column-width", path))))
                .is_some_and(|w| w > 340.0),
            "divider at {center:?}, dragged={:?}",
            ctx.dragged_id()
        );
    }

    #[test]
    fn parent_columns_retain_the_complete_ordered_chain() {
        assert_eq!(
            parents(Path::new("/a/b/c/d")),
            [
                Path::new("/"),
                Path::new("/a"),
                Path::new("/a/b"),
                Path::new("/a/b/c")
            ]
        );
        assert!(parents(Path::new("/")).is_empty());
    }

    fn long_listing() -> (tempfile::TempDir, FileManager, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        for index in 0..100 {
            std::fs::create_dir(root.path().join(format!("row{index:03}"))).unwrap();
        }
        let target = root.path().join("row099");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut browser = FileManager {
            pending: None,
            ..FileManager::default()
        };
        browser.commit(
            super::super::super::filesystem::read_directory(root.path(), &cancel).unwrap(),
            Navigation::New,
        );
        browser.set_view(super::super::super::BrowserView::Columns);
        browser.select(target.clone());
        browser
            .tree
            .branches
            .entry(root.path().into())
            .or_default()
            .directory =
            Some(super::super::super::filesystem::read_directory(root.path(), &cancel).unwrap());
        (root, browser, target)
    }

    #[test]
    fn column_selection_and_parent_route_reveal_include_virtual_row_spacing() {
        let (root, mut browser, target) = long_listing();
        for spacing in [0.0, 6.0, 12.0] {
            {
                let ctx = egui::Context::default();
                let output = clip_ui::test_support::run_frame(
                    &ctx,
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 220.0))),
                        ..Default::default()
                    },
                    |ctx| {
                        ctx.root_ui(|ui| {
                            egui::CentralPanel::default().show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = spacing;
                                let colors = WorkbenchColors::from_palette(&AppPalette::default());
                                browser.column_ancestor(ui, root.path(), &target, true, colors);
                            })
                        });
                    },
                );
                assert!(output.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == "row099")), "Selected row was outside the painted virtual range: spacing={spacing}");
            }
        }
    }

    #[test]
    fn resizing_columns_keeps_active_row_in_current_viewport() {
        let (_root, mut browser, _target) = long_listing();
        browser.reveal_selection = true;
        let ctx = egui::Context::default();
        for (width, height) in [
            (1600.0, 600.0),
            (1600.0, 600.0),
            (700.0, 320.0),
            (700.0, 320.0),
        ] {
            browser.drop_targets.clear();
            let output = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, height))),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            browser.columns_ui(
                                ui,
                                WorkbenchColors::from_palette(&AppPalette::default()),
                                &AppPalette::default(),
                            )
                        })
                    });
                },
            );
            assert!(output.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == "row099" && shape.clip_rect.contains_rect(Rect::from_min_size(text.pos, text.galley.size())))), "Selected current-column row disappeared at {width}x{height}");
        }
    }

    #[test]
    fn clicking_folder_does_not_rescroll_unaffected_or_visible_ancestor_columns() {
        let root = tempfile::tempdir().unwrap();
        for index in 0..40 {
            let sub = root.path().join(format!("parent_{index:02}"));
            std::fs::create_dir(&sub).unwrap();
            if index == 25 {
                for child_idx in 0..40 {
                    std::fs::create_dir(sub.join(format!("child_{child_idx:02}"))).unwrap();
                }
            }
        }
        let parent_25 = root.path().join("parent_25");
        let child_10 = parent_25.join("child_10");
        let child_11 = parent_25.join("child_11");
        let cancel = std::sync::atomic::AtomicBool::new(false);

        let mut browser = FileManager {
            pending: None,
            ..Default::default()
        };
        let mut root_branch = crate::file_manager::tree::Branch::default();
        root_branch.directory =
            Some(super::super::super::filesystem::read_directory(root.path(), &cancel).unwrap());
        root_branch.expanded = true;
        browser
            .tree
            .branches
            .insert(root.path().to_path_buf(), root_branch);

        let mut parent_branch = crate::file_manager::tree::Branch::default();
        parent_branch.directory =
            Some(super::super::super::filesystem::read_directory(&parent_25, &cancel).unwrap());
        parent_branch.expanded = true;
        browser
            .tree
            .branches
            .insert(parent_25.clone(), parent_branch);
        browser.commit(
            super::super::super::filesystem::read_directory(&child_10, &cancel).unwrap(),
            Navigation::New,
        );
        browser.set_view(super::super::super::BrowserView::Columns);

        let ctx = egui::Context::default();
        let row_y = |output: &egui::FullOutput, label: &str| {
            output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label => Some(text.pos.y),
                _ => None,
            })
        };
        let render_frame = |browser: &mut FileManager| {
            browser.drop_targets.clear();
            clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 320.0))),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            browser.columns_ui(
                                ui,
                                WorkbenchColors::from_palette(&AppPalette::default()),
                                &AppPalette::default(),
                            )
                        })
                    });
                },
            )
        };

        // Initial settle renders parent_25 and child_10 centered in their columns.
        let initial = render_frame(&mut browser);
        let settled_parent_y = row_y(&initial, "parent_25").expect("parent_25 visible");
        let settled_child_11_y = row_y(&initial, "child_11").expect("child_11 visible");

        // Navigating to an already-visible sibling child_11 triggers restore_scroll = true,
        // yet unaffected parent_25 and already-visible child_11 must not jump or animate!
        browser.commit(
            super::super::super::filesystem::read_directory(&child_11, &cancel).unwrap(),
            Navigation::New,
        );
        for frame in 0..4 {
            let output = render_frame(&mut browser);
            assert_eq!(
                row_y(&output, "parent_25"),
                Some(settled_parent_y),
                "unaffected ancestor column rescrolled on frame {frame}"
            );
            assert_eq!(
                row_y(&output, "child_11"),
                Some(settled_child_11_y),
                "already-visible clicked ancestor item rescrolled on frame {frame}"
            );
        }
    }
}
