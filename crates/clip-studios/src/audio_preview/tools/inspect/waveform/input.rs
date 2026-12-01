//! Waveform pointer gestures, navigation, and playback transitions.

use super::*;

impl AudioPreviewState {
    pub(super) fn interact_waveform(
        &mut self,
        ui: &mut egui::Ui,
        response: &egui::Response,
        canvas: WaveformCanvas,
        channel_header_hovered: bool,
    ) {
        self.waveform_wheel(ui, response, canvas, channel_header_hovered);
        self.waveform_secondary(ui, response, canvas, channel_header_hovered);
        if response.drag_started() && !channel_header_hovered {
            self.begin_waveform_drag(ui, response, canvas);
        } else if response.dragged() {
            self.update_waveform_drag(ui, response, canvas);
        } else if response.drag_stopped() {
            self.finish_waveform_drag();
        } else if response.middle_clicked() {
            self.waveform_middle_click(ui, response, canvas);
        } else if response.secondary_clicked() {
            self.waveform_shift_right_click(ui, response, canvas);
        } else if response.clicked_by(egui::PointerButton::Primary) && !channel_header_hovered {
            self.waveform_click(response, canvas);
        } else if !channel_header_hovered && response.double_clicked() {
            self.waveform_double_click();
        }
    }

    fn waveform_wheel(
        &mut self,
        ui: &mut egui::Ui,
        response: &egui::Response,
        canvas: WaveformCanvas,
        channel_header_hovered: bool,
    ) {
        let WaveformCanvas {
            wave_rect,
            spec_rect,
            ..
        } = canvas;
        if response.hovered() && !channel_header_hovered {
            if let Some(pos) = response.hover_pos()
                && self.near_waveform_handle(canvas, pos.x, 10.0)
            {
                ui.output_mut(|output| output.cursor_icon = egui::CursorIcon::ResizeHorizontal);
            }

            // Read raw_scroll_delta directly to avoid smooth_scroll_delta momentum lingering over multiple frames
            let raw_scroll = clip_ui::ui_ext::wheel_delta(ui.ctx());
            let combined_scroll = raw_scroll.x + raw_scroll.y;
            // egui-winit emits Ctrl+wheel as MouseWheel + Zoom, not Scroll, so it never
            // appears in raw_scroll_delta. Read the raw wheel event for this gesture.
            let control_scroll =
                ui.input(|i| control_wheel_delta(&i.raw.events, response.rect.height()));

            let crossfade_handled =
                self.handle_crossfade_scroll(ui, response, control_scroll, wave_rect, spec_rect);
            if !crossfade_handled {
                if ui.input(|i| i.modifiers.shift) && combined_scroll.abs() > 0.1 {
                    // egui-winit turns Shift+wheel into horizontal Scroll events.
                    let shifted_scroll = combined_scroll;
                    let hover_pos = response.hover_pos();
                    let effect =
                        hover_pos.and_then(|pos| effect_at_position(pos, wave_rect, spec_rect));
                    let hovered_time = hover_pos.filter(|_| effect.is_some()).map(|pos| {
                        canvas.time_at(pos.x, self.view_start_sec, self.view_duration_sec)
                    });
                    let has_selected_region =
                        hovered_time.is_some_and(|time| self.focus_region_at_time(time));
                    if has_selected_region {
                        let steps = (shifted_scroll / 50.0).clamp(-4.0, 4.0);
                        let edit_time = Instant::now();
                        match effect {
                            Some(CanvasEffect::Gain) => {
                                self.adjust_active_region_gain(steps, edit_time)
                            }
                            Some(CanvasEffect::LowPass) => self.adjust_active_region_filter(
                                SpectrumFilterKind::LowPass,
                                steps,
                                edit_time,
                            ),
                            Some(CanvasEffect::HighPass) => self.adjust_active_region_filter(
                                SpectrumFilterKind::HighPass,
                                steps,
                                edit_time,
                            ),
                            None => {}
                        }
                        // The enclosing stem ScrollArea runs after this child UI.
                        ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
                        ui.ctx().request_repaint();
                    } else {
                        // Shift+Wheel pans horizontally when no region is active.
                        let dt = -(shifted_scroll / 50.0) * self.view_duration_sec * 0.12;
                        self.pan(dt);
                    }
                } else if raw_scroll.y.abs() > 0.1 {
                    // Consistent, fine-grained exponential zoom curve:
                    // Standard step is ~5.5% per wheel notch (50 pt in egui-winit).
                    // Holding Ctrl or Alt enables ultra-fine zoom (~2.5% per notch).
                    let is_fine = ui.input(|i| i.modifiers.alt || i.modifiers.ctrl);
                    let step_ratio: f32 = if is_fine { 1.025 } else { 1.055 };
                    let steps = (raw_scroll.y / 50.0).clamp(-4.0, 4.0);
                    let factor = step_ratio.powf(-steps);

                    let anchor = if let Some(pos) = response.hover_pos() {
                        canvas
                            .time_at(pos.x, self.view_start_sec, self.view_duration_sec)
                            .clamp(0.0, self.duration_sec)
                    } else {
                        self.current_time_sec
                    };
                    self.zoom(factor, anchor);
                } else if raw_scroll.x.abs() > 0.1 {
                    // Horizontal wheel pans horizontally
                    let dt = -(raw_scroll.x / 50.0) * self.view_duration_sec * 0.12;
                    self.pan(dt);
                }
            }
        }
    }

