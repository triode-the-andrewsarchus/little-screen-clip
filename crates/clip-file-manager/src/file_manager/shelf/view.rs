//! The Shelf is a compact two-row hotbar, with direct drag-and-drop and card menus.

use super::super::FileManager;
use super::preview::{Previews, Ready, Source};
use super::{Action, Entry, Payload, ResultValue, Selected, Shelf, ShelfDrag};
use crate::{icons::Icon, ui_appearance::WorkbenchColors};
use clip_ui::buttons::ButtonRole;
use egui::{Align2, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};
use little_clip_core::palette::AppPalette;
use little_clip_core::{HandSide, SlotId};

impl FileManager {
    pub(in crate::file_manager) fn shelf_ui(&mut self, ui: &mut Ui, palette: &AppPalette) {
        self.shelf.previews.poll(ui.ctx());
        if self.shelf.checked_at.elapsed() >= std::time::Duration::from_millis(500) {
            self.shelf.refresh_inventory();
        }
        let mut action = None;
        self.shelf_header(ui, palette, &mut action);
        ui.add_space(clip_ui::ui_ext::SPACE_XS);
        let row_gap = clip_ui::ui_ext::SPACE_XS;
        let height = ((ui.available_height() - row_gap) / 2.0).clamp(24.0, 96.0);
        let can_place = self.directory.is_some();
        let native_drag_point = self.native_drag_point;
        let collected_drop_rect = &mut self.shelf_collected_drop_rect;
        let hand_drop_rects = &mut self.shelf_hand_drop_rects;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = row_gap;
            self.shelf.rows_ui(
                ui,
                palette,
                height,
                can_place,
                native_drag_point,
                collected_drop_rect,
                hand_drop_rects,
                &mut action,
            );
        });
        paint_shelf_drag_preview(ui.ctx(), &WorkbenchColors::from_palette(palette));
        if let Some(action) = action {
            self.shelf_action(action);
        }
    }

    fn shelf_header(&mut self, ui: &mut Ui, palette: &AppPalette, action: &mut Option<Action>) {
        let colors = WorkbenchColors::from_palette(palette);
        egui::ScrollArea::horizontal()
            .id_salt("shelf_actions")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.add(Icon::Layers.label(egui::RichText::new("Shelf").strong()));
                    clip_ui::ui_ext::badge_pill(
                        ui,
                        &format!("{} collected", self.shelf.entries.len()),
                        None,
                        palette,
                    );
                    self.shelf
                        .selected_controls(ui, self.directory.is_some(), action, palette);
                    ui.menu_button("More", |ui| {
                        if ui
                            .add_enabled(
                                !self.shelf.busy(),
                                egui::Button::new("Refresh hands and previews"),
                            )
                            .clicked()
                        {
                            *action = Some(Action::Refresh);
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                !self.shelf.busy(),
                                egui::Button::new("Check file references"),
                            )
                            .clicked()
                        {
                            *action = Some(Action::Check);
                            ui.close();
                        }
                        ui.separator();
                        ui.label("Collections stay for this session. File cards use live references; content cards retain captured bytes.");
                        if let Some(error) = &self.shelf.inventory_error {
                            ui.colored_label(colors.warning, error);
                        }
                    });
                    clip_ui::ui_ext::loading_icon_slot(
                        ui,
                        egui::Id::unique("fm_shelf_busy"),
                        self.shelf.busy(),
                        "Updating shelf…",
                    );
                    if let Some(notice) = &self.shelf.notice {
                        ui.add(Icon::Info.image_tinted(16.0, colors.warning))
                            .on_hover_text(notice);
                    }
                })
            });
    }

    fn shelf_action(&mut self, action: Action) {
        match action {
            Action::Select(selected) => self.shelf.selected = Some(selected),
            Action::Place(payload) => self.place_shelf_payload(payload, self.path().into()),
            Action::PlaceSlot(slot, id) => self.shelf.place_slot(slot, id, self.path().into()),
            Action::CollectDrag(paths) => self
                .shelf
                .add(Payload::Files { paths, cut: false }, "File group".into()),
            Action::Remove(selected) => self.shelf.remove(selected),
            Action::CollectSlot(slot, id) => self.shelf.collect_slot(slot, id),
            Action::CollectSelection => self.shelf.add(
                Payload::Files {
                    paths: self.selected_paths(),
                    cut: false,
                },
                "File group".into(),
            ),
            Action::Capture => self.shelf.submit(false, || {
                super::super::transfers::clipboard::read_payload()
                    .map(|payload| ResultValue::Payload(payload, "Captured clipboard".into()))
                    .map_err(|error| error.to_string())
            }),
            Action::Refresh => {
                self.shelf.previews.clear();
                self.shelf.refresh_inventory();
            }
            Action::Check => self.shelf.check_references(),
            Action::Send(payload, hand) => self.shelf.send_payload(payload, hand),
            Action::SendSlot(slot, id, hand) => self.shelf.send_slot_to_hand(slot, id, hand),
        }
    }
}

impl Shelf {
    fn remove(&mut self, selected: Selected) {
        let id = match selected {
            Selected::Collected(id) => {
                self.entries.retain(|entry| entry.id != id);
                Some(id)
            }
            Selected::Slot(_) => None,
        };
        if let Some(id) = id {
            self.previews.invalidate(id);
        }
        if self.selected == Some(selected) {
            self.selected = None;
        }
    }

