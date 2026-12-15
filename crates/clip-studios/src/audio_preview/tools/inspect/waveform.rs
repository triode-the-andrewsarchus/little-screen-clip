use super::super::waveform_geometry::{WaveformFrames, valid_time_window};
use super::*;

mod input;
mod paint;

impl AudioPreviewState {
    pub(in crate::audio_preview) fn render_waveform_canvas(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &AppPalette,
        width: f32,
        height: f32,
    ) {
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::click_and_drag());
        let painter = ui.painter_at(rect);

        let colors = WaveformColors::from_palette(palette);
        painter.rect_filled(rect, CornerRadius::same(8), colors.bg_frame);
        painter.rect_stroke(
            rect,
            CornerRadius::same(8),
            Stroke::new(1.0, colors.border_frame),
            egui::StrokeKind::Middle,
        );
        if self.paint_analysis_placeholder(&painter, rect, colors.text_f_med)
            || !valid_time_window(
                self.view_start_sec,
                self.view_duration_sec,
                self.duration_sec,
            )
            || self
                .edited_waveform
                .as_ref()
                .or(self.analysis.as_ref())
                .is_none_or(|analysis| {
                    analysis.sample_rate == 0
                        || analysis.total_frames == 0
                        || analysis.ch1_samples.is_empty()
                })
        {
            return;
        }

        let canvas = WaveformCanvas::new(rect);
        let channel_header_hovered = self.active_mode == AudioToolMode::ChannelTools
            && self.render_channel_headers(ui, palette, canvas.track_rect);
        self.handle_normalize_shortcut(
            ui,
            ctx,
            &response,
            canvas.selection_rect(),
            canvas.track_min_x,
            canvas.track_width,
        );
        self.interact_waveform(ui, &response, canvas, channel_header_hovered);
        if self.active_mode == AudioToolMode::ChannelTools {
            self.paint_channel_canvas(ctx, &painter, palette, canvas.track_rect);
            return;
        }
        self.paint_waveform_tracks(
            ui,
            ctx,
            &response,
            WaveformPaint {
                painter: &painter,
                palette,
                colors,
                canvas,
                start: self.view_start_sec,
                duration: self.view_duration_sec.max(0.0001),
            },
        );
    }

    fn paint_waveform_tracks(
        &mut self,
        ui: &egui::Ui,
        ctx: &egui::Context,
        response: &egui::Response,
        frame: WaveformPaint<'_>,
    ) {
        if !valid_time_window(frame.start, self.view_duration_sec, self.duration_sec) {
            return;
        }
        let Some(frames) = self.analysis.as_ref().and_then(|source| {
            WaveformFrames::new(
                self.edited_waveform.as_ref().unwrap_or(source),
                frame.start,
                frame.duration,
            )
        }) else {
            return;
        };
        let regions = self.region_edits();
        self.paint_waveform_ruler(&frame);
        self.paint_waveform_samples(&frame, &frames, &regions);
        self.paint_waveform_spectrum(ctx, &frame, &regions);
        self.paint_waveform_chords(&frame, response);
        self.paint_waveform_scrollbar(&frame);
        self.paint_waveform_selection(&frame, response);
        self.paint_waveform_playhead(&frame);
        self.update_waveform_cursor(ui, &frame, response);
    }

    fn near_waveform_handle(&self, canvas: WaveformCanvas, x: f32, radius: f32) -> bool {
        let nearby = |range| self.waveform_handle(canvas, x, range, radius).is_some();
        match self.selection_mode {
            SelectionMode::Single => self.selection.is_some_and(nearby),
            SelectionMode::Multi => self.multi_selections.iter().copied().any(nearby),
        }
    }
    fn waveform_handle(
        &self,
        canvas: WaveformCanvas,
        x: f32,
        range: (f32, f32),
        radius: f32,
    ) -> Option<bool> {
        [range.0, range.1]
            .into_iter()
            .enumerate()
            .find_map(|(index, time)| {
                let screen = canvas.x_at(time, self.view_start_sec, self.view_duration_sec);
                ((x - screen).abs() <= radius).then_some(index == 0)
            })
    }
}

#[derive(Clone, Copy)]
struct WaveformCanvas {
    rect: Rect,
    track_rect: Rect,
    ruler_rect: Rect,
    wave_rect: Rect,
    spec_rect: Rect,
    strip_rect: Rect,
    scroll_rect: Rect,
    track_min_x: f32,
    track_max_x: f32,
    track_width: f32,
    wave_h: f32,
}

impl WaveformCanvas {
    fn new(rect: Rect) -> Self {
        let track_min_x = rect.min.x + 48.0;
        let track_max_x = rect.max.x - 6.0;
        let track_width = (track_max_x - track_min_x).max(10.0);
        let track_rect = Rect::from_min_max(
            Pos2::new(track_min_x, rect.min.y),
            Pos2::new(track_max_x, rect.max.y),
        );
        let [ruler_rect, wave_rect, spec_rect, strip_rect, scroll_rect] =
            layout::AudioWorkspace::inspect_timeline_rects(track_rect);
        Self {
            rect,
            track_rect,
            ruler_rect,
            wave_rect,
            spec_rect,
            strip_rect,
            scroll_rect,
            track_min_x,
            track_max_x,
            track_width,
            wave_h: wave_rect.height(),
        }
    }

    fn selection_rect(self) -> Rect {
        Rect::from_min_max(
            Pos2::new(self.track_min_x, self.ruler_rect.max.y),
            Pos2::new(self.track_max_x, self.strip_rect.max.y),
        )
    }

    fn time_at(self, x: f32, start: f32, duration: f32) -> f32 {
        start + ((x - self.track_min_x) / self.track_width) * duration
    }

    fn x_at(self, time: f32, start: f32, duration: f32) -> f32 {
        AudioViewport {
            start_sec: start,
            duration_sec: duration.max(0.0001),
        }
        .time_to_x(time, self.track_min_x, self.track_width)
    }
}

#[derive(Clone, Copy)]
struct WaveformColors {
    bg_frame: Color32,
    border_frame: Color32,
    text_f_med: Color32,
    text_f_low: Color32,
    accent_base: Color32,
    accent_playhead: Color32,
    transient_col: Color32,
}

impl WaveformColors {
    fn from_palette(palette: &AppPalette) -> Self {
        Self {
            bg_frame: crate::hex_to_c32(&palette.colors.surface_recessed),
            border_frame: clip_ui::ui_appearance::WorkbenchColors::from_palette(palette)
                .border_subtle,
            text_f_med: crate::hex_to_c32(&palette.colors.text_secondary),
            text_f_low: crate::hex_to_c32(&palette.colors.text_muted),
            accent_base: crate::hex_to_c32(&palette.harmonies.base),
            accent_playhead: crate::hex_to_c32(&palette.harmonies.complementary),
            transient_col: crate::hex_to_c32(&palette.diff_mod),
        }
    }
}

struct WaveformPaint<'a> {
    painter: &'a egui::Painter,
    palette: &'a AppPalette,
    colors: WaveformColors,
    canvas: WaveformCanvas,
    start: f32,
    duration: f32,
}

impl WaveformPaint<'_> {
    fn x_at(&self, time: f32) -> f32 {
        self.canvas.x_at(time, self.start, self.duration)
    }

    fn time_at(&self, x: f32) -> f32 {
        self.canvas.time_at(x, self.start, self.duration)
    }
}
