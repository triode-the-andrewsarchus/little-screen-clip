//! Digital signal decoding studio tool for amateur radio, telecommunications, and signaling modes.
//!
//! Provides parallel multi-protocol background audio decoding, a logic-analyzer style
//! multi-lane timeline overlay, synchronized playback and waveform highlighting, and dual
//! plaintext and structured event transcripts.

use super::super::*;
use crate::icons::Icon;
use little_clip_ops::digital_decode::{
    DecodedSymbol, DecoderProtocol, scan_digital_decode_channels_streaming_enabled,
};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(test)]
use std::sync::mpsc::TryRecvError;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::Duration;
use std::time::Instant;

/// Keep at most two progress messages queued while the UI is not polling.
/// The scanner emits one batch per enabled protocol, so backpressure preserves
/// every symbol batch without retaining a scan's full output in the channel.
const DIGITAL_DECODE_PROGRESS_CAPACITY: usize = 2;

fn digital_decode_progress_channel() -> (SyncSender<DigitalDecodeMsg>, Receiver<DigitalDecodeMsg>) {
    sync_channel(DIGITAL_DECODE_PROGRESS_CAPACITY)
}

fn send_digital_decode_progress(
    tx: &SyncSender<DigitalDecodeMsg>,
    message: DigitalDecodeMsg,
) -> bool {
    tx.send(message).is_ok()
}

/// Active tab within the digital decode transcript inspector panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum TranscriptTab {
    /// Consolidated plaintext readouts per protocol.
    #[default]
    Plaintext,
    /// Detailed chronological event table with timestamps and metrics.
    StructuredEvents,
}

/// Asynchronous progress and results messages emitted during digital signal decoding.
#[derive(Debug)]
pub(crate) enum DigitalDecodeMsg {
    /// A newly decoded batch of symbols from one or more demodulators.
    Batch(Vec<DecodedSymbol>),
    /// Decoding across all enabled demodulators has completed.
    Done(f32),
    /// The executor accepted the scan; prior results can now be replaced.
    Started,
}

/// State machine for the Digital Decode studio tool.
pub(crate) struct DigitalDecodeState {
    /// `true` while background demodulation worker threads are active.
    pub(crate) in_progress: bool,
    /// Atomic cancellation flag passed to background demodulation workers.
    pub(crate) cancel_flag: Option<Arc<AtomicBool>>,
    /// Channel receiver for incoming streaming decode results.
    pub(crate) rx: Option<Receiver<DigitalDecodeMsg>>,
    job_rx: Option<Receiver<Result<(), little_clip_core::JobError>>>,
    job_ticket: Option<little_clip_core::JobTicket>,
    pub(in crate::audio_preview) retry_at: Option<Instant>,
    /// Chronological collection of all decoded symbols across all modes.
    pub(crate) symbols: Vec<DecodedSymbol>,
    /// Index of the currently selected symbol, if any.
    pub(crate) selected_symbol: Option<usize>,
    /// Index of the currently hovered symbol on the timeline or table.
    pub(crate) hovered_symbol: Option<usize>,
    /// Set of demodulation protocols currently enabled for scanning.
    pub(crate) enabled_protocols: HashSet<DecoderProtocol>,
    /// Active tab in the bottom transcript panel.
    pub(crate) transcript_tab: TranscriptTab,
    /// Optional search / filter string applied to transcript symbols and payloads.
    pub(crate) filter_text: String,
    /// Status message or summary banner displayed to the user.
    pub(crate) status_msg: Option<String>,
    /// Duration in seconds taken by the most recent scan.
    pub(crate) scan_duration_sec: Option<f32>,
    /// Indicates whether an initial scan has been dispatched for this track.
    pub(crate) has_started_initial_scan: bool,
    /// Start instant of the current in-flight scan.
    pub(crate) scan_start: Option<Instant>,
}

impl Default for DigitalDecodeState {
    fn default() -> Self {
        let mut enabled = HashSet::new();
        for &proto in DecoderProtocol::all() {
            enabled.insert(proto);
        }
        Self {
            in_progress: false,
            cancel_flag: None,
            rx: None,
            job_rx: None,
            job_ticket: None,
            retry_at: None,
            symbols: Vec::new(),
            selected_symbol: None,
            hovered_symbol: None,
            enabled_protocols: enabled,
            transcript_tab: TranscriptTab::default(),
            filter_text: String::new(),
            status_msg: None,
            scan_duration_sec: None,
            has_started_initial_scan: false,
            scan_start: None,
        }
    }
}

impl AudioPreviewState {
    /// Launches an asynchronous multi-protocol digital demodulation scan over the full audio buffer.
    pub(crate) fn start_digital_decode(&mut self) {
        self.start_digital_decode_on(little_clip_core::BackgroundJobs::global());
    }

    pub(in crate::audio_preview) fn start_digital_decode_on(
        &mut self,
        jobs: &little_clip_core::BackgroundJobs,
    ) {
        if self.analysis.is_none() {
            self.digital_decode.status_msg =
                Some("Waiting for audio track decoding to finish…".to_string());
            return;
        }

        self.cancel_digital_decode();
        let analysis = self.analysis.as_ref().unwrap();

        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_thread = Arc::clone(&cancel);
        let (tx, rx) = digital_decode_progress_channel();

        self.digital_decode.in_progress = true;
        self.digital_decode.cancel_flag = Some(cancel);
        self.digital_decode.rx = Some(rx);
        self.digital_decode.status_msg = Some("Demodulating digital signals…".to_string());
        self.digital_decode.scan_start = Some(Instant::now());

        let channels = analysis.channels;
        let sample_rate = analysis.sample_rate;
        let enabled_protocols: Vec<_> = DecoderProtocol::all()
            .iter()
            .copied()
            .filter(|protocol| self.digital_decode.enabled_protocols.contains(protocol))
            .collect();
        let ch1_samples = Arc::clone(&analysis.ch1_samples);
        let ch2_samples = analysis.ch2_samples.as_ref().map(Arc::clone);

        let (ticket, job_rx) = jobs.submit(Duration::MAX, move || {
            if cancel_thread.load(Ordering::Acquire) {
                return;
            }
            if !send_digital_decode_progress(&tx, DigitalDecodeMsg::Started) {
                cancel_thread.store(true, Ordering::Release);
                return;
            }
            let start = Instant::now();
            scan_digital_decode_channels_streaming_enabled(
                &ch1_samples,
                ch2_samples.as_deref(),
                channels,
                sample_rate,
                &enabled_protocols,
                Some(Arc::clone(&cancel_thread)),
                |batch| {
                    if !send_digital_decode_progress(&tx, DigitalDecodeMsg::Batch(batch)) {
                        cancel_thread.store(true, Ordering::Release);
                    }
                },
            );

            if !cancel_thread.load(Ordering::Acquire) {
                let elapsed = start.elapsed().as_secs_f32();
                let _ = send_digital_decode_progress(&tx, DigitalDecodeMsg::Done(elapsed));
            }
        });
        self.digital_decode.job_ticket = Some(ticket);
        self.digital_decode.job_rx = Some(job_rx);
        self.digital_decode.retry_at = None;
    }