    fn selected_controls(
        &mut self,
        ui: &mut Ui,
        can_place: bool,
        action: &mut Option<Action>,
        palette: &AppPalette,
    ) {
        if let Some(Selected::Slot(slot)) = self.selected {
            if let Some(card) = self.summary.as_ref().and_then(|summary| summary.card(slot))
                && ui
                    .add_enabled(
                        !self.busy(),
                        ButtonRole::Secondary
                            .button("Collect hand item", palette)
                            .compact(),
                    )
                    .clicked()
            {
                *action = Some(Action::CollectSlot(slot, card.item_id));
            }
            return;
        }
        if let Some(entry) = self.selected_entry_mut() {
            if let Payload::Files { cut, .. } = &mut entry.payload {
                if ui
                    .add(crate::ui_ext::mode_tab_button("Copy", !*cut, palette).compact())
                    .clicked()
                {
                    *cut = false;
                }
                if ui
                    .add(crate::ui_ext::mode_tab_button("Move", *cut, palette).compact())
                    .clicked()
                {
                    *cut = true;
                }
            }
            let label = match &entry.payload {
                Payload::Files { cut: true, .. } => "Move here",
                Payload::Files { .. } => "Copy here",
                _ => "Create file…",
            };
            if ui
                .add_enabled(
                    can_place,
                    ButtonRole::Primary.button(label, palette).compact(),
                )
                .clicked()
            {
                *action = Some(Action::Place(entry.payload.clone()));
            }
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Rows draw hands and collected cards with explicit drop target outputs"
    )]
    fn rows_ui(
        &mut self,
        ui: &mut Ui,
        palette: &AppPalette,
        height: f32,
        can_place: bool,
        native_drag_point: Option<egui::Pos2>,
        collected_drop_rect: &mut Option<Rect>,
        hand_drop_rects: &mut Vec<(Rect, HandSide)>,
        action: &mut Option<Action>,
    ) {
        let colors = WorkbenchColors::from_palette(palette);
        let busy = self.busy();
        let mut hands = Vec::new();
        for slot in [
            SlotId::LeftHand,
            SlotId::RightHand,
            SlotId::LeftPrior1,
            SlotId::LeftPrior2,
            SlotId::LeftPrior3,
            SlotId::RightPrior2,
            SlotId::RightPrior1,
        ] {
            let card = self.summary.as_ref().and_then(|summary| summary.card(slot));
            if card.is_some() || matches!(slot, SlotId::LeftHand | SlotId::RightHand) {
                hands.push(Card {
                    key: Selected::Slot(slot),
                    id: card.map(|card| card.item_id),
                    label: slot.label().into(),
                    fallback: if card.is_some() {
                        "Loading preview…".into()
                    } else if self.inventory_error.is_some() {
                        "Offline".into()
                    } else {
                        "Empty".into()
                    },
                    detail: "Drag to collect or place".into(),
                    color: if slot == SlotId::RightHand {
                        crate::hex_to_c32(&palette.right_hand_border)
                    } else {
                        colors.accent
                    },
                    removable: false,
                });
            }
        }
        let mut ids: std::collections::BTreeSet<_> =
            hands.iter().filter_map(|card| card.id).collect();
        ids.extend(self.entries.iter().map(|entry| entry.id));
        self.previews.retain(&ids);

        row_shell(ui, "Hands", colors, height, |ui, card_height| {
            for card in &hands {
                let source = match card.key {
                    Selected::Slot(slot) => card.id.map(|id| SourceRef::Slot(slot, id)),
                    Selected::Collected(_) => None,
                };
                hand_card_ui(
                    ui,
                    card,
                    source,
                    &mut self.previews,
                    self.selected,
                    colors,
                    card_height,
                    busy,
                    can_place,
                    native_drag_point,
                    hand_drop_rects,
                    action,
                );
            }
        });

        let collected_response = row_shell(ui, "Collected", colors, height, |ui, card_height| {
            collection_actions(ui, colors, card_height, action);
            for entry in self.entries.iter_mut() {
                collected_card_ui(
                    ui,
                    entry,
                    &mut self.previews,
                    self.selected,
                    colors,
                    card_height,
                    busy,
                    can_place,
                    action,
                );
            }
        });

        let row_rect = collected_response.rect;
        let popup_open = super::super::ui::popup_open(ui.ctx());
        let accepts_egui = !popup_open && accepts_collected_drag(ui.ctx());
        let hovered = ui.is_enabled()
            && !popup_open
            && (native_drag_point.is_some_and(|point| row_rect.contains(point))
                || (ui.rect_contains_pointer(row_rect) && accepts_egui));
        if ui.is_enabled() {
            *collected_drop_rect = Some(row_rect.intersect(ui.clip_rect()));
            if accepts_egui
                && ui.rect_contains_pointer(row_rect)
                && ui.input(|input| input.pointer.any_released())
            {
                if let Some(drag) =
                    egui::DragAndDrop::take_payload::<super::super::transfers::FileDrag>(ui.ctx())
                {
                    *action = Some(Action::CollectDrag(drag.paths.clone()));
                } else if let Some(drag) = egui::DragAndDrop::take_payload::<ShelfDrag>(ui.ctx())
                    && let ShelfDrag::Slot { slot, item_id, .. } = drag.as_ref()
                {
                    *action = Some(Action::CollectSlot(*slot, *item_id));
                }
            }
        }
        if hovered {
            ui.painter().rect_stroke(
                row_rect,
                3.0,
                Stroke::new(2.0_f32, colors.accent),
                egui::StrokeKind::Inside,
            );
        }
    }
}

enum SourceRef {
    Slot(SlotId, uuid::Uuid),
}
struct Card {
    key: Selected,
    id: Option<uuid::Uuid>,
    label: String,
    fallback: String,
    detail: String,
    color: egui::Color32,
    removable: bool,
}

