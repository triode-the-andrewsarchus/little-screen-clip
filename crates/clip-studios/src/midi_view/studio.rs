use super::*;

impl MidiViewerState {
    pub fn tick(&mut self, ctx: &egui::Context) {
        let now = crate::ui_ext::feedback_time();
        self.poll_export(now, ctx);
        self.update_playback();
        if self.is_playing {
            ctx.request_repaint();
        } else if self.is_synthesizing {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    pub fn render_ui(
        &mut self,
        ui: &mut egui::Ui,
        palette: &little_clip_core::palette::AppPalette,
        close: &mut bool,
    ) {
        self.render_ui_with_copy_dispatch(ui, palette, close, |state, now| {
            state.copy_selection(now);
        });
    }

    pub(super) fn render_ui_with_copy_dispatch(
        &mut self,
        ui: &mut egui::Ui,
        palette: &little_clip_core::palette::AppPalette,
        close: &mut bool,
        mut copy_dispatch: impl FnMut(&mut Self, f64),
    ) {
        let now = crate::ui_ext::feedback_time();
        // 1. Hook up Escape key: clear selection first, or close if no selection
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            if self.selected_region.is_some() {
                self.selected_region = None;
                self.play_stop_time = None;
            } else {
                self.stop();
                *close = !self.export_pending();
                if self.export_pending() {
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    ui.ctx().request_repaint_after(Duration::from_millis(50));
                } else {
                    return;
                }
            }
        }

        // Handle Space key for Play/Pause
        if ui.input(|i| i.key_pressed(egui::Key::Space)) {
            match midi_space_action(self.is_playing) {
                MidiSpaceAction::Pause => self.pause(),
                MidiSpaceAction::Play => self.play_selection(),
            }
        }

        // Handle copy shortcut (Ctrl+C / Cmd+C / egui::Event::Copy)
        let copy_requested = ui.input(|i| {
            i.events.iter().any(|e| matches!(e, egui::Event::Copy))
                || ((i.modifiers.command || i.modifiers.ctrl) && i.key_pressed(egui::Key::C))
        });
        if copy_requested {
            copy_dispatch(self, now);
        }

        // Handle + / - for keyboard zoom
        if ui.input(|i| i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals)) {
            self.zoom(0.8, self.playhead_sec);
        }
        if ui.input(|i| i.key_pressed(egui::Key::Minus)) {
            self.zoom(1.25, self.playhead_sec);
        }

        let bg = crate::hex_to_c32(&palette.colors.canvas);
        let b_low = crate::hex_to_c32(&palette.colors.surface_recessed);
        let b_med = crate::hex_to_c32(&palette.colors.surface_panel);
        let f_high = crate::hex_to_c32(&palette.colors.text_primary);
        let _f_med = crate::hex_to_c32(&palette.colors.text_secondary);
        let f_low = crate::hex_to_c32(&palette.colors.text_muted);
        let accent = crate::hex_to_c32(&palette.harmonies.base);
        let playhead_color = crate::hex_to_c32(&palette.harmonies.complementary);
        let pause_color = crate::hex_to_c32(&palette.harmonies.warm_attention);

        egui::Frame::NONE
            .fill(bg)
            .show(ui, |ui| {
                let total_notes = self.data.total_notes;
                let duration_sec = self.data.duration_sec;
                let bpm = self.data.bpm;
                let track_count = self.data.track_count;
                let playhead_sec = self.playhead_sec;
                let is_playing = self.is_playing;
                let zoom_pct = ((duration_sec / self.view_duration_sec.max(0.01)) * 100.0).round() as u32;

                let mut play_clicked = false;
                let mut pause_clicked = false;
                let mut stop_clicked = false;
                let mut copy_clicked = false;
                let mut clear_sel_clicked = false;
                let mut clear_solo_clicked = false;
                let mut toggled_solo_track = None;
                let mut zoom_action = None;

                let info_text = format!(
                    "{} notes • {:.1}s • {:.0} BPM • {} tracks",
                    total_notes, duration_sec, bpm, track_count
                );

                let mut shell = StudioShell::new(&self.title, Icon::Midi, palette, close)
                    .with_badge(info_text, None)
                    .with_escape_hatch(EscapeHatch::primary(
                        "MuseScore",
                        "mscore",
                        "Open MIDI composition in MuseScore",
                    ).with_icon(Icon::Midi))
                    .with_footer_hints("Click grid: Seek | Drag: Select region | [Ctrl+C]: Copy slice | Space: Play | Esc: Clear/Close");

                if let Some((s, e)) = self.selected_region {
                    let min_s = s.min(e);
                    let max_s = s.max(e);
                    let solo_suffix = if let Some(st) = self.solo_track {
                        let name = self.data.track_names.get(st).map(|s| s.as_str()).unwrap_or("Track");
                        format!(" • Solo: {name}")
                    } else {
                        String::new()
                    };
                    shell = shell.with_footer_readout(format!(
                        "Selection: {:.2}s - {:.2}s ({:.2}s{}) • [Ctrl+C] Copy • [Space] Play • [Esc] Clear",
                        min_s,
                        max_s,
                        max_s - min_s,
                        solo_suffix
                    ));
                } else if let Some(ref note) = self.hovered_note {
                    shell = shell.with_footer_readout(format!(
                        "Note: {} (MIDI {}) • Velocity: {} • Time: {:.2}s",
                        note.full_name(),
                        note.key,
                        note.velocity,
                        note.start_sec
                    ));
                }

                let zoom_in_header = ui.available_width() >= 760.0;
                let clicked_hatch = shell.render_header(ui, |ui| {
                    if zoom_in_header {
                        zoom_action = ui_ext::zoom_control_bar(ui, zoom_pct, palette);
                    }
                });
                if let Some(0) = clicked_hatch {
                    if let Some(ref p) = self.path {
                        EscapeHatchLauncher::launch("MuseScore", "mscore", p, &mut self.status_toast, now);
                    } else {
                        self.status_toast.set("No on-disk file path for this MIDI stream", now);
                    }
                }

                ui.add_space(crate::ui_ext::SPACE_XS);

                // Zone 2: Transport & Zoom Bar
                egui::Frame::NONE
                    .fill(b_low)
                    .stroke(Stroke::new(1.0_f32, b_med))
                    .inner_margin(egui::Margin::from(
                        egui::vec2(crate::ui_ext::PANEL_INSET,
                        crate::ui_ext::CONTROL_GROUP_INSET_Y),
                    ))
                    .show(ui, |ui| {
                        // Keep every transport and zoom action visible on compact popup widths.
                        // The wrapped layout preserves the one-click controls while allowing the
                        // rightmost zoom group to continue on the next row when needed.
                        ui.horizontal_wrapped(|ui| {
                            let play_width = crate::ui_ext::equal_button_width(
                                ui,
                                &["Play [Space]", "Pause [Space]", "Synthesizing…"],
                                true,
                            );
                            // Transport controls
                            if is_playing {
                                let pause_btn = clip_ui::buttons::ButtonRole::Primary
                                    .button_with_icon(Some(Icon::Pause), "Pause [Space]", palette)
                                    .min_size(egui::Vec2::new(
                                        play_width,
                                        crate::ui_ext::CONTROL_HEIGHT,
                                    ));
                                if ui.add(pause_btn).clicked() {
                                    pause_clicked = true;
                                }
                            } else {
                                let play_label = if self.is_synthesizing {
                                    "Synthesizing…"
                                } else {
                                    "Play [Space]"
                                };
                                let play_btn = clip_ui::buttons::ButtonRole::Primary
                                    .button_with_icon(
                                        Some(if self.is_synthesizing {
                                            Icon::Hourglass
                                        } else {
                                            Icon::Play
                                        }),
                                        play_label,
                                        palette,
                                    )
                                    .min_size(egui::Vec2::new(
                                        play_width,
                                        crate::ui_ext::CONTROL_HEIGHT,
                                    ));
                                if ui.add(play_btn).clicked() {
                                    play_clicked = true;
                                }
                            }

                            let stop_btn = clip_ui::buttons::ButtonRole::Secondary
                                .button_with_icon(Some(Icon::Stop), "Stop", palette);
                            if ui.add(stop_btn).clicked() {
                                stop_clicked = true;
                            }

                            ui.add_space(crate::ui_ext::SPACE_SM);
                            let time_text = format!("{:.1}s / {:.1}s", playhead_sec, duration_sec);
                            let max_time_text =
                                format!("{:.1}s / {:.1}s", duration_sec, duration_sec);
                            let time_font =
                                egui::FontId::monospace(crate::ui_ext::BODY_FONT_SIZE);
                            let time_width = ui.fonts_mut(|fonts| {
                                fonts
                                    .layout_no_wrap(max_time_text, time_font.clone(), accent)
                                    .size()
                                    .x
                                    + 4.0
                            });
                            ui.allocate_ui_with_layout(
                                egui::Vec2::new(time_width, crate::ui_ext::CONTROL_HEIGHT),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        egui::RichText::new(time_text)
                                            .font(time_font)
                                            .strong()
                                            .color(accent),
                                    );
                                },
                            );

                            ui.add_space(crate::ui_ext::SPACE_SM);

                            // Copy selection button
                            let has_sel = match self.selected_region {
                                Some((s, e)) => (e - s).abs() > 0.05,
                                None => false,
                            };
                            let copy_label = match (has_sel, self.solo_track) {
                                (true, Some(st)) => {
                                    let tname = self
                                        .data
                                        .track_names
                                        .get(st)
                                        .map(|s| s.as_str())
                                        .unwrap_or("Track");
                                    format!("Copy Solo Slice ({tname}) [Ctrl+C]")
                                }
                                (true, None) => "Copy Slice [Ctrl+C]".to_string(),
                                (false, Some(st)) => {
                                    let tname = self
                                        .data
                                        .track_names
                                        .get(st)
                                        .map(|s| s.as_str())
                                        .unwrap_or("Track");
                                    format!("Copy Solo ({tname}) [Ctrl+C]")
                                }
                                (false, None) => "Copy MIDI [Ctrl+C]".to_string(),
                            };
                            let copy_min_width = if self.solo_track.is_some() {
                                crate::ui_ext::equal_button_width(
                                    ui,
                                    &[
                                        "Copy MIDI [Ctrl+C]",
                                        "Copy Slice [Ctrl+C]",
                                        copy_label.as_str(),
                                    ],
                                    true,
                                )
                            } else {
                                crate::ui_ext::equal_button_width(
                                    ui,
                                    &["Copy MIDI [Ctrl+C]", "Copy Slice [Ctrl+C]"],
                                    true,
                                )
                            };
                            let copy_btn = clip_ui::buttons::ButtonRole::Secondary
                                .button_with_icon(Some(Icon::Copy), copy_label, palette)
                                .min_size(egui::Vec2::new(
                                    copy_min_width,
                                    crate::ui_ext::CONTROL_HEIGHT,
                                ));
                            if ui
                                .add(copy_btn)
                                .on_hover_text(
                                    "Export selected region (or full score) as .mid to Left Hand & clipboard",
                                )
                                .clicked()
                            {
                                copy_clicked = true;
                            }

                            if let Some((s, e)) = self.selected_region
                                && (e - s).abs() > 0.05 {
                                    ui.add_space(crate::ui_ext::SPACE_XS);
                                    let min_s = s.min(e);
                                    let max_s = s.max(e);
                                    ui.label(
                                        egui::RichText::new(format!("Sel: {:.2}s - {:.2}s", min_s, max_s))
                                            .size(crate::ui_ext::BODY_FONT_SIZE)
                                            .strong()
                                            .color(accent),
                                    );
                                    let x_btn = clip_ui::buttons::ButtonRole::Secondary.button_with_icon(Some(Icon::Close), "", palette)
                                        .min_size(egui::Vec2::splat(crate::ui_ext::CONTROL_HEIGHT));
                                    if ui.add(x_btn).on_hover_text("Clear selection [Esc]").clicked() {
                                        clear_sel_clicked = true;
                                    }
                                }

                            if !zoom_in_header {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        zoom_action =
                                            ui_ext::zoom_control_bar(ui, zoom_pct, palette);
                                    },
                                );
                            }
                        });
                    });

                if shell.is_closed() {
                    self.stop();
                }
                if play_clicked {
                    self.play_selection();
                }
                if pause_clicked {
                    self.pause();
                }
                if stop_clicked {
                    self.stop();
                }
                if copy_clicked {
                    copy_dispatch(self, now);
                }
                if clear_sel_clicked {
                    self.selected_region = None;
                    self.play_stop_time = None;
                }
                if let Some(action) = zoom_action {
                    match action {
                        ZoomAction::ZoomIn => self.zoom(0.8, self.playhead_sec),
                        ZoomAction::ZoomOut => self.zoom(1.25, self.playhead_sec),
                        ZoomAction::Fit => self.reset_zoom(),
                    }
                }

                // 2. Track Legend (if multi-track)
                if self.data.track_count > 1 {
                    ui.add_space(crate::ui_ext::SPACE_XS);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new("Tracks:")
                                .size(crate::ui_ext::BODY_FONT_SIZE)
                                .strong()
                                .color(f_low),
                        );
                        let all_tracks_selected = self.solo_track.is_none();
                        let all_btn = egui::Button::new(
                            egui::RichText::new("All Tracks")
                                .size(crate::ui_ext::BODY_FONT_SIZE)
                                .strong()
                                .color(if all_tracks_selected { bg } else { f_high }),
                        )
                        .fill(if all_tracks_selected { pause_color } else { b_med })
                        .min_size(egui::Vec2::new(0.0, crate::ui_ext::CONTROL_HEIGHT));
                        if ui.add(all_btn).on_hover_text("Clear solo and show/copy all tracks").clicked() {
                            clear_solo_clicked = true;
                        }
                        ui.add_space(crate::ui_ext::SPACE_XS);
                        for t_idx in 0..self.data.track_count {
                            let note_count = self.data.notes.iter().filter(|n| n.track == t_idx).count();
                            if note_count == 0 {
                                continue;
                            }
                            let first_note = self.data.notes.iter().find(|n| n.track == t_idx);
                            let channel = first_note.map(|n| n.channel).unwrap_or(0);
                            let t_color = get_track_color(t_idx, channel, self.data.track_count, palette);
                            let t_name = self.data.track_names.get(t_idx).cloned().unwrap_or_else(|| format!("Track {}", t_idx + 1));

                            let is_solo = self.solo_track == Some(t_idx);
                            let solo_fill = if is_solo {
                                pause_color
                            } else {
                                b_med
                            };
                            let solo_text_col = if is_solo {
                                bg
                            } else {
                                f_high
                            };

                            let track_label_col = if is_solo {
                                t_color
                            } else if self.solo_track.is_some() {
                                f_low
                            } else {
                                t_color
                            };

                            let track_label_resp = ui.add(
                                egui::Label::new(
                                    egui::RichText::new(format!("● {} ({})", t_name, note_count))
                                        .size(crate::ui_ext::BODY_FONT_SIZE)
                                        .color(track_label_col),
                                )
                                .sense(egui::Sense::click()),
                            );

                            let solo_btn = egui::Button::new(
                                egui::RichText::new("Solo")
                                    .size(crate::ui_ext::BODY_FONT_SIZE)
                                    .strong()
                                    .color(solo_text_col),
                            )
                            .fill(solo_fill)
                            .min_size(egui::Vec2::new(0.0, crate::ui_ext::CONTROL_HEIGHT));

                            let solo_btn_resp = ui.add(solo_btn);

                            if track_label_resp
                                .on_hover_text(format!("Solo {} (isolates in playback and copy-out)", t_name))
                                .clicked()
                                || solo_btn_resp
                                    .on_hover_text(format!("Solo {} (isolates in playback and copy-out)", t_name))
                                    .clicked()
                            {
                                toggled_solo_track = Some(t_idx);
                            }

                            ui.add_space(crate::ui_ext::SPACE_SM);
                        }
                    });
                }

                // Process solo actions AFTER track legend buttons have been rendered and evaluated
                if clear_solo_clicked {
                    self.clear_solo();
                }
                if let Some(t_idx) = toggled_solo_track {
                    self.toggle_solo(t_idx);
                }

                ui.add_space(crate::ui_ext::ITEM_SPACING_Y);
                ui.separator();
                ui.add_space(crate::ui_ext::ITEM_SPACING_Y);

                // 3. Interactive Piano Roll Area
                let mut available_size = ui.available_size();
                available_size.y = (available_size.y - 32.0).max(100.0);
                let (canvas_rect, response) = ui.allocate_exact_size(available_size, egui::Sense::click_and_drag());
                let painter = ui.painter_at(canvas_rect);

                // Background
                painter.rect_filled(canvas_rect, CornerRadius::ZERO, b_low);

                let kb_width = 48.0f32;
                let grid_rect = Rect::from_min_max(
                    Pos2::new(canvas_rect.min.x + kb_width, canvas_rect.min.y),
                    canvas_rect.max,
                );

                let min_k = (self.data.min_key.min(self.data.max_key) as f32).max(12.0) - 2.0;
                let max_k = (self.data.max_key.max(self.data.min_key.saturating_add(1)) as f32)
                    .min(115.0)
                    + 2.0;
                let key_range = (max_k - min_k + 1.0).max(12.0);

                let row_height = (grid_rect.height() / key_range).clamp(8.0, 32.0);
                let pitch_font = egui::FontId::monospace(crate::ui_ext::MONO_FONT_SIZE);
                let pitch_label_height = painter
                    .layout_no_wrap("C4".to_owned(), pitch_font.clone(), f_high)
                    .size()
                    .y;

                // Draw piano keys and horizontal lane dividers
                const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
                let is_black_key = |k: u8| -> bool {
                    let m = k % 12;
                    m == 1 || m == 3 || m == 6 || m == 8 || m == 10
                };

                for k_int in (min_k as u8)..=(max_k as u8) {
                    let norm_y = 1.0 - (k_int as f32 - min_k) / key_range;
                    let y_top = grid_rect.min.y + norm_y * (grid_rect.height() - row_height);
                    let lane_rect = Rect::from_min_size(Pos2::new(grid_rect.min.x, y_top), Vec2::new(grid_rect.width(), row_height));

                    let black = is_black_key(k_int);
                    let lane_bg = if black {
                        b_low
                    } else if (k_int % 12) == 0 {
                        b_med // C note emphasis
                    } else {
                        bg
                    };
                    painter.rect_filled(lane_rect, CornerRadius::ZERO, lane_bg);
                    painter.line_segment([lane_rect.left_bottom(), lane_rect.right_bottom()], Stroke::new(0.5_f32, b_med));

                    // Left keyboard key
                    let key_rect = Rect::from_min_size(Pos2::new(canvas_rect.min.x, y_top), Vec2::new(kb_width, row_height));
                    let key_color = if black {
                        b_med
                    } else {
                        f_high
                    };
                    let key_text_color = if black {
                        f_low
                    } else {
                        bg
                    };
                    let key_text_color = crate::ui_ext::contrast_text_c32_on(
                        key_color,
                        b_low,
                        Some(key_text_color),
                        palette,
                    );
                    painter.rect_filled(key_rect, CornerRadius::same(2), key_color);
                    painter.rect_stroke(key_rect, CornerRadius::same(2), Stroke::new(0.5_f32, b_low), egui::StrokeKind::Middle);

                    let note_name = format!("{}{}", NOTE_NAMES[(k_int % 12) as usize], (k_int as i32 / 12) - 1);
                    // Keep every pitch name when there is room for a full label
                    // in each lane. At dense vertical zoom, octave labels remain
                    // spaced twelve lanes apart and stay readable without colliding.
                    if should_draw_pitch_label(k_int, row_height, pitch_label_height) {
                        let label_size = painter
                            .layout_no_wrap(note_name.clone(), pitch_font.clone(), key_text_color)
                            .size();
                        let label_y = clamp_label_center(
                            key_rect.center().y,
                            label_size.y,
                            canvas_rect.top(),
                            canvas_rect.bottom(),
                        );
                        if label_size.x <= key_rect.width() - 8.0
                            && let Some(label_y) = label_y
                        {
                            painter.text(
                                Pos2::new(key_rect.min.x + 4.0, label_y),
                                egui::Align2::LEFT_CENTER,
                                note_name,
                                pitch_font.clone(),
                                key_text_color,
                            );
                        }
                    }
                }

                // Mouse wheel zoom & pan interactions
                let hover_pos = response.hover_pos();
                let is_hovered = response.hovered();

                if is_hovered {
                    let scroll_y = clip_ui::ui_ext::wheel_delta(ui.ctx()).y;
                    let scroll_x = clip_ui::ui_ext::wheel_delta(ui.ctx()).x;

                    if scroll_y != 0.0 {
                        let anchor_time = if let Some(p) = hover_pos {
                            let rel_x = ((p.x - grid_rect.min.x) / grid_rect.width()).clamp(0.0, 1.0);
                            self.view_start_sec + rel_x * self.view_duration_sec
                        } else {
                            self.playhead_sec
                        };
                        let factor = if scroll_y > 0.0 { 0.82 } else { 1.22 };
                        self.zoom(factor, anchor_time);
                    } else if scroll_x != 0.0 {
                        let pan_sec = -(scroll_x / grid_rect.width()) * self.view_duration_sec;
                        self.pan(pan_sec);
                    }
                }

                // Middle or secondary drag to pan horizontally
                if response.dragged_by(egui::PointerButton::Secondary) || response.dragged_by(egui::PointerButton::Middle) {
                    let delta = response.drag_delta();
                    let pan_sec = -(delta.x / grid_rect.width()) * self.view_duration_sec;
                    self.pan(pan_sec);
                }

                // Primary click and drag: selection & seeking
                let x_to_time = |x: f32| -> f32 {
                    let rel = ((x - grid_rect.min.x) / grid_rect.width()).clamp(0.0, 1.0);
                    self.view_start_sec + rel * self.view_duration_sec
                };

                if response.drag_started_by(egui::PointerButton::Primary)
                    && let Some(pos) = hover_pos
                        && pos.x >= grid_rect.min.x {
                            let t0 = x_to_time(pos.x);
                            self.drag_start_time = Some(t0);
                            self.is_dragging_selection = true;
                        }

                if response.dragged_by(egui::PointerButton::Primary)
                    && self.is_dragging_selection
                        && let (Some(pos), Some(t0)) = (hover_pos, self.drag_start_time) {
                            let t_cur = x_to_time(pos.x);
                            if (t_cur - t0).abs() > 0.03 {
                                self.selected_region = Some((t0.min(t_cur), t0.max(t_cur)));
                            }
                        }

                if response.drag_stopped()
                    && self.is_dragging_selection {
                        self.is_dragging_selection = false;
                        if let Some((s, e)) = self.selected_region
                            && (e - s).abs() < 0.05 {
                                self.selected_region = None;
                            }
                    }

                if response.clicked() && !response.dragged_by(egui::PointerButton::Secondary)
                    && let Some(pos) = hover_pos
                        && pos.x >= grid_rect.min.x {
                            let target_sec = x_to_time(pos.x);
                            self.selected_region = None;
                            self.play_stop_time = None;
                            let was_playing = self.is_playing;
                            if was_playing {
                                self.stop();
                            }
                            self.playhead_sec = target_sec.clamp(0.0, self.data.duration_sec);
                            self.user_panned_during_playback = false;
                            if was_playing {
                                self.play();
                            }
                        }

                // Draw Beat / Time Vertical Grid lines based on zoom
                let view_dur = self.view_duration_sec;
                let view_start = self.view_start_sec;
                let view_end = view_start + view_dur;

                let step = if view_dur > 60.0 {
                    10.0
                } else if view_dur > 25.0 {
                    5.0
                } else if view_dur > 10.0 {
                    2.0
                } else if view_dur > 4.0 {
                    1.0
                } else if view_dur > 1.5 {
                    0.5
                } else {
                    0.2
                };

                let first_step = (view_start / step).floor() * step;
                let last_step = (view_end / step).ceil() * step;

                let time_font = egui::FontId::monospace(crate::ui_ext::MONO_FONT_SIZE);
                let mut previous_label_right = f32::NEG_INFINITY;
                let mut s = first_step;
                while s <= last_step {
                    if s >= view_start && s <= view_end {
                        let norm_x = (s - view_start) / view_dur;
                        let x = grid_rect.min.x + norm_x * grid_rect.width();
                        let is_major = (s / (step * 5.0)).fract().abs() < 0.001 || ((s / step).round() as i64 % 5 == 0);
                        let stroke = if is_major {
                            Stroke::new(1.0_f32, f_low)
                        } else {
                            Stroke::new(0.5_f32, b_med)
                        };
                        painter.line_segment([Pos2::new(x, grid_rect.min.y), Pos2::new(x, grid_rect.max.y)], stroke);

                        let label_text = if step < 1.0 {
                            format!("{:.1}s", s)
                        } else {
                            format!("{:.0}s", s)
                        };
                        let label_width = painter
                            .layout_no_wrap(label_text.clone(), time_font.clone(), f_low)
                            .size()
                            .x;
                        let label_left = x + 2.0;
                        if time_label_fits(
                            label_left,
                            label_width,
                            previous_label_right,
                            grid_rect.max.x,
                        ) {
                            painter.text(
                                Pos2::new(label_left, grid_rect.min.y + 4.0),
                                egui::Align2::LEFT_TOP,
                                label_text,
                                time_font.clone(),
                                f_low,
                            );
                            previous_label_right = label_left + label_width;
                        }
                    }
                    s += step;
                }

                // Draw Selection Highlight Overlay
                if let Some((s, e)) = self.selected_region {
                    let sel_s = s.min(e).clamp(0.0, self.data.duration_sec);
                    let sel_e = s.max(e).clamp(0.0, self.data.duration_sec);

                    if sel_e >= view_start && sel_s <= view_end {
                        let norm_s = (sel_s - view_start) / view_dur;
                        let norm_e = (sel_e - view_start) / view_dur;
                        let x_s = grid_rect.min.x + norm_s * grid_rect.width();
                        let x_e = grid_rect.min.x + norm_e * grid_rect.width();
                        let x_min = x_s.max(grid_rect.min.x);
                        let x_max = x_e.min(grid_rect.max.x);

                        if x_max > x_min {
                            let sel_rect = Rect::from_min_max(
                                Pos2::new(x_min, grid_rect.min.y),
                                Pos2::new(x_max, grid_rect.max.y),
                            );
                            painter.rect_filled(
                                sel_rect,
                                CornerRadius::ZERO,
                                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 45),
                            );
                        }

                        if x_s >= grid_rect.min.x && x_s <= grid_rect.max.x {
                            painter.line_segment(
                                [Pos2::new(x_s, grid_rect.min.y), Pos2::new(x_s, grid_rect.max.y)],
                                Stroke::new(1.5_f32, accent),
                            );
                        }
                        if x_e >= grid_rect.min.x && x_e <= grid_rect.max.x {
                            painter.line_segment(
                                [Pos2::new(x_e, grid_rect.min.y), Pos2::new(x_e, grid_rect.max.y)],
                                Stroke::new(1.5_f32, accent),
                            );
                        }
                    }
                }

                // Draw Notes (colored per track, dimmed if another track is soloed)
                let mut hovered: Option<MidiNote> = None;
                let mouse_pos = response.hover_pos();

                for note in &self.data.notes {
                    let note_end = note.start_sec + note.duration_sec;
                    if note_end < view_start || note.start_sec > view_end {
                        continue;
                    }

                    let norm_start = (note.start_sec - view_start) / view_dur;
                    let norm_dur = note.duration_sec / view_dur;
                    let norm_y = 1.0 - (note.key as f32 - min_k) / key_range;

                    let nx = grid_rect.min.x + norm_start * grid_rect.width();
                    let nw = (norm_dur * grid_rect.width()).max(3.0);
                    let ny = grid_rect.min.y + norm_y * (grid_rect.height() - row_height) + 1.0;
                    let nh = (row_height - 2.0).max(3.0);

                    let note_min_x = nx.max(grid_rect.min.x);
                    let note_max_x = (nx + nw).min(grid_rect.max.x);
                    if note_max_x <= note_min_x {
                        continue;
                    }

                    let note_rect = Rect::from_min_max(Pos2::new(note_min_x, ny), Pos2::new(note_max_x, ny + nh));

                    let is_note_hovered = mouse_pos.map(|p| note_rect.contains(p)).unwrap_or(false);
                    if is_note_hovered {
                        hovered = Some(note.clone());
                    }

                    // Colored per track/channel/pitch using palette theme harmonies
                    let fill_color = if is_note_hovered {
                        f_high
                    } else {
                        let (r, g, b) = palette.midi_note_color(
                            note.track,
                            note.channel,
                            self.data.track_count,
                            note.key,
                            note.velocity,
                        );
                        if let Some(st) = self.solo_track {
                            if note.track == st {
                                Color32::from_rgb(r, g, b)
                            } else {
                                Color32::from_rgba_unmultiplied(r / 3, g / 3, b / 3, 50)
                            }
                        } else {
                            Color32::from_rgb(r, g, b)
                        }
                    };

                    painter.rect_filled(note_rect, CornerRadius::same(2), fill_color);
                    painter.rect_stroke(note_rect, CornerRadius::same(2), Stroke::new(0.5_f32, b_low), egui::StrokeKind::Middle);
                }

                self.hovered_note = hovered;


                // Draw Playhead line if in visible window
                if self.playhead_sec >= view_start && self.playhead_sec <= view_end {
                    let playhead_norm = (self.playhead_sec - view_start) / view_dur;
                    let px = grid_rect.min.x + playhead_norm * grid_rect.width();
                    painter.line_segment(
                        [Pos2::new(px, grid_rect.min.y), Pos2::new(px, grid_rect.max.y)],
                        Stroke::new(2.0_f32, playhead_color),
                    );

                    // Playhead triangle handle
                    painter.add(egui::Shape::convex_polygon(
                        vec![
                            Pos2::new(px - 6.0, grid_rect.min.y),
                            Pos2::new(px + 6.0, grid_rect.min.y),
                            Pos2::new(px, grid_rect.min.y + 10.0),
                        ],
                        playhead_color,
                        Stroke::NONE,
                    ));
                } else if self.is_playing {
                    // Draw edge indicators when playhead is offscreen
                    if self.playhead_sec < view_start {
                        painter.add(egui::Shape::convex_polygon(
                            vec![
                                Pos2::new(grid_rect.min.x + 8.0, grid_rect.min.y + 4.0),
                                Pos2::new(grid_rect.min.x + 2.0, grid_rect.min.y + 10.0),
                                Pos2::new(grid_rect.min.x + 8.0, grid_rect.min.y + 16.0),
                            ],
                            playhead_color,
                            Stroke::NONE,
                        ));
                    } else if self.playhead_sec > view_end {
                        painter.add(egui::Shape::convex_polygon(
                            vec![
                                Pos2::new(grid_rect.max.x - 8.0, grid_rect.min.y + 4.0),
                                Pos2::new(grid_rect.max.x - 2.0, grid_rect.min.y + 10.0),
                                Pos2::new(grid_rect.max.x - 8.0, grid_rect.min.y + 16.0),
                            ],
                            playhead_color,
                            Stroke::NONE,
                        ));
                    }
                }

                // Hover tooltip with track and instrument info
                if let Some(note) = &self.hovered_note {
                    let track_name = self.data.track_names.get(note.track).cloned().unwrap_or_else(|| format!("Track {}", note.track + 1));
                    let channel_str = if note.channel == 9 {
                        "Ch 10 (Percussion)".to_string()
                    } else {
                        format!("Ch {}", note.channel + 1)
                    };
                    let tip = format!(
                        "Track: {} ({})\nPitch: {} (MIDI {})\nStart: {:.2}s\nDuration: {:.2}s\nVelocity: {}\nFreq: {:.1} Hz",
                        track_name,
                        channel_str,
                        note.full_name(),
                        note.key,
                        note.start_sec,
                        note.duration_sec,
                        note.velocity,
                        note.frequency()
                    );
                    response.on_hover_text(tip);
                }

                // 4. Footer
                let toast_tuple = self.feedback(now);
                shell.render_footer(ui, &toast_tuple, now);
            });
        if self.export_pending() {
            *close = false;
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
    }
}