    /// Cancels any in-flight background demodulation scan.
    pub(crate) fn cancel_digital_decode(&mut self) {
        if let Some(ticket) = self.digital_decode.job_ticket.take() {
            ticket.cancel();
        }
        if let Some(flag) = self.digital_decode.cancel_flag.take() {
            flag.store(true, Ordering::Relaxed);
        }
        self.digital_decode.in_progress = false;
        self.digital_decode.rx = None;
        self.digital_decode.job_rx = None;
        self.digital_decode.retry_at = None;
    }

    /// Polls for incoming streaming decode batches from the background demodulation worker.
    pub(crate) fn poll_digital_decode(&mut self, ctx: &egui::Context) {
        self.poll_digital_decode_on(ctx, little_clip_core::BackgroundJobs::global());
    }

    pub(in crate::audio_preview) fn poll_digital_decode_on(
        &mut self,
        ctx: &egui::Context,
        jobs: &little_clip_core::BackgroundJobs,
    ) {
        if let Some(retry_at) = self.digital_decode.retry_at {
            if Instant::now() >= retry_at && !self.digital_decode.in_progress {
                self.start_digital_decode_on(jobs);
            } else {
                ctx.request_repaint_after(retry_at.saturating_duration_since(Instant::now()));
            }
        }
        // Observe job completion before draining events: a completed job has
        // already published Done, while a running job may publish it mid-poll.
        let job_result = self.digital_decode.job_rx.as_ref().map(|rx| rx.try_recv());
        let mut new_batches = Vec::new();
        let mut done_time = None;
        let mut started = false;

        if let Some(rx) = &self.digital_decode.rx {
            if self.digital_decode.in_progress {
                ctx.request_repaint_after(std::time::Duration::from_millis(40));
            }
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    DigitalDecodeMsg::Started => started = true,
                    DigitalDecodeMsg::Batch(batch) => {
                        new_batches.push(batch);
                    }
                    DigitalDecodeMsg::Done(elapsed) => {
                        done_time = Some(elapsed);
                    }
                }
            }
        }

        if started {
            self.digital_decode.symbols.clear();
            self.digital_decode.selected_symbol = None;
            self.digital_decode.hovered_symbol = None;
        }
        for batch in new_batches {
            self.digital_decode.symbols.extend(batch);
            self.digital_decode.symbols.sort_by(|a, b| {
                a.start_sec
                    .partial_cmp(&b.start_sec)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        }

        if let Some(elapsed) = done_time {
            self.digital_decode.in_progress = false;
            self.digital_decode.rx = None;
            self.digital_decode.job_ticket = None;
            self.digital_decode.cancel_flag = None;
            self.digital_decode.retry_at = None;
            self.digital_decode.scan_duration_sec = Some(elapsed);
            let count = self.digital_decode.symbols.len();
            self.digital_decode.status_msg = Some(format!(
                "Decoded {count} symbol{} in {:.2}s",
                if count == 1 { "" } else { "s" },
                elapsed
            ));
        }

        if let Some(result) = job_result {
            match result {
                Ok(Ok(())) => {
                    self.digital_decode.job_rx = None;
                    if self.digital_decode.in_progress {
                        self.digital_decode.in_progress = false;
                        self.digital_decode.rx = None;
                        self.digital_decode.job_ticket = None;
                        self.digital_decode.cancel_flag = None;
                        self.digital_decode.status_msg =
                            Some("Digital Decode worker exited before completing".to_owned());
                    }
                }
                Ok(Err(little_clip_core::JobError::QueueFull)) => {
                    self.digital_decode.in_progress = false;
                    self.digital_decode.rx = None;
                    self.digital_decode.job_rx = None;
                    self.digital_decode.job_ticket = None;
                    self.digital_decode.cancel_flag = None;
                    self.digital_decode.retry_at =
                        Some(Instant::now() + Duration::from_millis(500));
                    self.digital_decode.status_msg = Some(
                        "Digital Decode is waiting for background workers; retrying shortly"
                            .to_owned(),
                    );
                    ctx.request_repaint_after(Duration::from_millis(500));
                }
                Ok(Err(error)) => {
                    self.digital_decode.in_progress = false;
                    self.digital_decode.rx = None;
                    self.digital_decode.job_rx = None;
                    self.digital_decode.job_ticket = None;
                    self.digital_decode.cancel_flag = None;
                    self.digital_decode.status_msg = Some(format!("Decoding error: {error}"));
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.digital_decode.in_progress = false;
                    self.digital_decode.rx = None;
                    self.digital_decode.job_rx = None;
                    self.digital_decode.job_ticket = None;
                    self.digital_decode.cancel_flag = None;
                    self.digital_decode.status_msg =
                        Some("Digital Decode worker disconnected unexpectedly".to_owned());
                }
            }
        }
    }

    /// Renders the complete Digital Decode tool interface.
    pub(crate) fn render_digital_decode_ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &AppPalette,
        _close_requested: &mut bool,
    ) {
        // Advance playhead if playing
        if self.is_playing {
            ctx.request_repaint();
            if let Some(start_inst) = self.playback_start_instant {
                let elapsed = start_inst.elapsed().as_secs_f32();
                let new_time = self.playback_start_offset_sec + elapsed;
                if new_time >= self.duration_sec {
                    self.pause();
                    self.current_time_sec = self.duration_sec;
                } else {
                    self.current_time_sec = new_time;
                }
            }
        }

        // Automatic initial scan when opening the tool with ready analysis
        if !self.digital_decode.has_started_initial_scan && self.analysis.is_some() {
            self.digital_decode.has_started_initial_scan = true;
            self.start_digital_decode();
        }

        // Spacebar toggles playback in Digital Decode view
        if !ctx.egui_wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::Space)) {
            if self.is_playing {
                self.pause();
            } else {
                self.play();
            }
        }

        let available_w = ui.available_width();
        let available_h = ui.available_height();

        // Calculate partition: 62% for logic analyzer + waveform + spectrum canvas, 38% for transcript & controls
        let canvas_h = (available_h * 0.58).clamp(240.0, 600.0);

        self.render_digital_decode_canvas(ui, ctx, palette, available_w, canvas_h);
        ui.add_space(crate::ui_ext::ITEM_SPACING_Y);
        self.render_digital_decode_transcript(ui, ctx, palette);
    }

    fn timeline_protocols(&self) -> Vec<DecoderProtocol> {
        // Determine which protocols have symbols to display on timeline lanes
        let mut active_protocols: Vec<DecoderProtocol> = Vec::new();
        for &proto in DecoderProtocol::all() {
            if self
                .digital_decode
                .symbols
                .iter()
                .any(|s| s.protocol == proto)
            {
                active_protocols.push(proto);
            }
        }
        // If no symbols yet, show at least the primary enabled protocols as placeholder lanes
        if active_protocols.is_empty() {
            for &proto in &[
                DecoderProtocol::CwMorse,
                DecoderProtocol::Dtmf,
                DecoderProtocol::Bell202Aprs,
            ] {
                if self.digital_decode.enabled_protocols.contains(&proto) {
                    active_protocols.push(proto);
                }
            }
        }

        active_protocols
    }

    /// Renders the logic-analyzer timeline lanes, ruler, waveform, and spectrum canvas.
    fn render_digital_decode_canvas(
        &mut self,
        ui: &mut egui::Ui,
        _ctx: &egui::Context,
        palette: &AppPalette,
        width: f32,
        height: f32,
    ) {
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::click_and_drag());
        let painter = ui.painter_at(rect);

        let bg_frame = crate::hex_to_c32(&palette.colors.surface_recessed);
        let border_frame =
            clip_ui::ui_appearance::WorkbenchColors::from_palette(palette).border_subtle;
        let text_f_med = crate::hex_to_c32(&palette.colors.text_secondary);
        let text_f_low = crate::hex_to_c32(&palette.colors.text_muted);
        let accent_base = crate::hex_to_c32(&palette.harmonies.base);
        let accent_playhead = crate::hex_to_c32(&palette.harmonies.complementary);

        // Frame border & background
        painter.rect_filled(rect, CornerRadius::same(8), bg_frame);
        painter.rect_stroke(
            rect,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, border_frame),
            egui::StrokeKind::Middle,
        );

        if self.paint_analysis_placeholder(&painter, rect, text_f_med) {
            return;
        }

        let label_w = 90.0;
        let track_min_x = rect.min.x + label_w;
        let track_max_x = rect.max.x - 6.0;
        let track_width = (track_max_x - track_min_x).max(10.0);

        let active_protocols = self.timeline_protocols();
        let lane_h = 26.0;
        let lane_spacing = 3.0;
        let lanes_total_h = (active_protocols.len() as f32) * (lane_h + lane_spacing);

        let ruler_h = 22.0;
        let scrollbar_h = 12.0;
        let spacing = 4.0;

        let remaining_h =
            (rect.height() - lanes_total_h - ruler_h - scrollbar_h - spacing * 3.0 - 8.0).max(80.0);
        let wave_h = (remaining_h * 0.52).max(40.0);
        let spec_h = (remaining_h * 0.48).max(35.0);

        // Partition rectangles
        let lanes_rect = Rect::from_min_max(
            Pos2::new(rect.min.x, rect.min.y + 4.0),
            Pos2::new(rect.max.x, rect.min.y + 4.0 + lanes_total_h),
        );
        let ruler_rect = Rect::from_min_max(
            Pos2::new(track_min_x, lanes_rect.max.y + spacing),
            Pos2::new(track_max_x, lanes_rect.max.y + spacing + ruler_h),
        );
        let wave_rect = Rect::from_min_max(
            Pos2::new(track_min_x, ruler_rect.max.y + spacing),
            Pos2::new(track_max_x, ruler_rect.max.y + spacing + wave_h),
        );
        let spec_rect = Rect::from_min_max(
            Pos2::new(track_min_x, wave_rect.max.y + spacing),
            Pos2::new(track_max_x, wave_rect.max.y + spacing + spec_h),
        );
        let scroll_rect = Rect::from_min_max(
            Pos2::new(track_min_x, spec_rect.max.y + spacing),
            Pos2::new(track_max_x, spec_rect.max.y + spacing + scrollbar_h),
        );

        let v_start = self.view_start_sec;
        let v_dur = self.view_duration_sec.max(0.0001);

        let time_to_x =
            move |t: f32| -> f32 { track_min_x + ((t - v_start) / v_dur) * track_width };
        let x_to_time =
            move |x: f32| -> f32 { v_start + ((x - track_min_x) / track_width) * v_dur };

        // Interaction Handling
        let mut clicked_chip_idx = None;
        let mut hovered_chip_idx = None;

        if response.hovered() {
            if let Some(mouse_pos) = response.hover_pos() {
                // Check if mouse is hovering over any decoded symbol chips
                for (lane_idx, &proto) in active_protocols.iter().enumerate() {
                    let y_top = lanes_rect.min.y + (lane_idx as f32) * (lane_h + lane_spacing);
                    let y_bot = y_top + lane_h;
                    if mouse_pos.y >= y_top && mouse_pos.y <= y_bot {
                        for (sym_idx, sym) in self.digital_decode.symbols.iter().enumerate() {
                            if sym.protocol != proto {
                                continue;
                            }
                            let font_id = egui::FontId::monospace(10.0);
                            let text_galley =
                                painter.layout_no_wrap(sym.symbol.clone(), font_id, Color32::WHITE);
                            let needed_w = (text_galley.size().x + 14.0).max(22.0);
                            let x_start = time_to_x(sym.start_sec);
                            let x_end = time_to_x(sym.end_sec).max(x_start + needed_w);
                            if mouse_pos.x >= x_start && mouse_pos.x <= x_end {
                                hovered_chip_idx = Some(sym_idx);
                                break;
                            }
                        }
                    }
                }
            }

            // Zoom and Pan handling
            let raw_scroll = clip_ui::ui_ext::wheel_delta(ui.ctx());
            if ui.input(|i| i.modifiers.shift) && (raw_scroll.x + raw_scroll.y).abs() > 0.1 {
                let shifted_scroll = raw_scroll.x + raw_scroll.y;
                let dt = -(shifted_scroll / 50.0) * self.view_duration_sec * 0.12;
                self.pan(dt);
            } else if raw_scroll.y.abs() > 0.1 {
                let is_fine = ui.input(|i| i.modifiers.alt || i.modifiers.ctrl);
                let step_ratio: f32 = if is_fine { 1.025 } else { 1.055 };
                let steps = (raw_scroll.y / 50.0).clamp(-4.0, 4.0);
                let factor = step_ratio.powf(-steps);

                let anchor = if let Some(pos) = response.hover_pos() {
                    x_to_time(pos.x).clamp(0.0, self.duration_sec)
                } else {
                    self.view_start_sec + self.view_duration_sec * 0.5
                };
                self.zoom(factor, anchor);
            }
        }

        if response.clicked_by(egui::PointerButton::Primary)
            && let Some(pos) = response.interact_pointer_pos()
        {
            if scroll_rect.contains(pos) {
                let ratio = (pos.x - scroll_rect.min.x) / scroll_rect.width();
                let target_start = ratio * self.duration_sec - self.view_duration_sec * 0.5;
                let max_start = (self.duration_sec - self.view_duration_sec).max(0.0);
                self.view_start_sec = target_start.clamp(0.0, max_start);
            } else if hovered_chip_idx.is_some() {
                clicked_chip_idx = hovered_chip_idx;
            } else {
                let clicked_t = x_to_time(pos.x).clamp(0.0, self.duration_sec);
                self.seek_to(clicked_t);
            }
        }

        if let Some(idx) = clicked_chip_idx {
            self.digital_decode.selected_symbol = Some(idx);
            let sym = &self.digital_decode.symbols[idx];
            self.seek_to(sym.start_sec);
        }
        self.digital_decode.hovered_symbol = hovered_chip_idx;

        // 1. LOGIC ANALYZER LANES
        for (lane_idx, &proto) in active_protocols.iter().enumerate() {
            let y_top = lanes_rect.min.y + (lane_idx as f32) * (lane_h + lane_spacing);
            let y_bot = y_top + lane_h;
            let lane_rect =
                Rect::from_min_max(Pos2::new(track_min_x, y_top), Pos2::new(track_max_x, y_bot));

            // Lane track background
            painter.rect_filled(
                lane_rect,
                CornerRadius::same(3),
                crate::hex_to_c32_alpha(&palette.colors.surface_panel, 40),
            );
            painter.rect_stroke(
                lane_rect,
                CornerRadius::same(3),
                Stroke::new(
                    1.0_f32,
                    crate::hex_to_c32_alpha(&palette.colors.surface_raised, 30),
                ),
                egui::StrokeKind::Middle,
            );

            // Gutter protocol badge
            let badge_rect = Rect::from_min_max(
                Pos2::new(rect.min.x + 4.0, y_top + 1.0),
                Pos2::new(track_min_x - 6.0, y_bot - 1.0),
            );
            let rgb = proto.chip_color();
            let proto_color = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
            let badge_fill = Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], 40);
            painter.rect_filled(badge_rect, CornerRadius::same(4), badge_fill);
            painter.rect_stroke(
                badge_rect,
                CornerRadius::same(4),
                Stroke::new(1.0_f32, proto_color),
                egui::StrokeKind::Middle,
            );
            painter.text(
                badge_rect.center(),
                egui::Align2::CENTER_CENTER,
                proto.label(),
                egui::FontId::monospace(10.0),
                crate::ui_ext::contrast_text_c32_on(
                    badge_fill,
                    bg_frame,
                    Some(proto_color),
                    palette,
                ),
            );

            // Render symbol chips in this lane
            for (sym_idx, sym) in self.digital_decode.symbols.iter().enumerate() {
                if sym.protocol != proto {
                    continue;
                }
                let is_cw = sym.protocol == DecoderProtocol::CwMorse;
                let font_id = egui::FontId::monospace(10.0);
                let text_galley =
                    painter.layout_no_wrap(sym.symbol.clone(), font_id.clone(), Color32::WHITE);
                let needed_w = (text_galley.size().x + 14.0).max(22.0);
                let x_start = time_to_x(sym.start_sec);
                let x_end = time_to_x(sym.end_sec).max(x_start + needed_w);

                if x_end < track_min_x || x_start > track_max_x {
                    continue;
                }

                let chip_rect = Rect::from_min_max(
                    Pos2::new(x_start.clamp(track_min_x, track_max_x), y_top + 2.0),
                    Pos2::new(x_end.clamp(track_min_x, track_max_x), y_bot - 2.0),
                );

                let is_selected = self.digital_decode.selected_symbol == Some(sym_idx);
                let is_hovered = self.digital_decode.hovered_symbol == Some(sym_idx);

                let fill_alpha = if is_selected {
                    220
                } else if is_hovered {
                    180
                } else {
                    120
                };
                let chip_fill = Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], fill_alpha);
                painter.rect_filled(chip_rect, CornerRadius::same(4), chip_fill);

                let stroke_color = if is_selected {
                    crate::ui_ext::contrast_text_c32_on(chip_fill, bg_frame, None, palette)
                } else if is_hovered {
                    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
                } else {
                    Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], 160)
                };
                painter.rect_stroke(
                    chip_rect,
                    CornerRadius::same(4),
                    Stroke::new(if is_selected { 1.8_f32 } else { 1.0_f32 }, stroke_color),
                    egui::StrokeKind::Middle,
                );

                // Chip label text
                if chip_rect.width() >= 14.0 {
                    let preferred_text = if is_selected {
                        Color32::WHITE
                    } else {
                        crate::hex_to_c32(&palette.colors.text_primary)
                    };
                    let text_color = crate::ui_ext::contrast_text_c32_on(
                        chip_fill,
                        bg_frame,
                        Some(preferred_text),
                        palette,
                    );
                    let label = if chip_rect.width() < needed_w - 6.0 && is_cw {
                        sym.symbol.split_whitespace().next().unwrap_or(&sym.symbol)
                    } else {
                        &sym.symbol
                    };
                    painter.text(
                        chip_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        label,
                        font_id,
                        text_color,
                    );
                }
            }
        }

        // 2. TIME RULER
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(rect.min.x, ruler_rect.min.y),
                Pos2::new(rect.max.x, ruler_rect.max.y),
            ),
            CornerRadius::ZERO,
            bg_frame,
        );
        painter.line_segment(
            [
                Pos2::new(rect.min.x, ruler_rect.max.y),
                Pos2::new(rect.max.x, ruler_rect.max.y),
            ],
            Stroke::new(1.0_f32, border_frame),
        );

        let interval_sec = if v_dur > 120.0 {
            30.0
        } else if v_dur > 30.0 {
            10.0
        } else if v_dur > 10.0 {
            2.0
        } else if v_dur > 2.0 {
            0.5
        } else if v_dur > 0.5 {
            0.1
        } else if v_dur > 0.1 {
            0.02
        } else {
            0.005
        };

        let first_marker = (v_start / interval_sec).floor() * interval_sec;
        let mut t = first_marker;
        let max_t = v_start + v_dur;
        while t <= max_t + interval_sec * 0.5 {
            if t >= v_start {
                let x = time_to_x(t);
                if x >= track_min_x && x <= track_max_x {
                    painter.line_segment(
                        [
                            Pos2::new(x, ruler_rect.max.y),
                            Pos2::new(x, spec_rect.max.y),
                        ],
                        Stroke::new(
                            1.0_f32,
                            crate::hex_to_c32_alpha(&palette.colors.text_muted, 20),
                        ),
                    );
                    painter.line_segment(
                        [
                            Pos2::new(x, ruler_rect.min.y + 12.0),
                            Pos2::new(x, ruler_rect.max.y),
                        ],
                        Stroke::new(
                            1.0_f32,
                            crate::hex_to_c32_alpha(&palette.colors.text_secondary, 80),
                        ),
                    );
                    let label = if interval_sec >= 1.0 {
                        let m = (t / 60.0) as u32;
                        let s = (t % 60.0) as u32;
                        format!("{:02}:{:02}", m, s)
                    } else {
                        let s = t % 60.0;
                        format!("{:05.2}s", s)
                    };
                    painter.text(
                        Pos2::new(x + 3.0, ruler_rect.min.y + 8.0),
                        egui::Align2::LEFT_CENTER,
                        label,
                        egui::FontId::monospace(9.0),
                        text_f_med,
                    );
                }
            }
            t += interval_sec;
        }

        // 3. WAVEFORM ENVELOPE
        painter.rect_filled(wave_rect, CornerRadius::ZERO, bg_frame);
        painter.rect_stroke(
            wave_rect,
            CornerRadius::ZERO,
            Stroke::new(1.0_f32, border_frame),
            egui::StrokeKind::Middle,
        );

        let analysis = self.analysis.as_ref().unwrap();
        let is_stereo = analysis.channels >= 2 && analysis.ch2_samples.is_some();
        let total_frames = analysis.total_frames;
        let sample_rate = analysis.sample_rate as f32;

        let num_bars = (track_width as usize).clamp(100, 1400);
        let bar_w = (track_width / num_bars as f32).max(1.0);
        let ch_count = if is_stereo { 2 } else { 1 };

        for ch_idx in 0..ch_count {
            let (y_base, max_def) = if ch_idx == 0 {
                let half = if is_stereo { wave_h / 2.0 } else { wave_h };
                let base = if is_stereo {
                    wave_rect.min.y + wave_h / 4.0
                } else {
                    wave_rect.center().y
                };
                (base, half * 0.45)
            } else {
                let half = wave_h / 2.0;
                let base = wave_rect.min.y + 3.0 * wave_h / 4.0;
                (base, half * 0.45)
            };

            painter.line_segment(
                [
                    Pos2::new(track_min_x, y_base),
                    Pos2::new(track_max_x, y_base),
                ],
                Stroke::new(1.0_f32, border_frame),
            );

            let mut mesh = egui::Mesh::default();
            for b in 0..num_bars {
                let bar_x = track_min_x + b as f32 * bar_w;
                let t_start = x_to_time(bar_x);
                let t_end = x_to_time(bar_x + bar_w);

                let f_s = ((t_start * sample_rate) as usize).min(total_frames);
                let f_e = (((t_end * sample_rate) as usize) + 1).min(total_frames);

                let (min_s, max_s, block_col) = analysis.query_peaks(ch_idx, f_s, f_e);
                let bar_col = Color32::from_rgb(block_col[0], block_col[1], block_col[2]);

                let y_top = y_base - max_s * max_def;
                let y_bot = y_base - min_s * max_def;
                let h = (y_bot - y_top).max(1.0);

                mesh.add_colored_rect(
                    Rect::from_min_size(Pos2::new(bar_x, y_top), Vec2::new(bar_w.max(1.0), h)),
                    bar_col,
                );
            }
            painter.add(egui::Shape::mesh(mesh));
        }

        // Gutter channel labels
        if is_stereo {
            let half = wave_h / 2.0;
            painter.text(
                Pos2::new(track_min_x - 8.0, wave_rect.min.y + half * 0.5),
                egui::Align2::RIGHT_CENTER,
                "L",
                egui::FontId::proportional(11.0),
                accent_base,
            );
            painter.text(
                Pos2::new(track_min_x - 8.0, wave_rect.min.y + half * 1.5),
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

        // 4. SPECTROGRAM HEATMAP
        painter.rect_filled(spec_rect, CornerRadius::ZERO, bg_frame);
        let show_placeholder = crate::ui_ext::debounced_busy(
            painter.ctx(),
            egui::Id::unique("decode_spectrum"),
            self.spectrogram_texture.is_none(),
            crate::ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        if let Some(ref tex) = self.spectrogram_texture {
            let total_dur = self.duration_sec.max(0.01);
            let u_start = (v_start / total_dur).clamp(0.0, 1.0);
            let u_end = ((v_start + v_dur) / total_dur).clamp(0.0, 1.0);
            let uv = Rect::from_min_max(Pos2::new(u_start, 0.0), Pos2::new(u_end, 1.0));
            painter.image(tex.id(), spec_rect, uv, Color32::WHITE);
        } else if show_placeholder {
            crate::icons::Icon::Hourglass.paint_text(
                &painter,
                spec_rect.center(),
                egui::Align2::CENTER_CENTER,
                "Generating spectrogram…",
                egui::FontId::proportional(12.0),
                text_f_low,
            );
        }
        painter.rect_stroke(
            spec_rect,
            CornerRadius::ZERO,
            Stroke::new(1.0_f32, border_frame),
            egui::StrokeKind::Middle,
        );

        // Spectrogram frequency ticks in gutter
        let nyquist = analysis.sample_rate as f32 * 0.5;
        let freq_labels = [(10_000.0, "10k"), (5_000.0, "5k"), (1_000.0, "1k")];
        for (frequency, lbl) in freq_labels {
            if frequency >= nyquist {
                continue;
            }
            let y = spec_rect.max.y - (frequency / nyquist) * spec_h;
            painter.text(
                Pos2::new(track_min_x - 8.0, y),
                egui::Align2::RIGHT_CENTER,
                lbl,
                egui::FontId::monospace(9.0),
                text_f_med,
            );
            painter.line_segment(
                [Pos2::new(track_min_x, y), Pos2::new(track_max_x, y)],
                Stroke::new(1.0_f32, border_frame),
            );
        }

        // 5. HIGHLIGHT BAND OVER WAVEFORM & SPECTRUM FOR ACTIVE / HOVERED SYMBOL
        let highlight_idx = self
            .digital_decode
            .hovered_symbol
            .or(self.digital_decode.selected_symbol);
        if let Some(idx) = highlight_idx
            && let Some(sym) = self.digital_decode.symbols.get(idx)
        {
            let x_start = time_to_x(sym.start_sec).clamp(track_min_x, track_max_x);
            let x_end = time_to_x(sym.end_sec).clamp(track_min_x, track_max_x);
            let rgb = sym.protocol.chip_color();
            let highlight_col = Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], 65);
            let border_col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);

            let highlight_rect = Rect::from_min_max(
                Pos2::new(x_start, ruler_rect.max.y),
                Pos2::new(x_end.max(x_start + 2.0), spec_rect.max.y),
            );
            painter.rect_filled(highlight_rect, CornerRadius::ZERO, highlight_col);
            painter.line_segment(
                [
                    Pos2::new(x_start, ruler_rect.max.y),
                    Pos2::new(x_start, spec_rect.max.y),
                ],
                Stroke::new(1.8_f32, border_col),
            );
            painter.line_segment(
                [
                    Pos2::new(x_end, ruler_rect.max.y),
                    Pos2::new(x_end, spec_rect.max.y),
                ],
                Stroke::new(1.8_f32, border_col),
            );

            // Floating tooltip chip over hovered symbol
            if self.digital_decode.hovered_symbol == Some(idx) {
                let desc = sym.details.as_deref().unwrap_or(&sym.symbol);
                egui::Tooltip::for_widget(&response).show(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("[{}]", sym.protocol.label()))
                                .strong()
                                .color(clip_ui::ui_ext::trace_ink(
                                    ui.visuals().window_fill,
                                    border_col,
                                )),
                        );
                        ui.label(
                            egui::RichText::new(&sym.symbol)
                                .strong()
                                .color(ui.visuals().strong_text_color()),
                        );
                    });
                    ui.label(
                        egui::RichText::new(format!(
                            "Time: {:.3}s - {:.3}s ({:.1} ms) • Confidence: {:.0}%",
                            sym.start_sec,
                            sym.end_sec,
                            (sym.end_sec - sym.start_sec) * 1000.0,
                            sym.confidence * 100.0
                        ))
                        .monospace()
                        .color(crate::hex_to_c32(&palette.colors.text_secondary)),
                    );
                    if !desc.is_empty() {
                        ui.label(
                            egui::RichText::new(desc)
                                .color(crate::hex_to_c32(&palette.colors.text_primary)),
                        );
                    }
                });
            }
        }

        // 6. VIEWPORT SCROLLBAR / PAN TRACK
        painter.rect_filled(scroll_rect, CornerRadius::same(3), bg_frame);
        painter.rect_stroke(
            scroll_rect,
            CornerRadius::same(3),
            Stroke::new(1.0_f32, border_frame),
            egui::StrokeKind::Middle,
        );

        let total_dur = self.duration_sec.max(0.01);
        let thumb_x = scroll_rect.min.x + (v_start / total_dur) * scroll_rect.width();
        let thumb_w = ((v_dur / total_dur) * scroll_rect.width()).clamp(16.0, scroll_rect.width());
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

        // 7. UNIFIED PLAYHEAD CURSOR
        let playhead_x = time_to_x(self.current_time_sec);
        if playhead_x >= track_min_x && playhead_x <= track_max_x {
            painter.line_segment(
                [
                    Pos2::new(playhead_x, lanes_rect.min.y),
                    Pos2::new(playhead_x, spec_rect.max.y),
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
    }

    /// Renders the toolbar controls and dual transcript tabs below the timeline canvas.
    fn render_digital_decode_transcript(
        &mut self,
        ui: &mut egui::Ui,
        _ctx: &egui::Context,
        palette: &AppPalette,
    ) {
        let text_f_med = crate::hex_to_c32(&palette.colors.text_secondary);
        let accent_base = crate::hex_to_c32(&palette.harmonies.base);

        // Top Toolbar: Scan button, protocol toggles, playback controls, and summary
        ui.horizontal(|ui| {
            // Play/Pause button
            let (play_label, play_icon) = if self.is_playing {
                ("Pause", Icon::Pause)
            } else {
                ("Play", Icon::Play)
            };
            let play_width = crate::ui_ext::equal_button_width(ui, &["Play", "Pause"], true);
            if ui
                .add(
                    clip_ui::buttons::ButtonRole::Secondary
                        .button_with_icon(Some(play_icon), play_label, palette)
                        .min_size(Vec2::new(play_width, crate::ui_ext::CONTROL_HEIGHT)),
                )
                .on_hover_text("Play / Pause audio (Space)")
                .clicked()
            {
                if self.is_playing {
                    self.pause();
                } else {
                    self.play();
                }
            }

            ui.separator();

            // Re-scan button
            let (scan_label, scan_icon) = if self.digital_decode.in_progress {
                ("Scanning…", None)
            } else {
                ("Re-scan Buffer", Some(Icon::RotateCw))
            };
            let scan_width =
                crate::ui_ext::equal_button_width(ui, &["Re-scan Buffer", "Scanning…"], true);
            if ui
                .add_enabled(
                    !self.digital_decode.in_progress && self.analysis.is_some(),
                    clip_ui::buttons::ButtonRole::Secondary
                        .button_with_icon(scan_icon, scan_label, palette)
                        .min_size(Vec2::new(scan_width, crate::ui_ext::CONTROL_HEIGHT)),
                )
                .clicked()
            {
                self.start_digital_decode();
            }
            crate::ui_ext::loading_icon_slot(
                ui,
                ui.scope_id().with("digital_decode_scan_busy"),
                self.digital_decode.in_progress,
                "Decoding digital signals…",
            );

            // Protocol enable toggles
            ui.label(egui::RichText::new("Demodulators:").color(text_f_med));
            for &proto in &[
                DecoderProtocol::CwMorse,
                DecoderProtocol::Dtmf,
                DecoderProtocol::Bell202Aprs,
                DecoderProtocol::Ft8,
                DecoderProtocol::Wspr,
            ] {
                let is_enabled = self.digital_decode.enabled_protocols.contains(&proto);
                let mut enabled = is_enabled;
                let rgb = proto.chip_color();
                let col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                let controls_surface = ui.visuals().panel_fill;
                let label_text =
                    egui::RichText::new(proto.label()).color(crate::ui_ext::contrast_text_c32_on(
                        controls_surface,
                        controls_surface,
                        Some(if is_enabled { col } else { text_f_med }),
                        palette,
                    ));
                if ui.checkbox(&mut enabled, label_text).changed() {
                    if enabled {
                        self.digital_decode.enabled_protocols.insert(proto);
                    } else {
                        self.digital_decode.enabled_protocols.remove(&proto);
                    }
                    self.start_digital_decode();
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(ref msg) = self.digital_decode.status_msg {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(msg)
                                .monospace()
                                .color(crate::hex_to_c32(&palette.diff_add)),
                        )
                        .truncate(),
                    )
                    .on_hover_text(msg);
                }
            });
        });

        ui.add_space(crate::ui_ext::SPACE_XS);

        // Transcript Panel Tabs & Filter Bar
        ui.horizontal_wrapped(|ui| {
            let tabs = [
                crate::ui_tabs::Tab::new(TranscriptTab::Plaintext, "Plaintext Transcript"),
                crate::ui_tabs::Tab::new(
                    TranscriptTab::StructuredEvents,
                    "Structured Events Table",
                ),
            ];
            if let Some(tab) = crate::ui_tabs::TabBar::new(
                "decode_transcript",
                self.digital_decode.transcript_tab,
                &tabs,
                palette,
            )
            .show(ui)
            {
                self.digital_decode.transcript_tab = tab;
            }

            ui.add_space(16.0);
            ui.label(egui::RichText::new("Filter:").color(text_f_med));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Copy transcript to clipboard button
                if ui
                    .add(clip_ui::buttons::ButtonRole::Secondary.button_with_icon(
                        Some(Icon::Copy),
                        "Copy Transcript",
                        palette,
                    ))
                    .on_hover_text("Copy decoded text to clipboard")
                    .clicked()
                {
                    let mut transcript_text = String::new();
                    for &proto in DecoderProtocol::all() {
                        let proto_symbols: Vec<&DecodedSymbol> = self
                            .digital_decode
                            .symbols
                            .iter()
                            .filter(|s| s.protocol == proto)
                            .collect();
                        if !proto_symbols.is_empty() {
                            transcript_text.push_str(&format!("=== {} ===\n", proto.label()));
                            for sym in proto_symbols {
                                if let Some(ref details) = sym.details {
                                    transcript_text.push_str(&format!(
                                        "[{:.3}s - {:.3}s] {}: {}\n",
                                        sym.start_sec, sym.end_sec, sym.symbol, details
                                    ));
                                } else {
                                    transcript_text.push_str(&format!(
                                        "[{:.3}s - {:.3}s] {}\n",
                                        sym.start_sec, sym.end_sec, sym.symbol
                                    ));
                                }
                            }
                            transcript_text.push('\n');
                        }
                    }
                    ui.ctx().copy_text(transcript_text);
                    self.status_toast = Some((
                        crate::ui_ext::StatusMessage::new(
                            crate::icons::Icon::Copy,
                            "Copied decoded transcript to clipboard".to_string(),
                        ),
                        ui.input(|i| i.time),
                    ));
                }
                let filter_width = ui.available_width().max(120.0);
                ui.add_sized(
                    egui::vec2(filter_width, crate::ui_ext::CONTROL_HEIGHT),
                    egui::TextEdit::singleline(&mut self.digital_decode.filter_text)
                        .font(egui::FontId::proportional(crate::ui_ext::BODY_FONT_SIZE)),
                );
            });
        });

        ui.separator();

        let filter_query = self.digital_decode.filter_text.trim().to_lowercase();
        let mut seek_to_time = None;

        match self.digital_decode.transcript_tab {
            TranscriptTab::Plaintext => {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let active_protocols: Vec<DecoderProtocol> = DecoderProtocol::all()
                            .iter()
                            .copied()
                            .filter(|&proto| {
                                self.digital_decode
                                    .symbols
                                    .iter()
                                    .any(|s| s.protocol == proto)
                            })
                            .collect();

                        if active_protocols.is_empty() {
                            crate::ui_ext::empty_state(
                                ui,
                                crate::icons::Icon::Info,
                                "No digital signals detected in buffer.",
                                None,
                                palette,
                            );
                            return;
                        }

                        for proto in active_protocols {
                            let symbols: Vec<(usize, &DecodedSymbol)> = self
                                .digital_decode
                                .symbols
                                .iter()
                                .enumerate()
                                .filter(|(_, s)| s.protocol == proto)
                                .filter(|(_, s)| {
                                    filter_query.is_empty()
                                        || s.symbol.to_lowercase().contains(&filter_query)
                                        || s.details
                                            .as_ref()
                                            .map(|d| d.to_lowercase().contains(&filter_query))
                                            .unwrap_or(false)
                                })
                                .collect();

                            if symbols.is_empty() {
                                continue;
                            }

                            let rgb = proto.chip_color();
                            let col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);

                            ui.group(|ui| {
                                ui.horizontal(|ui| {
                                    let (dot, _) = ui.allocate_exact_size(
                                        egui::Vec2::splat(8.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().circle_filled(dot.center(), 4.0, col);
                                    ui.label(egui::RichText::new(proto.label()).strong().color(
                                        crate::ui_ext::contrast_text_c32_on(
                                            ui.visuals().panel_fill,
                                            ui.visuals().panel_fill,
                                            Some(col),
                                            palette,
                                        ),
                                    ));
                                    ui.label(
                                        egui::RichText::new(format!("({} symbols)", symbols.len()))
                                            .color(text_f_med),
                                    );
                                });

                                ui.horizontal_wrapped(|ui| {
                                    for (orig_idx, sym) in symbols {
                                        let resp = clip_ui::buttons::choice(
                                            ui,
                                            &mut self.digital_decode.selected_symbol,
                                            Some(orig_idx),
                                            egui::RichText::new(&sym.symbol).monospace(),
                                        )
                                        .on_hover_ui(|ui| {
                                            ui.label(format!(
                                                "{:.3}s - {:.3}s (confidence: {:.0}%)",
                                                sym.start_sec,
                                                sym.end_sec,
                                                sym.confidence * 100.0
                                            ));
                                            if let Some(ref d) = sym.details {
                                                ui.label(d);
                                            }
                                        });

                                        if resp.clicked() {
                                            seek_to_time = Some(sym.start_sec);
                                        }
                                    }
                                });
                            });
                            ui.add_space(crate::ui_ext::SPACE_XS);
                        }
                    });
            }
            TranscriptTab::StructuredEvents => {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let filtered_symbols: Vec<(usize, &DecodedSymbol)> = self
                            .digital_decode
                            .symbols
                            .iter()
                            .enumerate()
                            .filter(|(_, s)| {
                                filter_query.is_empty()
                                    || s.symbol.to_lowercase().contains(&filter_query)
                                    || s.details
                                        .as_ref()
                                        .map(|d| d.to_lowercase().contains(&filter_query))
                                        .unwrap_or(false)
                            })
                            .collect();

                        if filtered_symbols.is_empty() {
                            crate::ui_ext::empty_state(
                                ui,
                                crate::icons::Icon::Search,
                                "No matching event records.",
                                None,
                                palette,
                            );
                            return;
                        }

                        egui::Grid::new("digital_decode_events_grid")
                            .striped(true)
                            .min_col_width(60.0)
                            .spacing([12.0, 4.0])
                            .show(ui, |ui| {
                                // Table Header
                                ui.label(egui::RichText::new("Time Range").strong());
                                ui.label(egui::RichText::new("Protocol").strong());
                                ui.label(egui::RichText::new("Symbol").strong());
                                ui.label(egui::RichText::new("Payload / Details").strong());
                                ui.label(egui::RichText::new("Confidence").strong());
                                ui.label(egui::RichText::new("Action").strong());
                                ui.end_row();

                                for (orig_idx, sym) in filtered_symbols {
                                    let is_selected =
                                        self.digital_decode.selected_symbol == Some(orig_idx);
                                    let rgb = sym.protocol.chip_color();
                                    let proto_col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);

                                    // Time
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{:02}:{:05.2} - {:02}:{:05.2}",
                                            (sym.start_sec / 60.0) as u32,
                                            sym.start_sec % 60.0,
                                            (sym.end_sec / 60.0) as u32,
                                            sym.end_sec % 60.0
                                        ))
                                        .monospace(),
                                    );

                                    // Protocol
                                    ui.label(
                                        egui::RichText::new(sym.protocol.label()).strong().color(
                                            crate::ui_ext::contrast_text_c32_on(
                                                ui.visuals().panel_fill,
                                                ui.visuals().panel_fill,
                                                Some(proto_col),
                                                palette,
                                            ),
                                        ),
                                    );

                                    // Symbol
                                    ui.label(
                                        egui::RichText::new(&sym.symbol)
                                            .monospace()
                                            .strong()
                                            .color(if is_selected {
                                                accent_base
                                            } else {
                                                crate::hex_to_c32(&palette.colors.text_primary)
                                            }),
                                    );

                                    // Details
                                    ui.label(sym.details.as_deref().unwrap_or("—"));

                                    // Confidence
                                    ui.label(format!("{:.0}%", sym.confidence * 100.0));

                                    // Action button: Seek & Play
                                    if ui
                                        .add(crate::ui_ext::icon_button(
                                            Icon::Play,
                                            12.0,
                                            crate::hex_to_c32(&palette.colors.surface_panel),
                                            None,
                                            palette,
                                        ))
                                        .on_hover_text("Seek to timestamp")
                                        .clicked()
                                    {
                                        self.digital_decode.selected_symbol = Some(orig_idx);
                                        seek_to_time = Some(sym.start_sec);
                                    }

                                    ui.end_row();
                                }
                            });
                    });
            }
        }

        if let Some(t) = seek_to_time {
            self.seek_to(t);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::thread;

    fn batch(label: &str, time: f32) -> DigitalDecodeMsg {
        DigitalDecodeMsg::Batch(vec![DecodedSymbol {
            protocol: DecoderProtocol::Dtmf,
            symbol: label.to_owned(),
            start_sec: time,
            end_sec: time + 0.1,
            confidence: 1.0,
            details: None,
        }])
    }

    #[test]
    fn bounded_progress_channel_backpressures_without_losing_fifo_results() {
        let (tx, rx) = digital_decode_progress_channel();
        assert!(send_digital_decode_progress(&tx, DigitalDecodeMsg::Started));
        assert!(send_digital_decode_progress(&tx, batch("one", 1.0)));

        let (attempt_tx, attempt_rx) = channel();
        let (sent_tx, sent_rx) = channel();
        let producer = thread::spawn(move || {
            attempt_tx.send(()).unwrap();
            let sent = send_digital_decode_progress(&tx, batch("two", 2.0));
            sent_tx.send(sent).unwrap();
        });

        // The queue is full, so the producer cannot report completion until
        // polling frees a slot.
        attempt_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(matches!(sent_rx.try_recv(), Err(TryRecvError::Empty)));
        assert!(matches!(rx.recv().unwrap(), DigitalDecodeMsg::Started));
        assert!(sent_rx.recv_timeout(Duration::from_secs(1)).unwrap());
        producer.join().unwrap();

        let mut labels = Vec::new();
        while let Ok(DigitalDecodeMsg::Batch(symbols)) = rx.try_recv() {
            labels.extend(symbols.into_iter().map(|symbol| symbol.symbol));
        }
        assert_eq!(labels, ["one", "two"]);
    }

    #[test]
    fn dropping_progress_receiver_unblocks_a_blocked_producer() {
        let (tx, rx) = digital_decode_progress_channel();
        assert!(send_digital_decode_progress(&tx, DigitalDecodeMsg::Started));
        assert!(send_digital_decode_progress(&tx, batch("queued", 1.0)));

        let (attempt_tx, attempt_rx) = channel();
        let (result_tx, result_rx) = channel();
        let producer = thread::spawn(move || {
            attempt_tx.send(()).unwrap();
            result_tx
                .send(send_digital_decode_progress(&tx, batch("blocked", 2.0)))
                .unwrap();
        });
        attempt_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(matches!(result_rx.try_recv(), Err(TryRecvError::Empty)));

        // This is the receiver-drop action used by cancel_digital_decode.
        drop(rx);
        assert!(!result_rx.recv_timeout(Duration::from_secs(1)).unwrap());
        producer.join().unwrap();
    }

    #[test]
    fn switching_modes_keeps_bounded_decode_progress_draining() {
        let ctx = egui::Context::default();
        crate::ui_ext::configure_workbench_style(&ctx);
        let palette =
            crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
        let mut state = AudioPreviewState::new(
            PathBuf::from("/__little_clip_missing_audio_decode_mode__.wav"),
            "test.wav".to_owned(),
        );
        state.active_mode = AudioToolMode::DigitalDecode;
        state.digital_decode.has_started_initial_scan = true;

        let (tx, rx) = digital_decode_progress_channel();
        state.digital_decode.rx = Some(rx);
        state.digital_decode.in_progress = true;
        assert!(send_digital_decode_progress(&tx, DigitalDecodeMsg::Started));
        assert!(send_digital_decode_progress(&tx, batch("one", 1.0)));

        let (attempt_tx, attempt_rx) = channel();
        let (result_tx, result_rx) = channel();
        let producer = thread::spawn(move || {
            attempt_tx.send(()).unwrap();
            for message in [
                batch("two", 2.0),
                batch("three", 3.0),
                DigitalDecodeMsg::Done(0.1),
            ] {
                if !send_digital_decode_progress(&tx, message) {
                    result_tx.send(false).unwrap();
                    return;
                }
            }
            result_tx.send(true).unwrap();
        });
        attempt_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(matches!(result_rx.try_recv(), Err(TryRecvError::Empty)));

        let mut close_requested = false;
        let _ = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::I,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        state.render_ui(ui, ctx, &palette, &mut close_requested);
                    })
                });
            },
        );
        assert_eq!(state.active_mode, AudioToolMode::Inspect);
        assert!(!close_requested);

        let deadline = Instant::now() + Duration::from_secs(1);
        while state.digital_decode.in_progress && Instant::now() < deadline {
            let _ = ctx.run_logic(&egui::RawInput::default(), |ctx| state.tick(ctx));
            thread::yield_now();
        }
        assert!(result_rx.recv_timeout(Duration::from_secs(1)).unwrap());
        producer.join().unwrap();
        assert!(!state.digital_decode.in_progress);
        assert_eq!(state.active_mode, AudioToolMode::Inspect);
        assert_eq!(
            state
                .digital_decode
                .symbols
                .iter()
                .map(|symbol| symbol.symbol.as_str())
                .collect::<Vec<_>>(),
            ["one", "two", "three"]
        );
        assert_eq!(
            state.digital_decode.status_msg.as_deref(),
            Some("Decoded 3 symbols in 0.10s")
        );
    }

    fn composite(fill: Color32, surface: Color32) -> Color32 {
        let foreground = egui::Rgba::from(fill);
        let background = egui::Rgba::from(surface);
        let remaining = 1.0 - foreground.a();
        Color32::from(egui::Rgba::from_rgb(
            foreground.r() + background.r() * remaining,
            foreground.g() + background.g() * remaining,
            foreground.b() + background.b() * remaining,
        ))
    }

    fn contrast(a: Color32, b: Color32) -> f32 {
        little_clip_core::palette::contrast_ratio((a.r(), a.g(), a.b()), (b.r(), b.g(), b.b()))
    }

    #[test]
    fn digital_decode_state_initializes_with_all_protocols_enabled() {
        let state = DigitalDecodeState::default();
        assert!(!state.in_progress);
        assert!(state.symbols.is_empty());
        assert_eq!(state.transcript_tab, TranscriptTab::Plaintext);
        assert_eq!(state.enabled_protocols.len(), DecoderProtocol::all().len());
    }

    #[test]
    fn transcript_tabs_toggle_correctly() {
        assert_eq!(TranscriptTab::default(), TranscriptTab::Plaintext);
        let tab = TranscriptTab::StructuredEvents;
        assert_ne!(tab, TranscriptTab::Plaintext);
    }

    #[test]
    fn rendered_copy_transcript_button_copies_exact_seeded_text() {
        let directory = tempfile::tempdir().unwrap();
        let mut state = AudioPreviewState::new(
            directory.path().join("missing-audio.wav"),
            "copy-transcript-test.wav".into(),
        );
        state.cancel_session_analysis();
        state.digital_decode.symbols.push(DecodedSymbol {
            protocol: DecoderProtocol::Dtmf,
            symbol: "5".into(),
            start_sec: 1.0,
            end_sec: 1.25,
            confidence: 0.9,
            details: Some("fixture payload".into()),
        });

        let ctx = egui::Context::default();
        let palette = AppPalette::default();
        let mut time = 0.0;
        let mut render = |state: &mut AudioPreviewState, events: Vec<egui::Event>| {
            time += 0.1;
            clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 800.0),
                    )),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            state.render_digital_decode_transcript(ui, ctx, &palette);
                        })
                    });
                },
            )
        };

        let initial = render(&mut state, Vec::new());
        let copy_position = initial
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.text().contains("Copy Transcript") => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                _ => None,
            })
            .expect("rendered Copy Transcript button label");
        render(&mut state, vec![egui::Event::PointerMoved(copy_position)]);
        render(
            &mut state,
            vec![
                egui::Event::PointerMoved(copy_position),
                egui::Event::PointerButton {
                    pos: copy_position,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let copied = render(
            &mut state,
            vec![
                egui::Event::PointerMoved(copy_position),
                egui::Event::PointerButton {
                    pos: copy_position,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );

        assert_eq!(
            clip_ui::test_support::copied_text(&copied.platform_output),
            "=== DTMF ===\n[1.000s - 1.250s] 5: fixture payload\n\n"
        );
        state.cancel_session_analysis();
    }

    #[test]
    fn protocol_labels_meet_contrast_on_controls_and_timeline_chips() {
        for appearance in [
            little_clip_core::config::WorkbenchAppearance::Dark,
            little_clip_core::config::WorkbenchAppearance::Light,
        ] {
            let palette = crate::ui_appearance::palette(appearance);
            let colors = crate::ui_appearance::WorkbenchColors::from_palette(&palette);

            for &protocol in DecoderProtocol::all() {
                let rgb = protocol.chip_color();
                let protocol_color = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                let control_text = crate::ui_ext::contrast_text_c32_on(
                    colors.panel,
                    colors.panel,
                    Some(protocol_color),
                    &palette,
                );
                assert!(
                    contrast(colors.panel, control_text) >= 4.5,
                    "{appearance:?} {:?} control label lacks contrast",
                    protocol
                );

                let badge_fill = Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], 40);
                let badge_text = crate::ui_ext::contrast_text_c32_on(
                    badge_fill,
                    colors.canvas,
                    Some(protocol_color),
                    &palette,
                );
                assert!(
                    contrast(composite(badge_fill, colors.canvas), badge_text) >= 4.5,
                    "{appearance:?} {:?} timeline label lacks contrast",
                    protocol
                );

                for alpha in [120, 180, 220] {
                    let chip_fill = Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], alpha);
                    let chip_text = crate::ui_ext::contrast_text_c32_on(
                        chip_fill,
                        colors.canvas,
                        Some(colors.text_primary),
                        &palette,
                    );
                    assert!(
                        contrast(composite(chip_fill, colors.canvas), chip_text) >= 4.5,
                        "{appearance:?} {:?} symbol chip lacks contrast at alpha {alpha}",
                        protocol
                    );
                }
            }
        }
    }
}