fn entry_card_meta(entry: &Entry, color: egui::Color32) -> Card {
    let (fallback, detail) = match &entry.payload {
        Payload::Files { paths, cut } => (
            paths
                .first()
                .map(|path| {
                    super::super::display_path(std::path::Path::new(
                        path.file_name().unwrap_or_default(),
                    ))
                })
                .unwrap_or_default(),
            format!(
                "{} files · {}",
                paths.len(),
                if *cut { "Move" } else { "Copy" }
            ),
        ),
        Payload::Content(content) => (
            content.default_name(),
            format!("Captured {}", content.extension.to_uppercase()),
        ),
    };
    Card {
        key: Selected::Collected(entry.id),
        id: Some(entry.id),
        label: entry.label.clone(),
        fallback,
        detail,
        color,
        removable: true,
    }
}

fn row_shell(
    ui: &mut Ui,
    label: &str,
    colors: WorkbenchColors,
    height: f32,
    content: impl FnOnce(&mut Ui, f32),
) -> egui::Response {
    let card_height = (height - 10.0).max(24.0);
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            vec2(90.0, height),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_min_size(vec2(90.0, height));
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(label)
                            .small()
                            .color(colors.text_secondary),
                    )
                    .extend(),
                );
            },
        );
        egui::ScrollArea::horizontal()
            .id_salt(("shelf_row", label))
            .max_height(height)
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    content(ui, card_height);
                });
            });
    })
    .response
}

