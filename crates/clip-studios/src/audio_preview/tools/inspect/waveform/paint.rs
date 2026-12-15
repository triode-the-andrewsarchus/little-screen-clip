//! Track and overlay layers for the waveform canvas.

use super::super::super::waveform_geometry::{display_amplitude, waveform_ticks};
use super::*;

impl AudioPreviewState {
    pub(super) fn paint_waveform_ruler(&self, frame: &WaveformPaint) {
        let WaveformCanvas {
            rect,
            ruler_rect,
            strip_rect,
            track_min_x,
            track_max_x,
            ..
        } = frame.canvas;
        let WaveformColors {
            bg_frame,
            border_frame,
            text_f_med,
            ..
        } = frame.colors;
        let painter = frame.painter;
        let palette = frame.palette;
        let v_start = frame.start;
        let v_dur = frame.duration;
        // 1. RULER
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(rect.min.x, rect.min.y),
                Pos2::new(rect.max.x, ruler_rect.max.y),
            ),
            CornerRadius {
                nw: 8,
                ne: 8,
                sw: 0,
                se: 0,
            },
            bg_frame,
        );
        painter.line_segment(
            [
                Pos2::new(rect.min.x, ruler_rect.max.y),
                Pos2::new(rect.max.x, ruler_rect.max.y),
            ],
            Stroke::new(1.0_f32, border_frame),
        );

        // Dynamic Time Ticks
        let interval_sec = time_ruler_interval(v_dur).max(v_dur / 4094.0);

        for t in waveform_ticks(v_start, v_dur, interval_sec) {
            if t >= v_start {
                let x = frame.x_at(t);
                if x >= track_min_x && x <= track_max_x {
                    // Grid line down through all views
                    painter.line_segment(
                        [
                            Pos2::new(x, ruler_rect.max.y),
                            Pos2::new(x, strip_rect.max.y),
                        ],
                        Stroke::new(
                            1.0_f32,
                            crate::hex_to_c32_alpha(&palette.colors.text_muted, 20),
                        ),
                    );
                    // Ruler tick
                    painter.line_segment(
                        [
                            Pos2::new(x, ruler_rect.min.y + 14.0),
                            Pos2::new(x, ruler_rect.max.y),
                        ],
                        Stroke::new(
                            1.0_f32,
                            crate::hex_to_c32_alpha(&palette.colors.text_secondary, 80),
                        ),
                    );
                    // Label
                    let label = format_time_label(t, interval_sec);
                    painter.text(
                        Pos2::new(x + 3.0, ruler_rect.min.y + 10.0),
                        egui::Align2::LEFT_CENTER,
                        label,
                        egui::FontId::monospace(9.0),
                        text_f_med,
                    );
                }
            }
        }
    }

    pub(super) fn paint_waveform_samples(
        &self,
        frame: &WaveformPaint,
        frames: &WaveformFrames,
        region_edits: &[AudioRegionEdit],
    ) {
        let Some(source) = self.analysis.as_deref() else {
            return;
        };
        let analysis = self.edited_waveform.as_deref().unwrap_or(source);
        let visible = frames.end.saturating_sub(frames.start);
        let show_stems = frame.canvas.track_width / visible.max(1) as f32 >= 3.0;
        let is_stereo = analysis.channels >= 2 && analysis.ch2_samples.is_some();
        let regions = if self.edited_waveform.is_some() {
            &[]
        } else {
            region_edits
        };
        let signal = WaveformSignal {
            analysis,
            source,
            regions,
            frames,
        };
        self.paint_waveform_channels(frame, is_stereo);
        let wave_rect = frame.canvas.wave_rect;
        let split = if is_stereo { 2 } else { 1 };
        let height = wave_rect.height() / split as f32;
        for index in 0..split {
            let channel = WaveformChannel {
                index,
                baseline: wave_rect.top() + (index as f32 + 0.5) * height,
                amplitude: height * 0.45,
            };
            frame.painter.hline(
                frame.canvas.track_min_x..=frame.canvas.track_max_x,
                channel.baseline,
                Stroke::new(1.0, frame.colors.border_frame),
            );
            if show_stems {
                self.paint_sample_stems(frame, &signal, channel);
            } else {
                self.paint_peak_bars(frame, &signal, channel);
            }
        }
        self.paint_waveform_transients(frame);
    }

    fn paint_waveform_channels(&self, frame: &WaveformPaint, is_stereo: bool) {
        let painter = frame.painter;
        let WaveformCanvas {
            wave_rect,
            track_min_x,
            track_max_x,
            wave_h,
            ..
        } = frame.canvas;
        let WaveformColors {
            bg_frame,
            border_frame,
            accent_base,
            ..
        } = frame.colors;
        painter.rect_filled(wave_rect, CornerRadius::ZERO, bg_frame);
        painter.rect_stroke(
            wave_rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, border_frame),
            egui::StrokeKind::Middle,
        );
        if is_stereo {
            let half = wave_h / 2.0;
            let y_c1 = wave_rect.min.y + half * 0.5;
            let y_c2 = wave_rect.min.y + half * 1.5;

            painter.line_segment(
                [
                    Pos2::new(track_min_x, wave_rect.min.y + half),
                    Pos2::new(track_max_x, wave_rect.min.y + half),
                ],
                Stroke::new(1.0_f32, border_frame),
            );

            painter.text(
                Pos2::new(track_min_x - 8.0, y_c1),
                egui::Align2::RIGHT_CENTER,
                "L",
                egui::FontId::proportional(11.0),
                accent_base,
            );
            painter.text(
                Pos2::new(track_min_x - 8.0, y_c2),
                egui::Align2::RIGHT_CENTER,
                "R",
                egui::FontId::proportional(11.0),
                accent_base,
            );
        } else {
            painter.text(
                Pos2::new(track_min_x - 8.0, wave_rect.center().y),
                egui::Align2::RIGHT_CENTER,
                "Mono",
                egui::FontId::proportional(11.0),
                accent_base,
            );
        }
    }

    fn paint_sample_stems(
        &self,
        frame: &WaveformPaint,
        signal: &WaveformSignal<'_>,
        channel: WaveformChannel,
    ) {
        let samples = if channel.index == 0 {
            &signal.analysis.ch1_samples
        } else if let Some(samples) = &signal.analysis.ch2_samples {
            samples
        } else {
            return;
        };
        let painter = frame.painter;
        let mut previous = None;
        for (index, &sample) in samples
            .iter()
            .enumerate()
            .take(signal.frames.end)
            .skip(signal.frames.start)
        {
            let time = index as f32 / signal.frames.rate;
            let x = frame.x_at(time);
            let level = preview_gain(sample, signal.gain_at(time, self.duration_sec));
            let pos = Pos2::new(
                x,
                channel.baseline - display_amplitude(level) * channel.amplitude,
            );
            let color = if self.is_time_selected(time) {
                frame.colors.accent_base
            } else {
                let [r, g, b] = signal.source.query_sample_color(channel.index, index);
                Color32::from_rgb(r, g, b)
            };
            if let Some(previous) = previous {
                painter.line_segment([previous, pos], Stroke::new(1.5, color));
            }
            painter.line_segment(
                [Pos2::new(x, channel.baseline), pos],
                Stroke::new(
                    1.0,
                    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 120),
                ),
            );
            painter.circle_filled(pos, 3.0, color);
            painter.circle_stroke(pos, 3.0, Stroke::new(1.0, frame.colors.border_frame));
            previous = Some(pos);
        }
    }

    fn paint_peak_bars(
        &self,
        frame: &WaveformPaint,
        signal: &WaveformSignal<'_>,
        channel: WaveformChannel,
    ) {
        let count = (frame.canvas.track_width as usize).clamp(100, 1400);
        let width = (frame.canvas.track_width / count as f32).max(1.0);
        let mut mesh = egui::Mesh::default();
        for index in 0..count {
            let x = frame.canvas.track_min_x + index as f32 * width;
            let t_start = frame.time_at(x);
            let t_end = frame.time_at(x + width);
            let midpoint = (t_start + t_end) * 0.5;
            let first = ((t_start * signal.frames.rate) as usize).min(signal.frames.total);
            let end = ((t_end * signal.frames.rate) as usize)
                .saturating_add(1)
                .min(signal.frames.total);
            let (low, high, [r, g, b]) = signal.analysis.query_peaks(channel.index, first, end);
            let gain = signal.gain_at(midpoint, self.duration_sec);
            let [low, high] = [low, high].map(|value| display_amplitude(preview_gain(value, gain)));
            let top = channel.baseline - high * channel.amplitude;
            let bottom = channel.baseline - low * channel.amplitude;
            let color = if self.is_time_selected(midpoint) {
                frame.colors.accent_base
            } else {
                Color32::from_rgb(r, g, b)
            };
            mesh.add_colored_rect(
                Rect::from_min_size(Pos2::new(x, top), Vec2::new(width, (bottom - top).max(1.0))),
                color,
            );
        }
        frame.painter.add(egui::Shape::mesh(mesh));
    }

    fn paint_waveform_transients(&self, frame: &WaveformPaint) {
        let wave_rect = frame.canvas.wave_rect;
        let WaveformColors {
            transient_col,
            border_frame,
            ..
        } = frame.colors;
        let painter = frame.painter;
        let v_start = frame.start;
        let v_dur = frame.duration;
        // Render transient marks across waveform when enabled
        if self.show_transients {
            for &t_trans in self.current_transient_markers() {
                if t_trans >= v_start && t_trans <= v_start + v_dur {
                    let tx = frame.x_at(t_trans);
                    // Draw vertical transient marker line
                    painter.line_segment(
                        [
                            Pos2::new(tx, wave_rect.min.y),
                            Pos2::new(tx, wave_rect.max.y),
                        ],
                        Stroke::new(1.0_f32, transient_col),
                    );
                    // Draw transient marker pip/diamond at top of waveform
                    let pip_top = Pos2::new(tx, wave_rect.min.y + 1.0);
                    let pip_left = Pos2::new(tx - 3.5, wave_rect.min.y + 5.5);
                    let pip_right = Pos2::new(tx + 3.5, wave_rect.min.y + 5.5);
                    let pip_bot = Pos2::new(tx, wave_rect.min.y + 10.0);
                    painter.add(egui::Shape::convex_polygon(
                        vec![pip_top, pip_right, pip_bot, pip_left],
                        transient_col,
                        Stroke::new(0.5_f32, border_frame),
                    ));
                }
            }
        }
    }

    pub(super) fn paint_waveform_spectrum(
        &mut self,
        ctx: &egui::Context,
        frame: &WaveformPaint,
        region_edits: &[AudioRegionEdit],
    ) {
        let WaveformCanvas {
            spec_rect,
            track_min_x,
            track_max_x,
            ..
        } = frame.canvas;
        let WaveformColors {
            bg_frame,
            border_frame,
            text_f_med,
            ..
        } = frame.colors;
        let painter = frame.painter;
        let palette = frame.palette;
        let v_start = frame.start;
        let v_dur = frame.duration;
        let Some(source_analysis) = self.analysis.as_deref() else {
            return;
        };
        let analysis = self.edited_waveform.as_deref().unwrap_or(source_analysis);
        // 3. VIEW 2: SPECTROGRAM (Spectral Energy Heatmap Over Time)
        let total_dur = self.duration_sec.max(0.01);
        let fft_size = if total_dur >= 600.0 { 512 } else { 1024 };
        let nyquist = analysis.sample_rate as f32 * 0.5;
        let cfg = HfSpectrogramConfig {
            fft_size,
            gain_db: 0.0,
            range_db: 80.0,
            contrast: 1.0,
        };

        render_and_paint_spectrogram(
            &mut self.inspect_viewport_cache,
            ctx,
            painter,
            format!("inspect_vp:{}", self.path.display()),
            spec_rect,
            track_min_x,
            track_max_x,
            track_min_x - 8.0,
            v_start,
            v_dur,
            total_dur,
            analysis.sample_rate,
            &analysis.ch1_samples,
            self.spectrogram_texture.as_ref(),
            cfg,
            bg_frame,
            text_f_med,
            Stroke::new(1.0_f32, border_frame),
            12.0,
        );
        let cutoff_painter = painter.with_clip_rect(spec_rect);
        for region in region_edits {
            let x_start = frame.x_at(region.start_sec).clamp(track_min_x, track_max_x);
            let x_end = frame.x_at(region.end_sec).clamp(track_min_x, track_max_x);
            if x_end <= x_start {
                continue;
            }
            for (kind, cutoff, color) in [
                ("LP", region.low_pass_hz, hex_to_c32(&palette.diff_add)),
                ("HP", region.high_pass_hz, hex_to_c32(&palette.diff_mod)),
            ] {
                if let Some(hz) = cutoff {
                    let y = spec_rect.max.y - (hz / nyquist).clamp(0.0, 1.0) * spec_rect.height();
                    cutoff_painter.line_segment(
                        [Pos2::new(x_start, y), Pos2::new(x_end, y)],
                        Stroke::new(2.0_f32, color),
                    );
                    cutoff_painter.text(
                        Pos2::new(x_start + 4.0, y - 4.0),
                        egui::Align2::LEFT_BOTTOM,
                        format!("{kind} {hz:.0} Hz"),
                        egui::FontId::monospace(10.0),
                        color,
                    );
                }
            }
        }
        painter.rect_stroke(
            spec_rect,
            CornerRadius::ZERO,
            Stroke::new(1.0_f32, border_frame),
            egui::StrokeKind::Middle,
        );
    }

    pub(super) fn paint_waveform_chords(&self, frame: &WaveformPaint, response: &egui::Response) {
        let WaveformCanvas {
            strip_rect,
            track_min_x,
            ..
        } = frame.canvas;
        let WaveformColors {
            bg_frame,
            border_frame,
            text_f_med,
            text_f_low,
            ..
        } = frame.colors;
        let painter = frame.painter;
        let palette = frame.palette;
        let v_start = frame.start;
        let v_dur = frame.duration;
        let Some(source_analysis) = self.analysis.as_deref() else {
            return;
        };
        // 4. VIEW 3: COLORCHORD 2-D MULTI-NOTE CHROMATIC RIBBON
        crate::icons::Icon::Audio.paint_text(
            painter,
            Pos2::new(track_min_x - 8.0, strip_rect.center().y),
            egui::Align2::RIGHT_CENTER,
            "Chord",
            egui::FontId::proportional(10.0),
            text_f_med,
        );

        let show_placeholder = crate::ui_ext::debounced_busy(
            painter.ctx(),
            egui::Id::unique("note_strip"),
            self.note_strip_texture.is_none(),
            crate::ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        if let Some(ref tex) = self.note_strip_texture {
            let total_dur = self.duration_sec.max(0.01);
            let u_start = (v_start / total_dur).clamp(0.0, 1.0);
            let u_end = ((v_start + v_dur) / total_dur).clamp(0.0, 1.0);
            let uv = Rect::from_min_max(Pos2::new(u_start, 0.0), Pos2::new(u_end, 1.0));
            // Paint theme background under texture so silent/empty note regions match active theme
            painter.rect_filled(strip_rect, CornerRadius::ZERO, bg_frame);
            painter.image(tex.id(), strip_rect, uv, Color32::WHITE);
        } else {
            painter.rect_filled(strip_rect, CornerRadius::ZERO, bg_frame);
            if show_placeholder {
                crate::icons::Icon::Hourglass.paint_text(
                    painter,
                    strip_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "Analyzing chords…",
                    egui::FontId::proportional(12.0),
                    text_f_low,
                );
            }
        }
        painter.rect_stroke(
            strip_rect,
            CornerRadius::ZERO,
            Stroke::new(1.0_f32, border_frame),
            egui::StrokeKind::Middle,
        );

        // Hover tooltip over ColorChord note strip (multi-note chord display)
        if let Some(mouse_pos) = response.hover_pos()
            && strip_rect.contains(mouse_pos)
        {
            let mouse_t = frame.time_at(mouse_pos.x);
            let total_dur = self.duration_sec.max(0.01);
            let col_idx = (((mouse_t / total_dur) * (source_analysis.note_strip_width as f32))
                .floor() as usize)
                .min(source_analysis.note_strip_info.len().saturating_sub(1));
            if let Some(info) = source_analysis.note_strip_info.get(col_idx) {
                let text = if !info.chord_notes.is_empty() {
                    if info.chord_notes.len() > 1 {
                        let names = info
                            .chord_notes
                            .iter()
                            .map(|n| n.note_name.as_str())
                            .collect::<Vec<_>>()
                            .join(" + ");
                        format!(
                            "Detected Chord: {} • Energy: {:.0}%",
                            names,
                            info.amplitude * 100.0
                        )
                    } else {
                        format!(
                            "Musical Note: {} ({:.1} Hz) • Energy: {:.0}%",
                            info.note_name,
                            info.frequency_hz,
                            info.amplitude * 100.0
                        )
                    }
                } else if info.active {
                    format!(
                        "Musical Note: {} ({:.1} Hz) • Energy: {:.0}%",
                        info.note_name,
                        info.frequency_hz,
                        info.amplitude * 100.0
                    )
                } else {
                    "Musical Note: — (Silence / Below Threshold)".to_string()
                };
                egui::Tooltip::for_widget(response).show(|ui| {
                    ui.add(
                        crate::icons::Icon::Audio.label(
                            egui::RichText::new(text)
                                .strong()
                                .color(crate::hex_to_c32(&palette.colors.text_primary)),
                        ),
                    );
                });
            }
        }
    }

    pub(super) fn paint_waveform_scrollbar(&self, frame: &WaveformPaint) {
        let WaveformCanvas { scroll_rect, .. } = frame.canvas;
        if !scroll_rect.is_positive() {
            return;
        }
        let WaveformColors {
            bg_frame,
            border_frame,
            text_f_med,
            ..
        } = frame.colors;
        let painter = frame.painter;
        let v_start = frame.start;
        let v_dur = frame.duration;
        // 5. HORIZONTAL VIEWPORT SCROLLBAR / PAN TRACK
        painter.rect_filled(scroll_rect, CornerRadius::same(3), bg_frame);
        painter.rect_stroke(
            scroll_rect,
            CornerRadius::same(3),
            Stroke::new(1.0_f32, border_frame),
            egui::StrokeKind::Middle,
        );

        let total_dur = self.duration_sec.max(0.01);
        let thumb_x = scroll_rect.min.x + (v_start / total_dur) * scroll_rect.width();
        let thumb_w = ((v_dur / total_dur) * scroll_rect.width())
            .clamp(16.0_f32.min(scroll_rect.width()), scroll_rect.width());
        let thumb_rect = Rect::from_min_size(
            Pos2::new(thumb_x, scroll_rect.min.y),
            Vec2::new(thumb_w, scroll_rect.height()),
        );

        painter.rect_filled(thumb_rect, CornerRadius::same(3), border_frame);
        painter.rect_stroke(
            thumb_rect,
            CornerRadius::same(3),
            Stroke::new(1.0_f32, text_f_med),
            egui::StrokeKind::Middle,
        );
    }

    pub(super) fn paint_waveform_selection(
        &self,
        frame: &WaveformPaint,
        response: &egui::Response,
    ) {
        match self.selection_mode {
            SelectionMode::Single => {
                if let Some(range) = self.selection {
                    paint_region(frame, range, true, None);
                }
            }
            SelectionMode::Multi => {
                for (index, &range) in self.multi_selections.iter().enumerate() {
                    paint_region(
                        frame,
                        range,
                        self.active_multi_index == Some(index),
                        Some(index),
                    );
                }
            }
        }
        self.paint_hovered_region_crossfade(frame, response);
    }

    pub(super) fn paint_waveform_playhead(&self, frame: &WaveformPaint) {
        let WaveformCanvas {
            ruler_rect,
            track_min_x,
            track_max_x,
            ..
        } = frame.canvas;
        let WaveformColors {
            accent_playhead, ..
        } = frame.colors;
        let painter = frame.painter;
        let palette = frame.palette;
        let view_bot_y = frame.canvas.strip_rect.max.y;
        // 7. UNIFIED PLAYHEAD CURSOR ACROSS ALL 3 VIEWS
        let playhead_x = frame.x_at(self.current_time_sec);
        if playhead_x >= track_min_x && playhead_x <= track_max_x {
            painter.line_segment(
                [
                    Pos2::new(playhead_x, ruler_rect.min.y),
                    Pos2::new(playhead_x, view_bot_y),
                ],
                Stroke::new(2.0_f32, accent_playhead),
            );
            let head_top = Pos2::new(playhead_x, ruler_rect.min.y);
            let diamond = [
                Pos2::new(head_top.x - 5.0, head_top.y),
                Pos2::new(head_top.x, head_top.y + 12.0),
                Pos2::new(head_top.x + 5.0, head_top.y),
                Pos2::new(head_top.x, head_top.y - 4.0),
            ];
            painter.add(egui::Shape::convex_polygon(
                diamond.to_vec(),
                accent_playhead,
                Stroke::NONE,
            ));
        }

        // Precise Scrub Time Badge during ruler drag
        if matches!(self.active_drag, Some(DragAction::ScrubRuler)) {
            let badge_pos = Pos2::new(
                (playhead_x + 8.0).min(track_max_x - 65.0),
                ruler_rect.min.y + 26.0,
            );
            let cur_m = (self.current_time_sec / 60.0) as u32;
            let cur_s = self.current_time_sec % 60.0;
            let badge_text = format!("{:02}:{:05.2}", cur_m, cur_s);
            painter.rect_filled(
                Rect::from_min_size(badge_pos, Vec2::new(65.0, 18.0)),
                CornerRadius::same(4),
                crate::hex_to_c32_alpha(&palette.colors.surface_recessed, 220),
            );
            painter.text(
                Pos2::new(badge_pos.x + 4.0, badge_pos.y + 9.0),
                egui::Align2::LEFT_CENTER,
                badge_text,
                egui::FontId::monospace(10.0),
                crate::hex_to_c32(&palette.diff_del),
            );
        }
    }

    pub(super) fn update_waveform_cursor(
        &self,
        ui: &egui::Ui,
        frame: &WaveformPaint,
        response: &egui::Response,
    ) {
        let WaveformCanvas {
            ruler_rect,
            scroll_rect,
            ..
        } = frame.canvas;
        // Dynamic Cursor Feedback
        let is_middle_down = ui.input(|i| i.pointer.button_down(egui::PointerButton::Middle));
        if is_middle_down || matches!(self.active_drag, Some(DragAction::PanMiddle { .. })) {
            ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::Grabbing);
        } else if let Some(hover_pos) = response.hover_pos() {
            let is_in_ruler = hover_pos.y <= ruler_rect.max.y;
            let is_in_scroll = scroll_rect.contains(hover_pos);
            if is_in_ruler || is_in_scroll {
                ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::ResizeHorizontal);
            } else {
                let near_handle = self.near_waveform_handle(frame.canvas, hover_pos.x, 6.0);
                if near_handle {
                    ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::ResizeHorizontal);
                } else {
                    ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::Crosshair);
                }
            }
        }
    }

    fn paint_hovered_region_crossfade(&self, frame: &WaveformPaint, response: &egui::Response) {
        let painter = frame.painter;
        let WaveformCanvas {
            track_min_x,
            track_max_x,
            track_width,
            ruler_rect,
            strip_rect,
            ..
        } = frame.canvas;
        let fade_bar = frame.colors.transient_col;
        let view_top_y = ruler_rect.max.y;
        let view_bot_y = strip_rect.max.y;
        let Some(position) = response
            .hover_pos()
            .filter(|position| position.y >= view_top_y && position.y <= view_bot_y)
        else {
            return;
        };
        let time = self.view_start_sec
            + ((position.x - track_min_x) / track_width) * self.view_duration_sec;
        let hovered = match self.selection_mode {
            SelectionMode::Single => self.selection.and_then(|(start, end)| {
                AudioSelectionModel::contains((start, end), time).then_some((
                    start.min(end),
                    start.max(end),
                    self.single_crossfade_sec,
                ))
            }),
            SelectionMode::Multi => self
                .multi_selections
                .iter()
                .enumerate()
                .find(|(_, range)| AudioSelectionModel::contains(**range, time))
                .map(|(index, &(start, end))| {
                    (
                        start.min(end),
                        start.max(end),
                        self.region_crossfade_sec.get(index).copied().unwrap_or(0.0),
                    )
                }),
        };
        let Some((start, end, crossfade)) = hovered else {
            return;
        };
        let crossfade = crossfade.min(Self::crossfade_limit((start, end), self.duration_sec));
        if crossfade <= 0.0 {
            return;
        }
        for time in [
            (start > 0.0).then_some(start - crossfade),
            (end < self.duration_sec).then_some(end + crossfade),
        ]
        .into_iter()
        .flatten()
        {
            let x = track_min_x
                + ((time - self.view_start_sec) / self.view_duration_sec.max(0.0001)) * track_width;
            if x >= track_min_x && x <= track_max_x {
                painter.line_segment(
                    [Pos2::new(x, ruler_rect.min.y), Pos2::new(x, view_bot_y)],
                    Stroke::new(2.0_f32, fade_bar),
                );
                painter.line_segment(
                    [
                        Pos2::new(x - 4.0, ruler_rect.min.y + 4.0),
                        Pos2::new(x + 4.0, ruler_rect.min.y + 4.0),
                    ],
                    Stroke::new(2.0_f32, fade_bar),
                );
            }
        }
    }
}

