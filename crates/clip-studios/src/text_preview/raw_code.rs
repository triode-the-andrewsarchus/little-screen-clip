use super::*;

impl TextPreviewState {
    pub(super) fn source_fragment(&self, row: usize) -> (CodeFragment, &str) {
        let fragment = self.code_fragments[row];
        (
            fragment,
            &self.content[fragment.start_byte..fragment.end_byte],
        )
    }

    /// Measure a small batch per frame. Long logical lines are split into
    /// bounded UTF-8 fragments before they reach egui's text shaper.
    pub(super) fn measure_code_rows(
        &mut self,
        ui: &egui::Ui,
        width: f32,
        minimum_height: f32,
        font: &FontId,
    ) {
        let started = std::time::Instant::now();
        for _ in 0..64 {
            let row = self.code_rows.next_measurement;
            if row >= self.code_fragments.len() {
                break;
            }
            let (_, source) = self.source_fragment(row);
            let galley = ui.fonts_mut(|fonts| {
                fonts.layout(source.to_owned(), font.clone(), Color32::WHITE, width)
            });
            self.code_rows
                .set_height(row, (galley.size().y + 4.0).max(minimum_height));
            self.code_rows.next_measurement += 1;
            if started.elapsed() >= std::time::Duration::from_millis(2) {
                break;
            }
        }
        if self.code_rows.next_measurement < self.code_fragments.len() {
            ui.ctx().request_repaint();
        }
    }