fn collection_actions(
    ui: &mut Ui,
    colors: WorkbenchColors,
    height: f32,
    action: &mut Option<Action>,
) {
    for (title, hint, next) in [
        (
            "Add selected files",
            "Keep a group on this Shelf",
            Action::CollectSelection,
        ),
        (
            "Capture clipboard",
            "Keep current text, image or files",
            Action::Capture,
        ),
    ] {
        let (rect, response) = ui.allocate_exact_size(vec2(196.0, height), Sense::click());
        let painter = ui.painter_at(rect);
        painter.rect(
            rect,
            3.0,
            colors.recessed,
            Stroke::new(1.0_f32, colors.border),
            egui::StrokeKind::Inside,
        );
        Icon::Plus.paint(
            &painter,
            Rect::from_center_size(pos2(rect.min.x + 20.0, rect.center().y), vec2(18.0, 18.0)),
            colors.text_muted,
        );
        painter.text(
            pos2(
                rect.min.x + 38.0,
                if height >= 48.0 {
                    rect.min.y + 12.0
                } else {
                    rect.center().y
                },
            ),
            if height >= 48.0 {
                Align2::LEFT_TOP
            } else {
                Align2::LEFT_CENTER
            },
            title,
            FontId::proportional(13.0),
            colors.text_secondary,
        );
        if height >= 48.0 {
            painter.text(
                rect.min + vec2(40.0, 31.0),
                Align2::LEFT_TOP,
                hint,
                FontId::proportional(11.0),
                colors.text_muted,
            );
        }
        response.clone().on_hover_text(match &next {
            Action::CollectSelection => "Select files in the folder, then click to keep them as a group. You can add more groups at any time.",
            _ => "Capture the desktop clipboard as a new collection. It stays available after the clipboard changes. Click again to capture another item.",
        });
        if response.clicked() {
            *action = Some(next);
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Card UI coordinates painting, drag-drop, removal, and context actions"
)]
fn hand_card_ui(
    ui: &mut Ui,
    card: &Card,
    source: Option<SourceRef>,
    previews: &mut Previews,
    selected: Option<Selected>,
    colors: WorkbenchColors,
    height: f32,
    busy: bool,
    can_place: bool,
    native_drag_point: Option<egui::Pos2>,
    hand_drop_rects: &mut Vec<(Rect, HandSide)>,
    action: &mut Option<Action>,
) {
    let slot = match card.key {
        Selected::Slot(slot) => slot,
        Selected::Collected(_) => return,
    };
    let (rect, response) =
        ui.allocate_exact_size(vec2(196.0, height), egui::Sense::click_and_drag());
    if let (Some(id), Some(SourceRef::Slot(s, item_id))) = (card.id, &source)
        && previews.needs(id)
    {
        previews.request(id, Source::Slot(*s, *item_id));
    }
    let target_hand = slot_hand(slot);
    if ui.is_enabled()
        && let Some(hand) = target_hand
    {
        hand_drop_rects.push((rect.intersect(ui.clip_rect()), hand));
    }
    let popup_open = super::super::ui::popup_open(ui.ctx());
    let drop_hover = ui.is_enabled()
        && !popup_open
        && target_hand.is_some()
        && (native_drag_point.is_some_and(|point| rect.contains(point))
            || (ui.rect_contains_pointer(rect) && accepts_hand_drag(ui.ctx(), slot)));
    if ui.is_rect_visible(rect) {
        if card.id.is_some_and(|id| previews.get(id).is_none()) {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        paint_card(
            ui,
            rect,
            card,
            card.id.and_then(|id| previews.get(id)),
            selected == Some(card.key),
            drop_hover,
            false,
            colors,
        );
    }
    if ui.is_enabled()
        && !popup_open
        && let Some(hand) = target_hand
    {
        handle_hand_drop(ui, &response, rect, slot, hand, action);
    }
    if let (Some(_id), Some(SourceRef::Slot(s, item_id))) = (card.id, source)
        && response.drag_started()
    {
        let title = card
            .id
            .and_then(|cid| previews.get(cid))
            .map_or_else(|| card.fallback.clone(), |ready| ready.data.title.clone());
        egui::DragAndDrop::set_payload(
            ui.ctx(),
            ShelfDrag::Slot {
                slot: s,
                item_id,
                title,
                detail: card.label.clone(),
            },
        );
    }
    if !popup_open && !egui::DragAndDrop::has_any_payload(ui.ctx()) {
        response.clone().on_hover_ui(|ui| {
            ui.strong(&card.label);
            ui.label(
                card.id
                    .and_then(|id| previews.get(id))
                    .map_or(&card.fallback, |ready| &ready.data.title),
            );
            ui.label(&card.detail);
            ui.label(if target_hand.is_some() {
                "Drop files or Shelf items here to send to this hand. Drag from here to a folder or Collected."
            } else {
                "Drag to a folder or Collected, or right-click for actions."
            });
        });
    }
    if action.is_none() && response.clicked() {
        *action = Some(Action::Select(card.key));
    }
    if action.is_none()
        && response.double_clicked()
        && let Some(id) = card.id
    {
        *action = Some(Action::CollectSlot(slot, id));
    }
    if let Some(id) = card.id {
        response.context_menu(|ui| {
            if ui
                .add_enabled(!busy, egui::Button::new("Collect to Shelf"))
                .clicked()
            {
                *action = Some(Action::CollectSlot(slot, id));
                ui.close();
            }
            if ui
                .add_enabled(
                    can_place && !busy,
                    egui::Button::new("Place in current folder"),
                )
                .clicked()
            {
                *action = Some(Action::PlaceSlot(slot, id));
                ui.close();
            }
        });
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Collected card handles inline removal, drag-out, preview, and rename menu"
)]
fn collected_card_ui(
    ui: &mut Ui,
    entry: &mut Entry,
    previews: &mut Previews,
    selected: Option<Selected>,
    colors: WorkbenchColors,
    height: f32,
    busy: bool,
    can_place: bool,
    action: &mut Option<Action>,
) {
    let card = entry_card_meta(entry, colors.border);
    if previews.needs(entry.id) {
        previews.request(entry.id, Source::Payload(entry.payload.clone()));
    }
    let (rect, response) =
        ui.allocate_exact_size(vec2(196.0, height), egui::Sense::click_and_drag());
    let close_rect = close_button_rect(rect);
    let close_response = ui.interact(
        close_rect,
        ui.scope_id().with(("shelf_remove", entry.id)),
        Sense::click_and_drag(),
    );
    let close_active = close_response.hovered()
        || close_response.clicked()
        || close_response.dragged()
        || close_response.is_pointer_button_down_on();
    if ui.is_rect_visible(rect) {
        if previews.get(entry.id).is_none() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        paint_card(
            ui,
            rect,
            &card,
            previews.get(entry.id),
            selected == Some(card.key),
            false,
            close_response.hovered(),
            colors,
        );
    }
    let popup_open = super::super::ui::popup_open(ui.ctx());
    if !popup_open && !egui::DragAndDrop::has_any_payload(ui.ctx()) {
        if close_active {
            close_response.clone().on_hover_text("Remove from Shelf");
        } else {
            response.clone().on_hover_ui(|ui| {
                ui.strong(&card.label);
                ui.label(
                    previews
                        .get(entry.id)
                        .map_or(&card.fallback, |ready| &ready.data.title),
                );
                ui.label(&card.detail);
                ui.label(
                    "Drag to a folder or Hand, or right-click to rename, copy/move, or remove.",
                );
            });
        }
    }
    if close_response.clicked() && !busy {
        *action = Some(Action::Remove(card.key));
    } else if !close_active && response.drag_started() {
        egui::DragAndDrop::set_payload(
            ui.ctx(),
            ShelfDrag::Collected {
                id: entry.id,
                label: entry.label.clone(),
                payload: entry.payload.clone(),
            },
        );
    } else if !close_active && action.is_none() && response.clicked() {
        *action = Some(Action::Select(card.key));
    }
    if !close_active {
        response.context_menu(|ui| {
            entry_menu(ui, entry, busy, can_place, action);
        });
    }
}

fn close_button_rect(rect: Rect) -> Rect {
    let center = if rect.height() < 44.0 {
        pos2(rect.max.x - 12.0, rect.center().y)
    } else {
        pos2(rect.max.x - 12.0, rect.min.y + 11.0)
    };
    Rect::from_center_size(center, vec2(18.0, 18.0))
}

fn slot_hand(slot: SlotId) -> Option<HandSide> {
    match slot {
        SlotId::LeftHand => Some(HandSide::Left),
        SlotId::RightHand => Some(HandSide::Right),
        _ => None,
    }
}

fn accepts_collected_drag(ctx: &egui::Context) -> bool {
    if egui::DragAndDrop::has_payload_of_type::<super::super::transfers::FileDrag>(ctx) {
        return true;
    }
    egui::DragAndDrop::payload::<ShelfDrag>(ctx)
        .is_some_and(|drag| matches!(drag.as_ref(), ShelfDrag::Slot { .. }))
}

fn accepts_hand_drag(ctx: &egui::Context, target_slot: SlotId) -> bool {
    if !matches!(target_slot, SlotId::LeftHand | SlotId::RightHand) {
        return false;
    }
    if egui::DragAndDrop::has_payload_of_type::<super::super::transfers::FileDrag>(ctx) {
        return true;
    }
    egui::DragAndDrop::payload::<ShelfDrag>(ctx).is_some_and(|drag| match drag.as_ref() {
        ShelfDrag::Collected { payload, .. } => send_supported(payload),
        ShelfDrag::Slot { slot, .. } => *slot != target_slot,
    })
}

fn handle_hand_drop(
    ui: &Ui,
    response: &egui::Response,
    rect: Rect,
    target_slot: SlotId,
    hand: HandSide,
    action: &mut Option<Action>,
) {
    if egui::DragAndDrop::has_payload_of_type::<super::super::transfers::FileDrag>(ui.ctx())
        && let Some(drag) = response.dnd_release_payload::<super::super::transfers::FileDrag>()
    {
        *action = Some(Action::Send(
            Payload::Files {
                paths: drag.paths.clone(),
                cut: false,
            },
            hand,
        ));
        return;
    }
    if egui::DragAndDrop::has_payload_of_type::<ShelfDrag>(ui.ctx())
        && let Some(drag) = response.dnd_release_payload::<ShelfDrag>()
    {
        apply_hand_shelf_drag(&drag, target_slot, hand, action);
        return;
    }
    if ui.rect_contains_pointer(rect) && ui.input(|input| input.pointer.any_released()) {
        if egui::DragAndDrop::has_payload_of_type::<super::super::transfers::FileDrag>(ui.ctx())
            && let Some(drag) =
                egui::DragAndDrop::take_payload::<super::super::transfers::FileDrag>(ui.ctx())
        {
            *action = Some(Action::Send(
                Payload::Files {
                    paths: drag.paths.clone(),
                    cut: false,
                },
                hand,
            ));
        } else if accepts_hand_drag(ui.ctx(), target_slot)
            && let Some(drag) = egui::DragAndDrop::take_payload::<ShelfDrag>(ui.ctx())
        {
            apply_hand_shelf_drag(&drag, target_slot, hand, action);
        }
    }
}

fn apply_hand_shelf_drag(
    drag: &ShelfDrag,
    target_slot: SlotId,
    hand: HandSide,
    action: &mut Option<Action>,
) {
    match drag {
        ShelfDrag::Collected { payload, .. } if send_supported(payload) => {
            *action = Some(Action::Send(payload.clone(), hand));
        }
        ShelfDrag::Slot { slot, item_id, .. } if *slot != target_slot => {
            *action = Some(Action::SendSlot(*slot, *item_id, hand));
        }
        _ => {}
    }
}

fn paint_shelf_drag_preview(ctx: &egui::Context, colors: &WorkbenchColors) {
    let Some(drag) = egui::DragAndDrop::payload::<ShelfDrag>(ctx) else {
        return;
    };
    let Some(pos) = ctx.pointer_interact_pos() else {
        return;
    };
    egui::Area::new(egui::Id::unique("shelf_drag_preview"))
        .interactable(false)
        .order(egui::Order::Tooltip)
        .fixed_pos(pos + vec2(12.0, 12.0))
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(colors.raised)
                .stroke(Stroke::new(1.0_f32, colors.accent))
                .corner_radius(4.0)
                .inner_margin(egui::Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(drag.title())
                            .small()
                            .strong()
                            .color(colors.text_primary),
                    );
                    ui.label(
                        egui::RichText::new(drag.detail())
                            .small()
                            .color(colors.text_muted),
                    );
                });
        });
}