    fn waveform_secondary(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        canvas: WaveformCanvas,
        channel_header_hovered: bool,
    ) {
        let is_secondary_down = ui.input(|i| i.pointer.button_down(egui::PointerButton::Secondary));
        let is_secondary_pressed =
            ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Secondary));
        let is_secondary_released =
            ui.input(|i| i.pointer.button_released(egui::PointerButton::Secondary));
        let shift_down = ui.input(|i| i.modifiers.shift);
        let now = ui.input(|i| i.time);

        if is_secondary_pressed && !shift_down && !channel_header_hovered {
            self.begin_waveform_preview(ui, response, canvas);
        }

        // Advance right-click hold-to-loop
        if let Some(ref mut hold) = self.right_click_hold {
            ui.ctx().request_repaint();
            if is_secondary_down
                && !hold.started_looping
                && hold.start_instant.elapsed() >= crate::audio_preview::RIGHT_CLICK_HOLD_TIMEOUT
            {
                hold.started_looping = true;
                if let Some(idx) = hold.slice_index {
                    self.active_multi_index = Some(idx);
                }
                let (s, e) = hold.target_range;
                self.play_slice_preview_loop(s, e);
                self.status_toast = Some((
                    crate::ui_ext::StatusMessage::new(
                        crate::icons::Icon::Repeat,
                        format!(
                            "Looping slice ({:02}:{:04.1} - {:02}:{:04.1}) [Hold]",
                            (s / 60.0) as u32,
                            s % 60.0,
                            (e / 60.0) as u32,
                            e % 60.0
                        ),
                    ),
                    now,
                ));
            }
        }

        if (is_secondary_released || !is_secondary_down)
            && let Some(hold) = self.right_click_hold.take()
        {
            self.finish_waveform_preview(hold, now);
        }

        if ui.input(|i| i.key_pressed(egui::Key::Escape))
            && let Some(hold) = self.right_click_hold.take()
            && hold.started_looping
        {
            self.stop();
        }
    }

    fn begin_waveform_preview(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        canvas: WaveformCanvas,
    ) {
        let pointer = ui
            .input(|input| input.pointer.interact_pos())
            .or_else(|| response.interact_pointer_pos())
            .or_else(|| response.hover_pos());
        let Some(pos) =
            pointer.filter(|pos| canvas.rect.contains(*pos) && pos.y > canvas.ruler_rect.max.y)
        else {
            return;
        };
        let time = canvas
            .time_at(pos.x, self.view_start_sec, self.view_duration_sec)
            .clamp(0.0, self.duration_sec);
        let selected = match self.selection_mode {
            SelectionMode::Multi => self
                .multi_selections
                .iter()
                .enumerate()
                .find(|(_, (start, end))| time >= *start && time <= *end)
                .map(|(index, &(start, end))| (Some(index), start, end))
                .or_else(|| {
                    self.active_multi_index.and_then(|index| {
                        self.multi_selections
                            .get(index)
                            .map(|&(start, end)| (Some(index), start, end))
                    })
                }),
            SelectionMode::Single => self
                .selection
                .map(|(start, end)| (None, start.min(end), start.max(end))),
        };
        if let Some((slice_index, start, end)) = selected {
            self.right_click_hold = Some(RightClickHoldState {
                start_instant: Instant::now(),
                target_range: (start, end),
                slice_index,
                started_looping: false,
            });
        }
    }

    fn finish_waveform_preview(&mut self, hold: RightClickHoldState, now: f64) {
        if hold.started_looping {
            self.pause();
            self.status_toast = Some((
                crate::ui_ext::StatusMessage::new(
                    crate::icons::Icon::Stop,
                    "Stopped loop preview".to_string(),
                ),
                now,
            ));
        } else {
            if let Some(idx) = hold.slice_index {
                self.active_multi_index = Some(idx);
            }
            let (s, e) = hold.target_range;
            if self.loop_selection {
                self.play_slice_preview_loop(s, e);
                self.status_toast = Some((
                    crate::ui_ext::StatusMessage::new(
                        crate::icons::Icon::Repeat,
                        format!(
                            "Looping slice ({:02}:{:04.1} - {:02}:{:04.1})",
                            (s / 60.0) as u32,
                            s % 60.0,
                            (e / 60.0) as u32,
                            e % 60.0
                        ),
                    ),
                    now,
                ));
            } else {
                self.play_slice_preview(s, e);
                self.status_toast = Some((
                    crate::ui_ext::StatusMessage::new(
                        crate::icons::Icon::Play,
                        format!(
                            "Previewing slice ({:02}:{:04.1} - {:02}:{:04.1})",
                            (s / 60.0) as u32,
                            s % 60.0,
                            (e / 60.0) as u32,
                            e % 60.0
                        ),
                    ),
                    now,
                ));
            }
        }
    }

    fn begin_waveform_drag(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        canvas: WaveformCanvas,
    ) {
        let WaveformCanvas {
            ruler_rect,
            scroll_rect,
            ..
        } = canvas;
        let is_middle = ui.input(|input| input.pointer.button_down(egui::PointerButton::Middle));
        let is_primary = ui.input(|input| input.pointer.button_down(egui::PointerButton::Primary));
        let Some(mouse_pos) = response.interact_pointer_pos() else {
            return;
        };
        if is_middle {
            self.active_drag = Some(DragAction::PanMiddle {
                start_x: mouse_pos.x,
                initial_start_sec: self.view_start_sec,
            });
            return;
        }
        if !is_primary {
            return;
        }
        if scroll_rect.contains(mouse_pos) {
            self.active_drag = Some(DragAction::PanScrollbar {
                start_x: mouse_pos.x,
                initial_start_sec: self.view_start_sec,
            });
            return;
        }
        let mouse_t = canvas
            .time_at(mouse_pos.x, self.view_start_sec, self.view_duration_sec)
            .clamp(0.0, self.duration_sec);
        if mouse_pos.y <= ruler_rect.max.y {
            self.active_drag = Some(DragAction::ScrubRuler);
            self.seek_to(mouse_t);
            return;
        }
        match self.selection_mode {
            SelectionMode::Single => self.drag_single_waveform_region(canvas, mouse_pos.x, mouse_t),
            SelectionMode::Multi => self.drag_multi_waveform_region(canvas, mouse_pos.x, mouse_t),
        }
    }

    fn drag_single_waveform_region(&mut self, canvas: WaveformCanvas, x: f32, time: f32) {
        if let Some((start, end)) = self.selection
            && let Some(left) = self.waveform_handle(canvas, x, (start, end), 10.0)
        {
            self.active_drag = Some(if left {
                DragAction::DragLeftHandle { other_anchor: end }
            } else {
                DragAction::DragRightHandle {
                    other_anchor: start,
                }
            });
            return;
        }
        self.active_drag = Some(DragAction::CreateSelection {
            start_time: time,
            start_pos_x: x,
            has_moved: false,
        });
        self.seek_to(time);
    }

    fn drag_multi_waveform_region(&mut self, canvas: WaveformCanvas, x: f32, time: f32) {
        for (index, &(start, end)) in self.multi_selections.iter().enumerate() {
            if let Some(left) = self.waveform_handle(canvas, x, (start, end), 10.0) {
                self.active_drag = Some(if left {
                    DragAction::DragMultiLeftHandle {
                        index,
                        other_anchor: end,
                    }
                } else {
                    DragAction::DragMultiRightHandle {
                        index,
                        other_anchor: start,
                    }
                });
                self.active_multi_index = Some(index);
                return;
            }
        }
        if let Some(index) = self
            .multi_selections
            .iter()
            .position(|&(start, end)| time >= start && time <= end)
        {
            self.active_multi_index = Some(index);
            return;
        }
        let index = self.multi_selections.len();
        self.multi_selections.push((time, time));
        self.region_gain_db.resize(self.multi_selections.len(), 0.0);
        self.region_crossfade_sec
            .resize(self.multi_selections.len(), 0.0);
        self.region_low_pass_hz
            .resize(self.multi_selections.len(), None);
        self.region_high_pass_hz
            .resize(self.multi_selections.len(), None);
        self.active_multi_index = Some(index);
        self.active_drag = Some(DragAction::CreateMultiSelection {
            start_time: time,
            start_pos_x: x,
            has_moved: false,
            index,
        });
        self.seek_to(time);
    }

    fn update_waveform_drag(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        canvas: WaveformCanvas,
    ) {
        let WaveformCanvas {
            scroll_rect,
            track_width,
            ..
        } = canvas;
        if let Some(mut drag) = self.active_drag
            && let Some(mouse_pos) = response.interact_pointer_pos()
        {
            let cur_t = canvas
                .time_at(mouse_pos.x, self.view_start_sec, self.view_duration_sec)
                .clamp(0.0, self.duration_sec);
            let bypass = ui.input(|i| i.modifiers.shift || i.modifiers.ctrl || i.modifiers.command);
            match drag {
                DragAction::PanMiddle {
                    start_x,
                    initial_start_sec,
                } => {
                    let dx = mouse_pos.x - start_x;
                    let dt = (dx / track_width) * self.view_duration_sec;
                    let max_start = (self.duration_sec - self.view_duration_sec).max(0.0);
                    self.view_start_sec = (initial_start_sec - dt).clamp(0.0, max_start);
                    ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::Grabbing);
                }
                DragAction::ScrubRuler => {
                    self.seek_to(cur_t);
                }
                DragAction::PanScrollbar {
                    start_x,
                    initial_start_sec,
                } => {
                    let dx = mouse_pos.x - start_x;
                    let dt = (dx / scroll_rect.width()) * self.duration_sec;
                    let max_start = (self.duration_sec - self.view_duration_sec).max(0.0);
                    self.view_start_sec = (initial_start_sec + dt).clamp(0.0, max_start);
                }
                DragAction::DragLeftHandle { other_anchor }
                | DragAction::DragRightHandle { other_anchor } => {
                    ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::ResizeHorizontal);
                    let snapped_t = self.snap_time(cur_t, bypass);
                    let t1 = snapped_t.min(other_anchor);
                    let t2 = snapped_t.max(other_anchor);
                    self.selection = Some((t1, t2));
                    self.seek_to(snapped_t);
                }
                DragAction::CreateSelection {
                    start_time,
                    start_pos_x,
                    ref mut has_moved,
                } => {
                    let dx = (mouse_pos.x - start_pos_x).abs();
                    if *has_moved || dx >= 2.0 {
                        if !*has_moved {
                            self.clear_single_region_effects();
                        }
                        *has_moved = true;
                        let s_snapped = self.snap_time(start_time, bypass);
                        let cur_snapped = self.snap_time(cur_t, bypass);
                        let t1 = s_snapped.min(cur_snapped);
                        let t2 = s_snapped.max(cur_snapped);
                        self.selection = Some((t1, t2));
                        self.seek_to(cur_snapped);
                    }
                    self.active_drag = Some(drag);
                }
                DragAction::DragMultiLeftHandle {
                    index,
                    other_anchor,
                }
                | DragAction::DragMultiRightHandle {
                    index,
                    other_anchor,
                } => {
                    ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::ResizeHorizontal);
                    if index < self.multi_selections.len() {
                        let snapped_t = self.snap_time(cur_t, bypass);
                        let t1 = snapped_t.min(other_anchor);
                        let t2 = snapped_t.max(other_anchor);
                        self.multi_selections[index] = (t1, t2);
                        self.seek_to(snapped_t);
                    }
                }
                DragAction::CreateMultiSelection {
                    start_time,
                    start_pos_x,
                    ref mut has_moved,
                    index,
                } => {
                    let dx = (mouse_pos.x - start_pos_x).abs();
                    if *has_moved || dx >= 2.0 {
                        *has_moved = true;
                        let s_snapped = self.snap_time(start_time, bypass);
                        let cur_snapped = self.snap_time(cur_t, bypass);
                        let t1 = s_snapped.min(cur_snapped);
                        let t2 = s_snapped.max(cur_snapped);
                        if index < self.multi_selections.len() {
                            self.multi_selections[index] = (t1, t2);
                        }
                        self.seek_to(cur_snapped);
                    }
                    self.active_drag = Some(drag);
                }
            }
        }
    }

    fn finish_waveform_drag(&mut self) {
        if let Some(drag) = self.active_drag {
            match drag {
                DragAction::CreateSelection { has_moved, .. } => {
                    if !has_moved {
                        self.selection = None;
                        self.clear_single_region_effects();
                    }
                }
                DragAction::CreateMultiSelection {
                    has_moved, index, ..
                } => {
                    if !has_moved {
                        self.remove_multi_region(index);
                    } else if index < self.multi_selections.len() {
                        let (s, e) = self.multi_selections[index];
                        let (s_fix, e_fix) = (s.min(e), s.max(e));
                        self.multi_selections[index] = (s_fix, e_fix);
                        self.sort_multi_regions();
                        self.active_multi_index = self
                            .multi_selections
                            .iter()
                            .position(|r| *r == (s_fix, e_fix));
                    }
                }
                _ => {}
            }
        }
        self.active_drag = None;
    }

    fn waveform_middle_click(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        canvas: WaveformCanvas,
    ) {
        let WaveformCanvas {
            wave_rect,
            spec_rect,
            ..
        } = canvas;
        if let Some(pos) = response
            .interact_pointer_pos()
            .filter(|pos| effect_at_position(*pos, wave_rect, spec_rect).is_some())
        {
            let time = canvas
                .time_at(pos.x, self.view_start_sec, self.view_duration_sec)
                .clamp(0.0, self.duration_sec);
            if self.focus_region_at_time(time) {
                let changed = self.reset_canvas_effect(
                    effect_at_position(pos, wave_rect, spec_rect),
                    ui.input(|i| i.modifiers.ctrl),
                );
                if changed {
                    ui.ctx().request_repaint();
                }
            }
        }
    }

    fn waveform_shift_right_click(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        canvas: WaveformCanvas,
    ) {
        let now = ui.input(|input| input.time);
        // Shift+Right-click removes/clears selected slice
        if let Some(pos) = response.interact_pointer_pos() {
            let clicked_t = canvas
                .time_at(pos.x, self.view_start_sec, self.view_duration_sec)
                .clamp(0.0, self.duration_sec);
            let shift_down = ui.input(|i| i.modifiers.shift);

            if shift_down {
                match self.selection_mode {
                    SelectionMode::Multi => {
                        let clicked_slice = self
                            .multi_selections
                            .iter()
                            .enumerate()
                            .find(|(_, (s, e))| clicked_t >= *s && clicked_t <= *e)
                            .map(|(idx, &(s, e))| (idx, s, e));

                        if let Some((idx, _, _)) = clicked_slice {
                            self.remove_multi_region(idx);
                            self.status_toast =
                                Some((format!("Removed slice #{}", idx + 1).into(), now));
                        }
                    }
                    SelectionMode::Single => {
                        if let Some((s, e)) = self.selection {
                            let (s_min, s_max) = (s.min(e), s.max(e));
                            let is_inside = clicked_t >= s_min && clicked_t <= s_max;
                            if is_inside {
                                self.selection = None;
                                self.clear_single_region_effects();
                                self.status_toast = Some(("Cleared selection".into(), now));
                            }
                        }
                    }
                }
            }
        }
    }

    fn waveform_click(&mut self, response: &egui::Response, canvas: WaveformCanvas) {
        let WaveformCanvas {
            ruler_rect,
            scroll_rect,
            ..
        } = canvas;
        if let Some(pos) = response.interact_pointer_pos() {
            if scroll_rect.contains(pos) {
                let ratio = (pos.x - scroll_rect.min.x) / scroll_rect.width();
                let target_start = ratio * self.duration_sec - self.view_duration_sec * 0.5;
                let max_start = (self.duration_sec - self.view_duration_sec).max(0.0);
                self.view_start_sec = target_start.clamp(0.0, max_start);
            } else {
                let clicked_t = canvas
                    .time_at(pos.x, self.view_start_sec, self.view_duration_sec)
                    .clamp(0.0, self.duration_sec);
                let is_in_ruler = pos.y <= ruler_rect.max.y;
                if !is_in_ruler {
                    match self.selection_mode {
                        SelectionMode::Single => {
                            self.selection = None;
                            self.clear_single_region_effects();
                        }
                        SelectionMode::Multi => {
                            if let Some(idx) = self
                                .multi_selections
                                .iter()
                                .position(|(s, e)| clicked_t >= *s && clicked_t <= *e)
                            {
                                self.active_multi_index = Some(idx);
                            } else {
                                self.active_multi_index = None;
                            }
                        }
                    }
                }
                self.seek_to(clicked_t);
            }
        }
    }

    fn waveform_double_click(&mut self) {
        match self.selection_mode {
            SelectionMode::Single => {
                if self.selection.is_some() {
                    self.selection = None;
                    self.clear_single_region_effects();
                } else {
                    self.selection = Some((0.0, self.duration_sec));
                    self.clear_single_region_effects();
                }
            }
            SelectionMode::Multi => {
                if self.multi_selections.is_empty() {
                    self.multi_selections.push((0.0, self.duration_sec));
                    self.region_gain_db = vec![0.0];
                    self.region_crossfade_sec = vec![0.0];
                    self.region_low_pass_hz = vec![None];
                    self.region_high_pass_hz = vec![None];
                    self.active_multi_index = Some(0);
                } else {
                    self.clear_multi_regions();
                }
            }
        }
    }
}