    /// Renders raw / code view with syntax highlighting, line numbers gutter, and search match highlighting.
    pub(super) fn render_raw_code_view(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        if !ui.ctx().egui_wants_keyboard_input()
            && ui.input(|input| {
                input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::Copy))
                    || (input.key_pressed(egui::Key::C)
                        && (input.modifiers.command || input.modifiers.ctrl))
            })
        {
            let text = self
                .code_selection
                .filter(|(anchor, focus)| anchor != focus)
                .map(|(anchor, focus)| &self.content[anchor.min(focus)..anchor.max(focus)])
                .unwrap_or(&self.content);
            ui.ctx().copy_text(text.to_owned());
            // The platform output serves egui's clipboard integration. The
            // workbench also writes through its desktop clipboard adapter.
            #[cfg(not(test))]
            if let Err(error) = little_clip_core::copy_text_to_system_clipboard(text) {
                tracing::debug!(%error, "failed to copy raw text selection to system clipboard");
            }
        }
        let syntax = find_syntax(self.language);
        let code_font = FontId::monospace(crate::ui_ext::MONO_FONT_SIZE);
        let (line_height, digit_width) = ui.fonts_mut(|fonts| {
            (
                fonts.row_height(&code_font) + 4.0,
                fonts.glyph_width(&code_font, '0'),
            )
        });

        let show_gutter = self.show_line_numbers;
        let mut scroll_area = egui::ScrollArea::new([!self.wrap_lines, true])
            .id_salt("text_code_virtual_scroll")
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded);

        // Unified editor surface frame
        egui::Frame::NONE
            .fill(hex_to_c32(&palette.colors.surface_recessed))
            .stroke(Stroke::new(
                1.0_f32,
                hex_to_c32(&palette.colors.surface_panel),
            ))
            .corner_radius(CornerRadius::from(crate::ui_ext::PANEL_CORNER_RADIUS))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                let total_rows = self.code_fragments.len().max(1);
                let digits = self.line_first_fragment.len().to_string().len().max(2);
                // A horizontal layout shrink-wraps children by default.  That left the
                // virtual ScrollArea with a one-row-high clip rect on some egui backends.
                // Reserve the viewport explicitly before asking it to virtualize rows.
                let surface_size = ui.available_size();
                // Pre-estimate initial overflow from source row count so long documents
                // reserve the minimap width on frame 1 without a line-wrap jump.
                let show_minimap = self.minimap_overflows
                    || (self.minimap_content_height <= 1.0
                        && (total_rows as f32 * line_height) > surface_size.y);
                let minimap_width = if show_minimap { MINIMAP_WIDTH } else { 0.0 };
                let editor_width = (surface_size.x - minimap_width - 6.0).max(64.0);
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(editor_width, surface_size.y.max(1.0)),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            let gutter_width = if show_gutter {
                                digit_width * (digits + 1) as f32 + 12.0
                            } else {
                                0.0
                            };
                            let wrap_width = if self.wrap_lines {
                                (ui.available_width()
                                    - gutter_width
                                    - ui.spacing().scroll.allocated_width())
                                .max(digit_width)
                            } else {
                                f32::INFINITY
                            };
                            // Scroll offsets can settle within one physical pixel of a
                            // row boundary. Preserve the following source row as the
                            // anchor when preceding rows are remeasured.
                            let rounding_tolerance = 1.0 / ui.pixels_per_point();
                            let anchor_row = self
                                .code_rows
                                .row_at(self.code_scroll_offset + rounding_tolerance);
                            let anchor_inset = (self.code_scroll_offset
                                - self.code_rows.offset(anchor_row))
                            .max(0.0);
                            self.code_rows.reset(
                                total_rows,
                                wrap_width,
                                line_height,
                                ui.ctx().pixels_per_point(),
                            );
                            self.measure_code_rows(ui, wrap_width, line_height, &code_font);
                            let anchored_offset = self.code_rows.offset(anchor_row) + anchor_inset;
                            if let Some(line) = self.center_source_line.take() {
                                let source = line
                                    .saturating_sub(1)
                                    .min(self.line_first_fragment.len().saturating_sub(1));
                                let row =
                                    self.line_first_fragment.get(source).copied().unwrap_or(0);
                                self.scroll_to_offset = Some(
                                    (self.code_rows.offset(row) + line_height / 2.0
                                        - ui.available_height() / 2.0)
                                        .max(0.0),
                                );
                            }
                            let requested_offset =
                                self.scroll_to_offset.take().unwrap_or_else(|| {
                                    self.scroll_to_line
                                        .take()
                                        .map(|line| self.code_rows.offset(line.saturating_sub(1)))
                                        .unwrap_or(anchored_offset)
                                });
                            // Keep pointer coordinates stable when a jump to the last
                            // source line is clamped to the scrollable document.
                            ui.spacing_mut().scroll.kinetic.rubber_band = false;
                            scroll_area = scroll_area.vertical_scroll_offset(requested_offset);
                            let output = scroll_area.show_viewport(ui, |ui, viewport| {
                                let origin = ui.max_rect().min;
                                let mut row =
                                    self.code_rows.row_at(viewport.top() + rounding_tolerance);
                                let first_source_line = if row < total_rows {
                                    self.line_first_fragment
                                        .partition_point(|first_fragment| *first_fragment <= row)
                                        .saturating_sub(1)
                                } else {
                                    0
                                };
                                let mut syn_highlighter = (row < total_rows).then(|| {
                                    self.syntax_cache.highlighter_at_line(
                                        &self.content,
                                        &self.code_fragments,
                                        &self.line_first_fragment,
                                        syntax,
                                        first_source_line,
                                    )
                                });
                                let mut highlighted_line: Option<usize> = None;
                                let mut cached_spans: Vec<(usize, usize, Color32)> = Vec::new();
                                let fallback_color = hex_to_c32(&palette.colors.text_primary);
                                let pointer = ui.ctx().pointer_interact_pos();
                                let pressed = ui.input(|input| input.pointer.primary_pressed());
                                let down = ui.input(|input| input.pointer.primary_down());
                                let released = ui.input(|input| input.pointer.any_released());
                                let mut y = self.code_rows.offset(row);
                                while row < total_rows && y <= viewport.bottom() {
                                    let fragment = self.code_fragments[row];
                                    let source_line = self
                                        .line_first_fragment
                                        .partition_point(|first_fragment| *first_fragment <= row)
                                        .saturating_sub(1);
                                    if highlighted_line != Some(source_line)
                                        && let Some(highlighter) = syn_highlighter.as_mut()
                                    {
                                        if let Some(prev) = highlighted_line {
                                            for skipped in (prev + 1)..source_line {
                                                let (ls, te, nls) =
                                                    SyntaxStateCache::line_raw_bounds(
                                                        &self.content,
                                                        &self.code_fragments,
                                                        &self.line_first_fragment,
                                                        skipped,
                                                    );
                                                if te - ls > MAX_SYNTAX_LINE_BYTES {
                                                    let _ = highlighter
                                                        .highlight_line("\n", &SYNTAX_SET);
                                                } else {
                                                    let input =
                                                        SyntaxStateCache::normalized_line_input(
                                                            &self.content,
                                                            ls,
                                                            nls,
                                                            &mut self.syntax_cache.scratch,
                                                        );
                                                    let _ = highlighter
                                                        .highlight_line(input, &SYNTAX_SET);
                                                }
                                            }
                                        }
                                        let (line_start, trimmed_end, next_line_start) =
                                            SyntaxStateCache::line_raw_bounds(
                                                &self.content,
                                                &self.code_fragments,
                                                &self.line_first_fragment,
                                                source_line,
                                            );
                                        cached_spans.clear();
                                        if trimmed_end - line_start > MAX_SYNTAX_LINE_BYTES {
                                            let _ = highlighter.highlight_line("\n", &SYNTAX_SET);
                                            cached_spans.push((
                                                line_start,
                                                trimmed_end,
                                                fallback_color,
                                            ));
                                        } else {
                                            let input = SyntaxStateCache::normalized_line_input(
                                                &self.content,
                                                line_start,
                                                next_line_start,
                                                &mut self.syntax_cache.scratch,
                                            );
                                            let mut cursor = line_start;
                                            for (style, token) in highlighter
                                                .highlight_line(input, &SYNTAX_SET)
                                                .unwrap_or_default()
                                            {
                                                let remaining = trimmed_end.saturating_sub(cursor);
                                                if remaining == 0 {
                                                    break;
                                                }
                                                let take = token.len().min(remaining);
                                                if take > 0 {
                                                    let fg = map_syntect_color_to_theme(
                                                        style.foreground,
                                                        palette,
                                                    );
                                                    cached_spans.push((cursor, cursor + take, fg));
                                                    cursor += take;
                                                }
                                            }
                                            if cursor < trimmed_end {
                                                cached_spans.push((
                                                    cursor,
                                                    trimmed_end,
                                                    fallback_color,
                                                ));
                                            }
                                        }
                                        if self.syntax_cache.scratch.capacity()
                                            > MAX_SYNTAX_LINE_BYTES
                                        {
                                            self.syntax_cache.scratch = String::new();
                                        }
                                        highlighted_line = Some(source_line);
                                    }
                                    let highlight_result = self.matches.as_mut().map(|spool| {
                                        line_highlight_ranges_from_spool(
                                            spool,
                                            self.active_match_idx,
                                            fragment.start_byte,
                                            fragment.end_byte,
                                        )
                                    });
                                    let (matches, search_read_error) = match highlight_result {
                                        Some(Ok(matches)) => (matches, None),
                                        Some(Err(error)) => (
                                            Vec::new(),
                                            Some(format!("could not read search results: {error}")),
                                        ),
                                        None => (Vec::new(), None),
                                    };
                                    let mut job = build_fragment_layout_job(
                                        &self.content,
                                        fragment.start_byte,
                                        fragment.end_byte,
                                        &cached_spans,
                                        palette,
                                        &matches,
                                    );
                                    if let Some(error) = search_read_error {
                                        self.fail_search(error);
                                    }
                                    job.wrap.max_width = wrap_width;
                                    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
                                    let line =
                                        &self.content[fragment.start_byte..fragment.end_byte];
                                    let height = (galley.size().y + 4.0).max(line_height);
                                    self.code_rows.set_height(row, height);
                                    let text_rect = egui::Rect::from_min_size(
                                        origin + egui::vec2(gutter_width, y + 2.0),
                                        galley.size(),
                                    );
                                    if show_gutter && self.line_first_fragment[source_line] == row {
                                        ui.painter().text(
                                            origin + egui::vec2(gutter_width - 10.0, y + 2.0),
                                            egui::Align2::RIGHT_TOP,
                                            format!("{}", source_line + 1),
                                            code_font.clone(),
                                            hex_to_c32(&palette.colors.text_muted),
                                        );
                                    }
                                    ui.expand_to_include_rect(text_rect);
                                    ui.interact(
                                        text_rect,
                                        ui.make_persistent_id(("source-fragment", row)),
                                        egui::Sense::click_and_drag(),
                                    );
                                    if let Some(pointer) = pointer.filter(|point| {
                                        text_rect.contains(*point)
                                            && ui.clip_rect().contains(*point)
                                    }) && ((pressed && ui.rect_contains_pointer(text_rect))
                                        || (self.code_selection_dragging && (down || released)))
                                    {
                                        let cursor =
                                            galley.cursor_from_pos(pointer - text_rect.min);
                                        let local_byte = line
                                            .char_indices()
                                            .nth(cursor.index.0)
                                            .map_or(line.len(), |(byte, _)| byte);
                                        let source_byte = fragment.start_byte + local_byte;
                                        if pressed {
                                            self.code_selection = Some((source_byte, source_byte));
                                            self.code_selection_dragging = true;
                                        } else if let Some((_, focus)) = &mut self.code_selection
                                            && *focus != source_byte
                                        {
                                            *focus = source_byte;
                                            ui.ctx().request_repaint();
                                        }
                                    }
                                    if let Some((anchor, focus)) = self.code_selection {
                                        paint_code_selection(
                                            ui,
                                            &galley,
                                            text_rect.min,
                                            line,
                                            fragment,
                                            anchor.min(focus),
                                            anchor.max(focus),
                                            hex_to_c32_alpha(&palette.harmonies.base, 90),
                                        );
                                    }
                                    ui.painter().galley(
                                        text_rect.min,
                                        galley,
                                        Color32::PLACEHOLDER,
                                    );
                                    y += height;
                                    row += 1;
                                }
                                if released {
                                    self.code_selection_dragging = false;
                                }
                                // Keep scrolling proportional to the full document,
                                // including rows outside the viewport.
                                ui.expand_to_include_rect(egui::Rect::from_min_size(
                                    origin,
                                    egui::vec2(0.0, self.code_rows.total_height()),
                                ));
                            });
                            self.code_scroll_offset = output.state.clamped_offset().y;
                            if self.is_markdown {
                                let row = self.code_rows.row_at(
                                    self.code_scroll_offset + output.inner_rect.height() * 0.5,
                                );
                                if let Some(fragment) = self.code_fragments.get(row) {
                                    self.markdown_byte = fragment.start_byte;
                                }
                            }
                            self.minimap_fraction = (output.state.clamped_offset().y
                                / (output.content_size.y - output.inner_rect.height()).max(1.0))
                            .clamp(0.0, 1.0);
                            self.minimap_view_fraction = (output.inner_rect.height()
                                / output.content_size.y.max(1.0))
                            .clamp(0.0, 1.0);
                            self.minimap_content_height = output.content_size.y;
                            self.minimap_viewport_height = output.inner_rect.height();
                            let overflows = output.content_size.y > output.inner_rect.height();
                            if overflows && !self.minimap_overflows {
                                ui.ctx().request_repaint();
                            }
                            self.minimap_overflows = overflows;
                        },
                    );
                    if show_minimap
                        && let Some(fraction) = render_code_minimap(
                            ui,
                            &self.minimap_lines.lines,
                            &self.line_first_fragment,
                            &self.code_rows,
                            surface_size.y.max(1.0),
                            self.minimap_fraction,
                            self.minimap_view_fraction,
                            palette,
                        )
                    {
                        let max_offset =
                            (self.minimap_content_height - self.minimap_viewport_height).max(0.0);
                        self.scroll_to_offset = Some(
                            (fraction * self.minimap_content_height
                                - self.minimap_viewport_height * 0.5)
                                .clamp(0.0, max_offset),
                        );
                    }
                });
            });
    }
}