#[expect(
    clippy::too_many_arguments,
    reason = "Card renderer keeps geometry, selection, drop-hover, close-hover, and theme colors explicit"
)]
fn paint_card(
    ui: &Ui,
    rect: Rect,
    card: &Card,
    ready: Option<&Ready>,
    selected: bool,
    drop_hover: bool,
    close_hovered: bool,
    colors: WorkbenchColors,
) {
    let painter = ui.painter_at(rect);
    if rect.height() < 44.0 {
        paint_compact_card(
            ui,
            rect,
            card,
            ready,
            selected,
            drop_hover,
            close_hovered,
            colors,
        );
        return;
    }
    let border = if drop_hover {
        colors.accent
    } else if selected {
        colors.focus
    } else {
        card.color
    };
    let fill = if drop_hover {
        colors.accent.gamma_multiply(0.14)
    } else if selected {
        colors.raised
    } else {
        colors.panel
    };
    painter.rect(
        rect,
        3.0,
        fill,
        Stroke::new(
            if selected || drop_hover {
                2.0_f32
            } else {
                1.0_f32
            },
            border,
        ),
        egui::StrokeKind::Inside,
    );
    painter.line_segment(
        [
            rect.min + vec2(1.0, 22.0),
            pos2(rect.max.x - 1.0, rect.min.y + 22.0),
        ],
        Stroke::new(1.0_f32, colors.border),
    );
    let label_max_x = if card.removable {
        rect.max.x - 24.0
    } else {
        rect.max.x - 8.0
    };
    let label_clip = ui.painter_at(Rect::from_min_max(
        rect.min + vec2(8.0, 2.0),
        pos2(label_max_x, rect.min.y + 21.0),
    ));
    label_clip.text(
        rect.min + vec2(9.0, 5.0),
        Align2::LEFT_TOP,
        &card.label,
        FontId::proportional(11.0),
        border,
    );
    if card.removable {
        let close_rect = close_button_rect(rect);
        if close_hovered {
            painter.rect_filled(close_rect, 3.0, colors.danger.gamma_multiply(0.16));
        }
        Icon::Close.paint(
            &painter,
            close_rect.shrink(3.5),
            if close_hovered {
                colors.danger
            } else {
                colors.text_muted
            },
        );
    }
    let body = Rect::from_min_max(rect.min + vec2(8.0, 28.0), rect.max - vec2(8.0, 6.0));
    let media = Rect::from_min_size(body.min, vec2(72.0, body.height().max(1.0)));
    paint_media(ui, media, ready, colors);
    let text = Rect::from_min_max(pos2(media.max.x + 8.0, body.min.y), body.max);
    let title = ready.map_or(&card.fallback, |ready| &ready.data.title);
    let detail = ready.map_or(&card.detail, |ready| &ready.data.detail);
    let show_detail = text.height() >= 28.0;
    let title_rect = Rect::from_min_max(
        text.min,
        pos2(
            text.max.x,
            if show_detail {
                text.max.y - 14.0
            } else {
                text.max.y
            },
        ),
    );
    let clipped = ui.painter_at(title_rect);
    let galley = clipped.layout(
        title.clone(),
        FontId::proportional(12.0),
        colors.text_primary,
        text.width(),
    );
    clipped.galley(text.min, galley, colors.text_primary);
    if show_detail {
        painter.text(
            pos2(text.min.x, text.max.y - 12.0),
            Align2::LEFT_TOP,
            detail,
            FontId::proportional(10.0),
            colors.text_muted,
        );
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Compact card renderer keeps geometry, selection, drop-hover, close-hover, and theme colors explicit"
)]
fn paint_compact_card(
    ui: &Ui,
    rect: Rect,
    card: &Card,
    ready: Option<&Ready>,
    selected: bool,
    drop_hover: bool,
    close_hovered: bool,
    colors: WorkbenchColors,
) {
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        3.0,
        if drop_hover {
            colors.accent.gamma_multiply(0.14)
        } else {
            colors.panel
        },
        Stroke::new(
            if selected || drop_hover {
                2.0_f32
            } else {
                1.0_f32
            },
            if drop_hover {
                colors.accent
            } else if selected {
                colors.focus
            } else {
                card.color
            },
        ),
        egui::StrokeKind::Inside,
    );
    let size = (rect.height() - 6.0).max(1.0);
    let media = Rect::from_center_size(
        pos2(rect.min.x + size / 2.0 + 5.0, rect.center().y),
        vec2(size, size),
    );
    paint_media(ui, media, ready, colors);
    let text_right = if card.removable {
        rect.max.x - 24.0
    } else {
        rect.max.x - 6.0
    };
    let text_clip = ui.painter_at(Rect::from_min_max(
        pos2(media.max.x + 6.0, rect.min.y + 2.0),
        pos2(text_right, rect.max.y - 2.0),
    ));
    text_clip.text(
        pos2(media.max.x + 6.0, rect.center().y),
        Align2::LEFT_CENTER,
        ready.map_or(&card.fallback, |ready| &ready.data.title),
        FontId::proportional(11.0),
        colors.text_primary,
    );
    if card.removable {
        let close_rect = close_button_rect(rect);
        if close_hovered {
            painter.rect_filled(close_rect, 3.0, colors.danger.gamma_multiply(0.16));
        }
        Icon::Close.paint(
            &painter,
            close_rect.shrink(3.5),
            if close_hovered {
                colors.danger
            } else {
                colors.text_muted
            },
        );
    }
}