struct WaveformSignal<'a> {
    analysis: &'a FullAudioAnalysis,
    source: &'a FullAudioAnalysis,
    frames: &'a WaveformFrames,
    regions: &'a [AudioRegionEdit],
}

impl WaveformSignal<'_> {
    fn gain_at(&self, time: f32, duration: f32) -> Option<(&AudioRegionEdit, f32)> {
        self.regions.iter().find_map(|region| {
            let mix = region.effect_mix(time, duration);
            (mix > 0.0).then_some((region, mix))
        })
    }
}

#[derive(Clone, Copy)]
struct WaveformChannel {
    index: usize,
    baseline: f32,
    amplitude: f32,
}

fn preview_gain(sample: f32, gain: Option<(&AudioRegionEdit, f32)>) -> f32 {
    gain.map_or(sample, |(region, mix)| {
        let wet = apply_audio_gain(sample, region.gain_db, region.soft_clip);
        sample + (wet - sample) * mix
    })
}

fn paint_region(
    frame: &WaveformPaint,
    (start, end): (f32, f32),
    active: bool,
    badge: Option<usize>,
) {
    let [left, right] = [frame.x_at(start), frame.x_at(end)];
    let [min, max] = [frame.canvas.track_min_x, frame.canvas.track_max_x];
    if right <= left || right < min || left > max {
        return;
    }
    let painter = frame.painter;
    let ruler = frame.canvas.ruler_rect;
    let bottom = frame.canvas.strip_rect.max.y;
    let alpha = match (badge, active) {
        (None, _) => 40,
        (Some(_), true) => 55,
        (Some(_), false) => 30,
    };
    painter.rect_filled(
        Rect::from_min_max(
            Pos2::new(left.max(min), ruler.bottom()),
            Pos2::new(right.min(max), bottom),
        ),
        CornerRadius::ZERO,
        crate::hex_to_c32_alpha(&frame.palette.harmonies.base, alpha),
    );
    let color = frame.colors.accent_base;
    let (width, radius) = if active { (2.5, 5.0) } else { (1.5, 3.5) };
    for x in [left, right]
        .into_iter()
        .filter(|x| (min..=max).contains(x))
    {
        painter.line_segment(
            [Pos2::new(x, ruler.top()), Pos2::new(x, bottom)],
            Stroke::new(width, color),
        );
        painter.circle_filled(Pos2::new(x, ruler.center().y), radius, color);
    }
    if let Some(index) = badge {
        let x = (left + 4.0).max(min + 2.0).min(max - 30.0);
        let rect = Rect::from_min_size(Pos2::new(x, ruler.top() + 3.0), Vec2::new(26.0, 14.0));
        painter.rect_filled(
            rect,
            CornerRadius::same(3),
            if active {
                frame.colors.border_frame
            } else {
                frame.colors.bg_frame
            },
        );
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            format!("#{}", index + 1),
            egui::FontId::monospace(9.0),
            if active {
                color
            } else {
                frame.colors.text_f_med
            },
        );
    }
}