/// Projects document search ranges into one source line.
#[cfg(test)]
pub(super) fn line_highlight_ranges(
    matches: &[SearchMatch],
    active_index: usize,
    line_start: usize,
    line_end: usize,
) -> Vec<(usize, usize, bool)> {
    let first = matches.partition_point(|matched| matched.end_byte <= line_start);
    matches[first..]
        .iter()
        .enumerate()
        .take_while(|(_, matched)| matched.start_byte < line_end)
        .map(|(offset, matched)| {
            (
                matched.start_byte.max(line_start) - line_start,
                matched.end_byte.min(line_end) - line_start,
                first + offset == active_index,
            )
        })
        .collect()
}

pub(super) fn line_highlight_ranges_from_spool(
    spool: &mut SearchMatchSpool,
    active_index: u64,
    line_start: usize,
    line_end: usize,
) -> io::Result<Vec<(usize, usize, bool)>> {
    spool
        .ranges_for_fragment(line_start as u64, line_end as u64)?
        .map(|matched| {
            let (index, matched) = matched?;
            let start = usize::try_from(matched.start_byte).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "match start exceeds platform size",
                )
            })?;
            let end = usize::try_from(matched.end_byte).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "match end exceeds platform size",
                )
            })?;
            Ok((
                start.max(line_start) - line_start,
                end.min(line_end) - line_start,
                index == active_index,
            ))
        })
        .collect()
}