fn paint_media(ui: &Ui, rect: Rect, ready: Option<&Ready>, colors: WorkbenchColors) {
    let painter = ui.painter_at(rect);
    if let Some(texture) = ready.and_then(|ready| ready.texture.as_ref()) {
        let scale =
            (rect.width() / texture.size_vec2().x).min(rect.height() / texture.size_vec2().y);
        painter.image(
            texture.id(),
            Rect::from_center_size(rect.center(), texture.size_vec2() * scale),
            Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    } else if let Some(ready) = ready {
        if ui.ctx().data(|data| {
            data.get_temp::<bool>(egui::Id::unique("audio_dadaspec"))
                .unwrap_or(false)
        }) && let Some(texture) = &ready.spectrum_texture
        {
            painter.image(
                texture.id(),
                rect,
                Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0)),
                egui::Color32::from_gray(little_clip_core::audio::dadaspec::surface_tint([
                    colors.recessed.r(),
                    colors.recessed.g(),
                    colors.recessed.b(),
                ])),
            );
        } else if !ready.data.waveform.is_empty() {
            paint_waveform(
                &painter,
                rect,
                &ready.data.waveform,
                &ready.data.waveform_colors,
                colors.accent,
            );
        } else if !ready.data.text.is_empty() {
            let galley = painter.layout(
                ready.data.text.clone(),
                FontId::monospace(8.0),
                colors.text_secondary,
                rect.width(),
            );
            painter.galley(rect.min, galley, colors.text_secondary);
        } else {
            ready.data.icon.paint(
                &painter,
                Rect::from_center_size(rect.center(), vec2(24.0, 24.0)),
                colors.text_muted,
            );
        }
    } else {
        Icon::Clipboard.paint(
            &painter,
            Rect::from_center_size(rect.center(), vec2(24.0, 24.0)),
            colors.text_muted,
        );
    }
}

fn paint_waveform(
    painter: &egui::Painter,
    rect: Rect,
    peaks: &[f32],
    rgb: &[[u8; 3]],
    color: egui::Color32,
) {
    for (index, peak) in peaks.iter().enumerate() {
        let x = rect.min.x + (index as f32 + 0.5) * rect.width() / peaks.len() as f32;
        let extent = peak * rect.height() * 0.45;
        painter.line_segment(
            [
                pos2(x, rect.center().y - extent),
                pos2(x, rect.center().y + extent),
            ],
            Stroke::new(
                1.0_f32,
                rgb.get(index).map_or(color, |value| {
                    egui::Color32::from_rgb(value[0], value[1], value[2])
                }),
            ),
        );
    }
}

fn entry_menu(
    ui: &mut Ui,
    entry: &mut Entry,
    busy: bool,
    can_place: bool,
    action: &mut Option<Action>,
) {
    ui.add(
        egui::TextEdit::singleline(&mut entry.label)
            .hint_text("Group name")
            .desired_width(170.0),
    );
    if let Some(message) = &entry.availability {
        ui.label(message);
    }
    if let Payload::Files { cut, .. } = &mut entry.payload {
        ui.horizontal(|ui| {
            if ui.selectable_label(!*cut, "Copy").clicked() {
                *cut = false;
            }
            if ui.selectable_label(*cut, "Move").clicked() {
                *cut = true;
            }
        });
    }
    let place_label = match &entry.payload {
        Payload::Files { cut: true, .. } => "Move here",
        Payload::Files { .. } => "Copy here",
        _ => "Create file…",
    };
    if ui
        .add_enabled(can_place && !busy, egui::Button::new(place_label))
        .clicked()
    {
        *action = Some(Action::Place(entry.payload.clone()));
        ui.close();
    }
    ui.separator();
    if ui
        .add_enabled(!busy, egui::Button::new("Remove from Shelf"))
        .clicked()
    {
        *action = Some(Action::Remove(Selected::Collected(entry.id)));
        ui.close();
    }
}

