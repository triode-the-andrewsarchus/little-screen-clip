use super::*;

impl WorkbenchApp {
    pub(crate) fn handle_mirror_action(&mut self, action: Option<MirrorAction>) {
        match action {
            Some(MirrorAction::Click(slot) | MirrorAction::DoubleClick(slot)) => {
                if matches!(action, Some(MirrorAction::DoubleClick(_)))
                    && let Some(path) = self.state.get(slot).and_then(bounded_item_file_path)
                    && self.minecraft_map_available(&path)
                {
                    self.open_geography_file(&path);
                    return;
                }
                if slot != SlotId::Undo {
                    if let Some(index) = self
                        .selected_slots
                        .iter()
                        .position(|&selected| selected == slot)
                    {
                        if self.selected_slots.len() > 1 {
                            self.selected_slots.remove(index);
                        }
                    } else {
                        self.selected_slots.push(slot);
                    }
                    self.dirty_mirror = true;
                    self.selected_action_index = 0;
                }
            }
            Some(MirrorAction::Context(slot)) => {
                if let Some(item) = self.state.get(slot).cloned() {
                    self.open_slot_preview_modal(&item);
                }
            }
            Some(MirrorAction::DropSwap { from, to }) => {
                self.submit_daemon_mutation(
                    IpcRequest::SwapSlots(from, to),
                    DaemonMutationKind::Swap,
                );
            }
            None => {}
        }
    }

    pub(crate) fn open_diff_viewer(&mut self) {
        let (lhs_target, rhs_target) = if self.selected_slots.len() >= 2 {
            let items: Vec<&ClipItem> = self
                .selected_slots
                .iter()
                .filter_map(|s| self.state.get(*s))
                .collect();
            let img_items: Vec<&ClipItem> = items
                .iter()
                .filter(|i| {
                    resolve_diff_target(i)
                        .map(|t| t.is_image())
                        .unwrap_or(false)
                })
                .copied()
                .collect();
            if img_items.len() >= 2 {
                (
                    resolve_diff_target(img_items[0]),
                    resolve_diff_target(img_items[1]),
                )
            } else if let Some((t1, t2)) = items
                .iter()
                .find_map(|i| resolve_diff_pair(i).filter(|(a, b)| a.is_image() && b.is_image()))
            {
                (Some(t1), Some(t2))
            } else if items.len() >= 2 {
                (resolve_diff_target(items[0]), resolve_diff_target(items[1]))
            } else if items.len() == 1 {
                if let Some((t1, t2)) = resolve_diff_pair(items[0]) {
                    (Some(t1), Some(t2))
                } else {
                    (None, None)
                }
            } else {
                (None, None)
            }
        } else if self.selected_slots.len() == 1 {
            let selected_item = self.state.get(self.selected_slots[0]);
            if let Some(item) = selected_item {
                if let Some((t1, t2)) = resolve_diff_pair(item) {
                    (Some(t1), Some(t2))
                } else {
                    let other = if self.selected_slots[0] == SlotId::LeftHand {
                        self.state
                            .right_hand()
                            .or_else(|| self.state.get(SlotId::LeftPrior1))
                            .or_else(|| self.state.get(SlotId::Undo))
                    } else {
                        self.state.left_hand()
                    };
                    (
                        resolve_diff_target(item),
                        other.and_then(resolve_diff_target),
                    )
                }
            } else {
                (None, None)
            }
        } else {
            let left = self.state.left_hand();
            let right = self.state.right_hand();
            if let (Some(l), Some(r)) = (left, right) {
                if let Some((t1, t2)) =
                    resolve_diff_pair(l).filter(|(a, b)| a.is_image() && b.is_image())
                {
                    if !resolve_diff_target(r)
                        .map(|t| t.is_image())
                        .unwrap_or(false)
                    {
                        (Some(t1), Some(t2))
                    } else {
                        (resolve_diff_target(l), resolve_diff_target(r))
                    }
                } else {
                    (resolve_diff_target(l), resolve_diff_target(r))
                }
            } else if let Some(l) = left {
                if let Some((t1, t2)) = resolve_diff_pair(l) {
                    (Some(t1), Some(t2))
                } else {
                    let prior = self
                        .state
                        .get(SlotId::LeftPrior1)
                        .or_else(|| self.state.get(SlotId::Undo))
                        .or_else(|| self.state.get(SlotId::LeftPrior2));
                    (resolve_diff_target(l), prior.and_then(resolve_diff_target))
                }
            } else {
                (None, None)
            }
        };

        match (lhs_target, rhs_target) {
            (Some(lhs), Some(rhs)) => {
                if lhs.is_image() && !rhs.is_image() {
                    self.set_status_message(
                        "Comparison target is not an image (both targets must be images or text)"
                            .to_string(),
                    );
                } else if !lhs.is_image() && rhs.is_image() {
                    self.set_status_message(
                        "Left target is not an image (both targets must be images or text)"
                            .to_string(),
                    );
                } else {
                    self.replace_viewer(Some(ViewerSession::Shared(Studio::Comparison(
                        DiffViewerState::new(lhs, rhs, DiffDisplayMode::SideBySide).into(),
                    ))));
                }
            }
            (Some(_), None) => {
                self.set_status_message(
                    "Diff requires two items. Copy a second item to Right Hand or select 2 slots."
                        .to_string(),
                );
            }
            (None, _) => {
                self.set_status_message(
                    "No item selected or slot is empty. Push or copy content first.".to_string(),
                );
            }
        }
    }