#[expect(
    clippy::too_many_arguments,
    reason = "Studio rendering keeps source geometry, display state and host interaction outputs explicit"
)]
pub(super) fn paint_code_selection(
    ui: &egui::Ui,
    galley: &egui::Galley,
    galley_pos: egui::Pos2,
    line: &str,
    fragment: CodeFragment,
    selection_start: usize,
    selection_end: usize,
    color: Color32,
) {
    let start = selection_start.max(fragment.start_byte);
    let end = selection_end.min(fragment.end_byte);
    if start >= end {
        return;
    }
    let start_char = line[..start - fragment.start_byte].chars().count();
    let end_char = line[..end - fragment.start_byte].chars().count();
    let mut row_start = 0;
    for row in &galley.rows {
        let row_end = row_start + row.char_count_including_newline().0;
        let from = start_char.max(row_start).min(row_end) - row_start;
        let to = end_char.max(row_start).min(row_end) - row_start;
        if from < to {
            let rect = egui::Rect::from_min_max(
                galley_pos + egui::vec2(row.x_offset(from.into()), row.min_y()),
                galley_pos + egui::vec2(row.x_offset(to.into()), row.max_y()),
            );
            ui.painter()
                .rect_filled(rect, egui::CornerRadius::ZERO, color);
        }
        row_start = row_end;
    }
}