fn send_supported(payload: &Payload) -> bool {
    match payload {
        Payload::Files { .. } => true,
        Payload::Content(content) => {
            content.mime.starts_with("image/")
                || content.mime.starts_with("text/")
                || matches!(
                    content.mime.as_str(),
                    "application/json" | "application/xml" | "UTF8_STRING"
                )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_core::ipc::{SlotCard, SlotStateSummary};
    use little_clip_core::item::PayloadKind;

    fn test_slot_summary() -> SlotStateSummary {
        SlotStateSummary {
            cards: vec![
                SlotCard {
                    slot: SlotId::LeftHand,
                    item_id: uuid::Uuid::from_u128(1),
                    payload_kind: PayloadKind::Text,
                    preview_phase: None,
                    audio_dadaspec_ready: None,
                },
                SlotCard {
                    slot: SlotId::RightHand,
                    item_id: uuid::Uuid::from_u128(2),
                    payload_kind: PayloadKind::Text,
                    preview_phase: None,
                    audio_dadaspec_ready: None,
                },
            ],
            cursor: SlotId::LeftHand,
            selected: Vec::new(),
            history_config: Default::default(),
        }
    }

    #[test]
    fn shelf_renders_unclipped_and_removes_collected_card_with_close_button() {
        let mut manager = FileManager::default();
        let palette = AppPalette::default();
        let file = std::path::PathBuf::from("/tmp/first.txt");
        let second = std::path::PathBuf::from("/tmp/second.txt");
        manager.shelf.add(
            Payload::Files {
                paths: vec![file],
                cut: false,
            },
            "First group".into(),
        );
        manager.shelf.add(
            Payload::Files {
                paths: vec![second],
                cut: false,
            },
            "Second group".into(),
        );
        let first_id = manager.shelf.entries[0].id;
        assert_eq!(manager.shelf.len(), 2);

        let ctx = egui::Context::default();
        // Frame 1: locate the first Collected card's rect and ensure both rows fit cleanly.
        let mut panel_rect = Rect::NOTHING;
        let _ = clip_ui::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
            ctx.root_ui(|ui| {
                panel_rect = egui::Panel::bottom("test_shelf")
                    .exact_size(200.0)
                    .frame(egui::Frame::NONE.inner_margin(8.0))
                    .show(ui, |ui| {
                        manager.shelf_ui(ui, &palette);
                    })
                    .response
                    .rect;
            });
        });
        let collected_rect = manager
            .shelf_collected_drop_rect
            .expect("collected row drop rect recorded");
        assert!(
            collected_rect.bottom() <= panel_rect.bottom(),
            "Collected row should fit without clipping inside the 200px Shelf panel"
        );
        assert_eq!(manager.shelf_hand_drop_rects.len(), 2);

        // Find the close button inside the first Collected card (third card after 2 collection buttons:
        // row label 90 + spacing + 2*(196 + spacing) -> starts around x = 8 + 90 + 2*196 + ...).
        // Compute exact close center from collected_rect top + 11px and find it by hovering/clicking.
        // Instead, clear selection on card 0 and sweep along the header close x or compute exact position:
        // Each collection button is 196 wide + default item_spacing.x (8.0) -> card 0 starts at:
        // collected_rect.left() + 90 + spacing + 2 * (196 + spacing).
        let spacing = ctx.global_style().spacing.item_spacing.x;
        let first_card_min_x = collected_rect.left() + 90.0 + spacing + 2.0 * (196.0 + spacing);
        let close_pos = pos2(first_card_min_x + 196.0 - 12.0, collected_rect.top() + 11.0);

        let mut click = egui::RawInput::default();
        click.events.push(egui::Event::PointerMoved(close_pos));
        click.events.push(egui::Event::PointerButton {
            pos: close_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        click.events.push(egui::Event::PointerButton {
            pos: close_pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = clip_ui::test_support::run_frame(&ctx, click, |ctx| {
            ctx.root_ui(|ui| {
                egui::Panel::bottom("test_shelf")
                    .exact_size(200.0)
                    .frame(egui::Frame::NONE.inner_margin(8.0))
                    .show(ui, |ui| {
                        manager.shelf_ui(ui, &palette);
                    });
            });
        });

        assert_eq!(manager.shelf.len(), 1);
        assert_ne!(
            manager.shelf.entries[0].id, first_id,
            "Clicking the inline × button should remove only that Collected card"
        );
    }

    #[test]
    fn shelf_right_click_menu_replaces_item_menu_and_hand_send_entries() {
        let mut manager = FileManager::default();
        let palette = AppPalette::default();
        let content =
            super::super::super::content::Content::capture(b"hello".to_vec(), "text/plain")
                .unwrap();
        manager
            .shelf
            .add(Payload::Content(content), "Note card".into());

        let ctx = egui::Context::default();
        let mut collected_rect = Rect::NOTHING;
        let _ = clip_ui::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
            ctx.root_ui(|ui| {
                egui::Panel::bottom("test_shelf_menu")
                    .exact_size(220.0)
                    .frame(egui::Frame::NONE.inner_margin(8.0))
                    .show(ui, |ui| {
                        manager.shelf_ui(ui, &palette);
                    });
            });
            collected_rect = manager.shelf_collected_drop_rect.unwrap();
        });

        // Header should no longer render an "Item" menu button; right-clicking the card opens its menu.
        let spacing = ctx.global_style().spacing.item_spacing.x;
        let card_pos = pos2(
            collected_rect.left() + 90.0 + spacing + 2.0 * (196.0 + spacing) + 40.0,
            collected_rect.top() + 30.0,
        );
        let mut hover = egui::RawInput::default();
        hover.events.push(egui::Event::PointerMoved(card_pos));
        let _ = clip_ui::test_support::run_frame(&ctx, hover, |ctx| {
            ctx.root_ui(|ui| {
                egui::Panel::bottom("test_shelf_menu")
                    .exact_size(220.0)
                    .frame(egui::Frame::NONE.inner_margin(8.0))
                    .show(ui, |ui| {
                        manager.shelf_ui(ui, &palette);
                    });
            });
        });
        let mut right_click = egui::RawInput::default();
        right_click.events.push(egui::Event::PointerMoved(card_pos));
        right_click.events.push(egui::Event::PointerButton {
            pos: card_pos,
            button: egui::PointerButton::Secondary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        right_click.events.push(egui::Event::PointerButton {
            pos: card_pos,
            button: egui::PointerButton::Secondary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = clip_ui::test_support::run_frame(&ctx, right_click, |ctx| {
            ctx.root_ui(|ui| {
                egui::Panel::bottom("test_shelf_menu")
                    .exact_size(220.0)
                    .frame(egui::Frame::NONE.inner_margin(8.0))
                    .show(ui, |ui| {
                        manager.shelf_ui(ui, &palette);
                    });
            });
        });
        let output = clip_ui::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
            ctx.root_ui(|ui| {
                egui::Panel::bottom("test_shelf_menu")
                    .exact_size(220.0)
                    .frame(egui::Frame::NONE.inner_margin(8.0))
                    .show(ui, |ui| {
                        manager.shelf_ui(ui, &palette);
                    });
            });
        });

        let texts = collect_painted_texts(&output);
        assert!(
            !texts.iter().any(|text| text == "Item"),
            "Top Shelf toolbar should not render the old Item menu button: {texts:?}"
        );
        assert!(
            texts.iter().any(|text| text == "Remove from Shelf"),
            "Right-clicking a Collected card should open its context menu with Remove from Shelf: {texts:?}"
        );
        assert!(
            !texts
                .iter()
                .any(|text| text == "Send to Left hand" || text == "Send to Right hand"),
            "Hand transfer options belong to drag-and-drop instead of menu entries: {texts:?}"
        );
    }

    #[test]
    fn shelf_accepts_browser_file_drops_and_hand_drops_via_dnd() {
        let mut manager = FileManager::default();
        let palette = AppPalette::default();
        manager.shelf.summary = Some(test_slot_summary());
        let ctx = egui::Context::default();

        // Prime layout to obtain drop targets.
        let _ = clip_ui::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
            ctx.root_ui(|ui| {
                egui::Panel::bottom("test_shelf_dnd")
                    .exact_size(220.0)
                    .frame(egui::Frame::NONE.inner_margin(8.0))
                    .show(ui, |ui| {
                        manager.shelf_ui(ui, &palette);
                    });
            });
        });
        let collected_pos = manager.shelf_collected_drop_rect.unwrap().center();

        // Simulate releasing a browser FileDrag over the Collected row.
        egui::DragAndDrop::set_payload(
            &ctx,
            super::super::super::transfers::FileDrag {
                paths: vec![std::path::PathBuf::from("/tmp/dragged.png")],
                copy_only: false,
                context: Default::default(),
            },
        );
        let mut release = egui::RawInput::default();
        release
            .events
            .push(egui::Event::PointerMoved(collected_pos));
        release.events.push(egui::Event::PointerButton {
            pos: collected_pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = clip_ui::test_support::run_frame(&ctx, release, |ctx| {
            ctx.root_ui(|ui| {
                egui::Panel::bottom("test_shelf_dnd")
                    .exact_size(220.0)
                    .frame(egui::Frame::NONE.inner_margin(8.0))
                    .show(ui, |ui| {
                        manager.shelf_ui(ui, &palette);
                    });
            });
        });
        assert_eq!(manager.shelf.len(), 1);
        assert!(matches!(
            &manager.shelf.entries[0].payload,
            Payload::Files { paths, .. } if paths == &[std::path::PathBuf::from("/tmp/dragged.png")]
        ));

        // Verify Collected -> Right Hand target detection triggers Action::Send when dropped.
        let right_hand_rect = manager
            .shelf_hand_drop_rects
            .iter()
            .find(|(_, hand)| *hand == HandSide::Right)
            .map(|(rect, _)| *rect)
            .expect("Right Hand drop rect registered");
        let entry = &manager.shelf.entries[0];
        egui::DragAndDrop::set_payload(
            &ctx,
            ShelfDrag::Collected {
                id: entry.id,
                label: entry.label.clone(),
                payload: entry.payload.clone(),
            },
        );
        let mut drop_hand = egui::RawInput::default();
        drop_hand
            .events
            .push(egui::Event::PointerMoved(right_hand_rect.center()));
        drop_hand.events.push(egui::Event::PointerButton {
            pos: right_hand_rect.center(),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = clip_ui::test_support::run_frame(&ctx, drop_hand, |ctx| {
            ctx.root_ui(|ui| {
                egui::Panel::bottom("test_shelf_dnd")
                    .exact_size(220.0)
                    .frame(egui::Frame::NONE.inner_margin(8.0))
                    .show(ui, |ui| {
                        manager.shelf_ui(ui, &palette);
                    });
            });
        });
        assert!(
            manager.shelf.sending(),
            "Dropping a Collected card onto a Hand card should submit an IPC send"
        );
    }

    fn collect_painted_texts(output: &egui::FullOutput) -> Vec<String> {
        let mut out = Vec::new();
        for clipped in &output.shapes {
            collect_shape_texts(&clipped.shape, &mut out);
        }
        out
    }

    fn collect_shape_texts(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
            egui::Shape::Vec(shapes) => {
                for inner in shapes {
                    collect_shape_texts(inner, out);
                }
            }
            _ => {}
        }
    }
}