    pub(crate) fn open_binary_diff_viewer(&mut self) {
        let selected_items = self.get_selected_items();
        if let Some(((l_lbl, l_bytes), (r_lbl, r_bytes))) =
            resolve_binary_diff_pair(&selected_items, &self.state)
        {
            self.replace_viewer(Some(ViewerSession::BinaryDiff(BinaryDiffViewState::new(
                l_lbl, l_bytes, r_lbl, r_bytes,
            ))));
        } else {
            self.set_status_message(
                "Binary diff requires 2 slots or 1 slot with 2 files/paths.".to_string(),
            );
        }
    }

    pub(crate) fn get_selected_items(&self) -> Vec<&ClipItem> {
        self.selected_slots
            .iter()
            .filter_map(|slot| self.state.get(*slot))
            .collect()
    }

    pub(crate) fn filtered_actions(&self) -> Vec<PaletteAction> {
        let q = self.search_query.to_lowercase();
        let mut actions = Vec::new();

        // 1. Built-in ops
        let items = self.get_selected_items();
        if !self.state_loaded {
            return actions;
        }
        let ops = self
            .palette_ops
            .as_ref()
            .filter(|(key, _)| key.matches(self))
            .map(|(_, discovery)| discovery.operations.as_slice())
            .unwrap_or_default();
        for op in ops {
            if q.is_empty()
                || op.name.to_lowercase().contains(&q)
                || op.label.to_lowercase().contains(&q)
                || op.description.to_lowercase().contains(&q)
                || op.category.to_lowercase().contains(&q)
            {
                actions.push(PaletteAction::Op(op.clone()));
            }
        }

        // 2. Discovered Recipes
        for r in &self.recipes {
            if !r.is_applicable(&items) {
                continue;
            }
            if q.is_empty()
                || r.name.to_lowercase().contains(&q)
                || r.description.to_lowercase().contains(&q)
                || r.tags.iter().any(|t| t.to_lowercase().contains(&q))
                || q.starts_with('/')
            {
                actions.push(PaletteAction::Recipe(r.clone()));
            }
        }

        actions
    }

    pub(crate) fn execute_current_action(&mut self, ctx: &egui::Context) {
        self.dispatch_current_action(|app, request| {
            app.submit_daemon_mutation(request, DaemonMutationKind::Action);
        });
        ctx.request_repaint();
    }

    pub(crate) fn dispatch_current_action(&mut self, dispatch: impl FnOnce(&mut Self, IpcRequest)) {
        if self.daemon_mutation.is_some() {
            return;
        }
        let actions = self.filtered_actions();
        if let Some(act) = actions.get(self.selected_action_index) {
            match act {
                PaletteAction::Op(op) => {
                    if op.name == "diff" {
                        self.open_diff_viewer();
                        return;
                    }
                    if op.name == "binary-diff" {
                        self.open_binary_diff_viewer();
                        return;
                    }

                    let req = IpcRequest::ExecuteOp {
                        op_name: op.name.to_string(),
                        secondary_slot: None,
                        selected_slots: Some(self.selected_slots.clone()),
                        separator: None,
                    };
                    dispatch(self, req);
                }
                PaletteAction::Recipe(r) => {
                    if let Some((msg, def)) = recipe_needs_prompt(r, &self.state) {
                        self.in_app_prompt = Some(InAppPromptState {
                            recipe_name: r.name.clone(),
                            message: msg,
                            input_text: def,
                            first_frame: true,
                        });
                    } else {
                        let req = IpcRequest::ExecuteRecipe {
                            recipe_name: r.name.clone(),
                        };
                        dispatch(self, req);
                    }
                }
            }
        }
    }

    pub(crate) fn apply_action_response(
        &mut self,
        ctx: &egui::Context,
        response: Result<IpcResponse, String>,
        close_on_success: bool,
    ) -> bool {
        match response.and_then(super::daemon_actions::action_result) {
            Ok(()) => {
                if close_on_success
                    && !self
                        .rolling_audio_strip
                        .as_ref()
                        .is_some_and(|strip| strip.copy_pending())
                {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                true
            }
            Err(error) => {
                self.set_status_message(format!("Error: {error}"));
                false
            }
        }
    }
}