/// Appends only the intersecting part of a syntax token with a search background.
pub(super) fn append_highlighted_token(
    job: &mut egui::text::LayoutJob,
    token: &str,
    token_start: usize,
    foreground: Color32,
    palette: &AppPalette,
    matches: &[(usize, usize, bool)],
) {
    let token_end = token_start + token.len();
    let mut boundaries = vec![token_start, token_end];
    for &(start, end, _) in matches {
        if start < token_end && end > token_start {
            boundaries.extend([start.max(token_start), end.min(token_end)]);
        }
    }
    boundaries.sort_unstable();
    boundaries.dedup();
    for range in boundaries.windows(2) {
        let matched = matches
            .iter()
            .find(|&&(start, end, _)| start <= range[0] && end >= range[1]);
        let background = match matched {
            Some((_, _, true)) => hex_to_c32(&palette.harmonies.complementary),
            Some(_) => hex_to_c32_alpha(&palette.diff_mod, 100),
            None => Color32::TRANSPARENT,
        };
        let color = if matched.is_some() {
            crate::ui_ext::contrast_text_c32(background, Some(foreground), palette)
        } else {
            foreground
        };
        job.append(
            &token[range[0] - token_start..range[1] - token_start],
            0.0,
            egui::TextFormat {
                font_id: FontId::monospace(MONO_FONT_SIZE),
                color,
                background,
                ..Default::default()
            },
        );
    }
}

pub(super) fn build_fragment_layout_job(
    content: &str,
    fragment_start: usize,
    fragment_end: usize,
    line_spans: &[(usize, usize, Color32)],
    palette: &AppPalette,
    match_ranges: &[(usize, usize, bool)],
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let fallback_color = hex_to_c32(&palette.colors.text_primary);
    let mut covered = fragment_start;
    for &(span_start, span_end, fg) in line_spans {
        if span_end <= covered {
            continue;
        }
        if span_start >= fragment_end {
            break;
        }
        let s = span_start.max(covered);
        let e = span_end.min(fragment_end);
        if s > covered {
            append_highlighted_token(
                &mut job,
                &content[covered..s],
                covered - fragment_start,
                fallback_color,
                palette,
                match_ranges,
            );
        }
        if e > s {
            append_highlighted_token(
                &mut job,
                &content[s..e],
                s - fragment_start,
                fg,
                palette,
                match_ranges,
            );
            covered = e;
        }
    }
    if covered < fragment_end {
        append_highlighted_token(
            &mut job,
            &content[covered..fragment_end],
            covered - fragment_start,
            fallback_color,
            palette,
            match_ranges,
        );
    }
    job
}

/// Builds syntax highlighting with exact, precomputed search ranges.
pub fn build_highlighted_layout_job(
    text: &str,
    syntax: &SyntaxReference,
    palette: &AppPalette,
    match_ranges: &[(usize, usize, bool)],
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let syn_theme = &THEME_SET.themes["base16-eighties.dark"];
    let mut highlighter = HighlightLines::new(syntax, syn_theme);
    let fallback_color = hex_to_c32(&palette.colors.text_primary);
    let mut scratch = String::new();
    let bytes = text.as_bytes();
    let mut line_start = 0usize;
    let mut index = 0usize;
    while index <= bytes.len() {
        let is_end = index == bytes.len();
        let is_eol = !is_end
            && (bytes[index] == b'\n'
                || (bytes[index] == b'\r' && bytes.get(index + 1) != Some(&b'\n')));
        if !is_end && !is_eol {
            index += 1;
            continue;
        }
        let next_start = if is_end { bytes.len() } else { index + 1 };
        if is_end && line_start == next_start {
            break;
        }
        let raw_line = &text[line_start..next_start];
        let body_len = raw_line.trim_end_matches(['\r', '\n']).len();
        let input = if raw_line.ends_with('\n') && !raw_line.ends_with("\r\n") {
            raw_line
        } else {
            scratch.clear();
            scratch.push_str(&raw_line[..body_len]);
            scratch.push('\n');
            scratch.as_str()
        };
        let mut covered = 0usize;
        for (style, token) in highlighter
            .highlight_line(input, &SYNTAX_SET)
            .unwrap_or_default()
        {
            let remaining = body_len.saturating_sub(covered);
            if remaining == 0 {
                break;
            }
            let take = token.len().min(remaining);
            if take > 0 {
                append_highlighted_token(
                    &mut job,
                    &raw_line[covered..covered + take],
                    line_start + covered,
                    map_syntect_color_to_theme(style.foreground, palette),
                    palette,
                    match_ranges,
                );
                covered += take;
            }
        }
        if covered < raw_line.len() {
            append_highlighted_token(
                &mut job,
                &raw_line[covered..],
                line_start + covered,
                fallback_color,
                palette,
                match_ranges,
            );
        }
        line_start = next_start;
        index = next_start + usize::from(is_end);
    }
    job
}
