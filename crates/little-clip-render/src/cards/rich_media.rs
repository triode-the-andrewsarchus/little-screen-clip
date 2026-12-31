use super::*;

impl ScreenRenderer {
    #[expect(
        clippy::too_many_arguments,
        reason = "Drawing keeps target, geometry, content and palette explicit at the rendering boundary"
    )]
    pub(super) fn draw_midi_card(
        &self,
        pixmap: &mut Pixmap,
        midi: &midi::MidiData,
        rx: f32,
        ry: f32,
        rw: f32,
        rh: f32,
        is_hero: bool,
    ) {
        let content_x = rx + 14.0;
        let clip_right = rx + rw - 10.0;
        let mut y = ry + 124.0;

        let badge_bg = self.color_from_hex(&self.palette.harmonies.base);
        let badge_fg = self.contrast_color(
            badge_bg,
            Some(self.color_from_hex(&self.palette.colors.text_primary)),
        );
        self.draw_pill_badge(
            pixmap,
            "MIDI PIANO ROLL",
            content_x,
            y,
            14.0,
            badge_fg,
            badge_bg,
            clip_right,
        );
        y += 28.0;

        let info = format!(
            "{} • {} notes • {:.1}s • {:.0} BPM",
            midi.title, midi.total_notes, midi.duration_sec, midi.bpm
        );
        self.draw_text_clipped(
            pixmap,
            &info,
            content_x,
            y,
            if is_hero { 16.0 } else { 13.0 },
            self.color_from_hex(&self.palette.colors.text_secondary),
            false,
            clip_right,
        );
        y += 22.0;

        let roll_x = content_x;
        let roll_y = y;
        let roll_w = clip_right - content_x;
        let roll_h = (ry + rh - 30.0 - roll_y).max(40.0);

        if let Some(_rect) = self.draw_card_viewport_frame(pixmap, roll_x, roll_y, roll_w, roll_h) {
            let kb_w = 16.0f32;
            if let Some(kb_rect) = Rect::from_xywh(roll_x, roll_y, kb_w, roll_h) {
                let mut kb_paint = Paint::default();
                kb_paint.set_color(self.color_from_hex(&self.palette.colors.surface_panel));
                pixmap.fill_rect(kb_rect, &kb_paint, Transform::identity(), None);
            }

            let min_k = midi.min_key.min(midi.max_key) as f32;
            let max_k = midi.max_key.max(midi.min_key + 1) as f32;
            let key_span = (max_k - min_k + 1.0).max(1.0);
            let dur_span = midi.duration_sec.max(0.1);

            let grid_x = roll_x + kb_w + 2.0;
            let grid_w = roll_w - kb_w - 4.0;

            for note in &midi.notes {
                let norm_start = (note.start_sec / dur_span).clamp(0.0, 1.0);
                let norm_dur = (note.duration_sec / dur_span).clamp(0.005, 1.0);
                let norm_pitch = ((note.key as f32 - min_k) / key_span).clamp(0.0, 1.0);

                let nx = grid_x + norm_start * grid_w;
                let nw = (norm_dur * grid_w).max(3.0).min(grid_x + grid_w - nx);
                let note_h = (roll_h / key_span).clamp(3.0, 12.0);
                let ny = roll_y + (1.0 - norm_pitch) * (roll_h - note_h);

                if let Some(n_rect) = Rect::from_xywh(nx, ny, nw, note_h) {
                    let mut n_paint = Paint::default();
                    let (r, g, b) = self.palette.midi_note_color(
                        note.track,
                        note.channel,
                        midi.track_count,
                        note.key,
                        note.velocity,
                    );
                    n_paint.set_color(Color::from_rgba8(r, g, b, 240));
                    pixmap.fill_rect(n_rect, &n_paint, Transform::identity(), None);
                }
            }
        }

        let footer_y = ry + rh - 22.0;
        self.draw_text_clipped(
            pixmap,
            "> Space in Workbench to play audio & visualize",
            content_x,
            footer_y,
            12.0,
            self.color_from_hex(&self.palette.colors.text_muted),
            false,
            clip_right,
        );
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Drawing keeps target, geometry, content and palette explicit at the rendering boundary"
    )]
    pub(super) fn draw_model3d_card(
        &self,
        pixmap: &mut Pixmap,
        mesh: &model3d::Model3d,
        rx: f32,
        ry: f32,
        rw: f32,
        rh: f32,
        is_hero: bool,
    ) {
        let content_x = rx + 14.0;
        let clip_right = rx + rw - 10.0;
        let mut y = ry + 124.0;

        let badge_bg = self.color_from_hex(&self.palette.diff_mod);
        let badge_fg = self.contrast_color(
            badge_bg,
            Some(self.color_from_hex(&self.palette.colors.text_primary)),
        );
        let badge_label = format!("3D {} MODEL", mesh.format.badge_label());
        self.draw_pill_badge(
            pixmap,
            &badge_label,
            content_x,
            y,
            14.0,
            badge_fg,
            badge_bg,
            clip_right,
        );
        y += 28.0;

        let info = format!(
            "{} • {} • {:.1}×{:.1}×{:.1} {}",
            mesh.name,
            mesh.summary(),
            mesh.size.x,
            mesh.size.y,
            mesh.size.z,
            mesh.format.units()
        );
        self.draw_text_clipped(
            pixmap,
            &info,
            content_x,
            y,
            if is_hero { 16.0 } else { 13.0 },
            self.color_from_hex(&self.palette.colors.text_secondary),
            false,
            clip_right,
        );
        y += 22.0;

        let vp_x = content_x;
        let vp_y = y;
        let vp_w = clip_right - content_x;
        let vp_h = (ry + rh - 30.0 - vp_y).max(40.0);

        if let Some(_rect) = self.draw_card_viewport_frame(pixmap, vp_x, vp_y, vp_w, vp_h) {
            let now_millis = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            // Continuous, perfectly smooth 360-degree rotation every 12 seconds with sub-millisecond precision
            let angle_y = ((now_millis % 12_000) as f32 / 12_000.0) * std::f32::consts::TAU;
            self.draw_model3d_viewport(pixmap, mesh, [vp_x, vp_y, vp_w, vp_h], angle_y);
        }

        let footer_y = ry + rh - 22.0;
        self.draw_text_clipped(
            pixmap,
            "> Open in Workbench to orbit 3D model",
            content_x,
            footer_y,
            12.0,
            self.color_from_hex(&self.palette.colors.text_muted),
            false,
            clip_right,
        );
    }
    /// Draws an orbit view using bounded preview geometry and material tints.
    pub fn draw_model3d_viewport(
        &self,
        pixmap: &mut Pixmap,
        mesh: &model3d::Model3d,
        bounds: [f32; 4],
        angle_y: f32,
    ) {
        let [vp_x, vp_y, vp_w, vp_h] = bounds;
        let tilt_x = crate::model_surface::TILT;

        let sin_y = angle_y.sin();
        let cos_y = angle_y.cos();
        let sin_x = tilt_x.sin();
        let cos_x = tilt_x.cos();

        let is_z_up = mesh.format.z_up();
        let center = mesh.center;
        let max_dim = mesh.max_dimension.max(0.001);
        let scale = if mesh.is_step_outline() {
            crate::model_surface::orbit_scale(mesh, vp_w, vp_h)
        } else {
            (vp_w.min(vp_h) * 0.42) / (max_dim * 0.5)
        };

        let cx = vp_x + vp_w * 0.5;
        let cy = vp_y + vp_h * 0.5;
        let light_dir = model3d::Vec3::new(0.4, 0.6, 0.7).normalize();

        let budget = self.config.model3d.preview_triangle_limit.max(100);
        let source_triangles = if !mesh.thumbnail_triangles.is_empty() {
            &mesh.thumbnail_triangles
        } else {
            &mesh.triangles
        };
        let step = source_triangles.len().div_ceil(budget).max(1);

        let transform_v = |v: model3d::Vec3| -> (f32, f32, f32) {
            let (dx, dy, dz) = if is_z_up {
                (v.x - center.x, v.z - center.z, -(v.y - center.y))
            } else {
                (v.x - center.x, v.y - center.y, v.z - center.z)
            };

            let rx = dx * cos_y + dz * sin_y;
            let rz = -dx * sin_y + dz * cos_y;
            let ry = dy;

            let fy = ry * cos_x - rz * sin_x;
            let fz = ry * sin_x + rz * cos_x;

            (cx + rx * scale, cy - fy * scale, fz)
        };

        let mut projected = Vec::with_capacity(source_triangles.len() / step + 1);
        for tri in source_triangles.iter().step_by(step) {
            let (nx, ny, nz) = if is_z_up {
                (tri.normal.x, tri.normal.z, -tri.normal.y)
            } else {
                (tri.normal.x, tri.normal.y, tri.normal.z)
            };

            let rotated_normal = model3d::Vec3::new(
                nx * cos_y + nz * sin_y,
                ny * cos_x - (-nx * sin_y + nz * cos_y) * sin_x,
                ny * sin_x + (-nx * sin_y + nz * cos_y) * cos_x,
            )
            .normalize()
            .facing_viewer();

            let (p1x, p1y, p1z) = transform_v(tri.v1);
            let (p2x, p2y, p2z) = transform_v(tri.v2);
            let (p3x, p3y, p3z) = transform_v(tri.v3);

            let cross_2d = (p2x - p1x) * (p3y - p1y) - (p2y - p1y) * (p3x - p1x);
            if !cross_2d.is_finite() || cross_2d.abs() < 0.2 {
                continue;
            }

            let avg_z = (p1z + p2z + p3z) / 3.0;
            let cosine = rotated_normal.dot(light_dir);
            let diff = if cosine.is_nan() {
                0.18
            } else {
                cosine.clamp(0.18, 1.0)
            };
            projected.push((avg_z, diff, tri.color, [(p1x, p1y), (p2x, p2y), (p3x, p3y)]));
        }

        projected.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

        let base_c = self.color_from_hex(&self.palette.harmonies.base);
        let bg_c = self.color_from_hex(&self.palette.colors.surface_recessed);

        if !mesh.details.marks.is_empty() {
            let step = mesh.details.marks.len().div_ceil(budget).max(1);
            Self::draw_model_marks(
                pixmap,
                mesh.details.marks.iter().step_by(step),
                transform_v,
                base_c,
            );
        }
        if projected.is_empty() {
            return;
        }
        let Some((mut raster, wire)) = Self::model_raster(pixmap, base_c) else {
            return;
        };
        for (_, diff, material, points) in projected {
            let color = material
                .and_then(|[r, g, b, a]| Color::from_rgba(r, g, b, a))
                .unwrap_or(base_c);
            let light = diff * 0.7;
            let shade = |background: f32, surface: f32| {
                ((background * (1.0 - light) + surface * light) * 255.0) as u8
            };
            let fill = [
                shade(bg_c.red(), color.red()),
                shade(bg_c.green(), color.green()),
                shade(bg_c.blue(), color.blue()),
            ];
            raster.triangle(points, fill, wire);
        }
    }

    fn model_raster(
        pixmap: &mut Pixmap,
        color: Color,
    ) -> Option<(clip_kernels::mesh::Raster<'_>, [u8; 3])> {
        let width = pixmap.width() as usize;
        let raster =
            clip_kernels::mesh::Raster::new(pixmap.data_mut().as_chunks_mut::<4>().0, width)?;
        let base = color.to_color_u8();
        Some((raster, [base.red(), base.green(), base.blue()]))
    }

    fn draw_model_marks<'a>(
        pixmap: &mut Pixmap,
        marks: impl Iterator<Item = &'a model3d::Mark> + Clone,
        transform_v: impl Fn(model3d::Vec3) -> (f32, f32, f32),
        base_c: Color,
    ) {
        if marks.clone().all(|m| m.end.is_some()) {
            let Some((mut raster, wire)) = Self::model_raster(pixmap, base_c) else {
                return;
            };
            for mark in marks {
                if let Some(end) = mark.end {
                    let (x, y, _) = transform_v(mark.start);
                    let (u, v, _) = transform_v(end);
                    raster.segment((x, y), (u, v), mark.color.unwrap_or(wire));
                }
            }

            return;
        }

        // Keep point clouds and their interleaved camera glyphs in source order.
        let line_stroke = Stroke {
            width: 1.2,
            ..Default::default()
        };

        let mut paint = Paint::default();
        for mark in marks {
            let (x, y, _) = transform_v(mark.start);
            paint.set_color(
                mark.color
                    .map_or(base_c, |[r, g, b]| Color::from_rgba8(r, g, b, 255)),
            );
            if let Some(end) = mark.end {
                let (ex, ey, _) = transform_v(end);
                let mut line = PathBuilder::new();
                line.move_to(x, y);
                line.line_to(ex, ey);
                if let Some(path) = line.finish() {
                    pixmap.stroke_path(&path, &paint, &line_stroke, Transform::identity(), None);
                }
            } else if let Some(rect) = tiny_skia::Rect::from_xywh(x - 1., y - 1., 2., 2.) {
                pixmap.fill_rect(rect, &paint, Transform::identity(), None);
            }
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Drawing keeps target, geometry, content and palette explicit at the rendering boundary"
    )]
    pub(super) fn draw_brush_card(
        &self,
        pixmap: &mut Pixmap,
        library: &little_clip_core::brushes::BrushLibrary,
        rx: f32,
        ry: f32,
        rw: f32,
        rh: f32,
        is_hero: bool,
    ) {
        let content_x = rx + 14.0;
        let clip_right = rx + rw - 10.0;
        let mut y = ry + 124.0;

        let badge_bg = self.color_from_hex(&self.palette.harmonies.base);
        let badge_fg = self.contrast_color(
            badge_bg,
            Some(self.color_from_hex(&self.palette.colors.text_primary)),
        );
        let badge_label = format!("{} BRUSH", library.format.label());
        self.draw_pill_badge(
            pixmap,
            &badge_label,
            content_x,
            y,
            14.0,
            badge_fg,
            badge_bg,
            clip_right,
        );
        y += 28.0;

        let count_label = if library.total_count == 1 {
            library.brushes.first().map_or_else(
                || "1 brush".to_owned(),
                |b| format!("{} · {}", b.name, b.detail),
            )
        } else {
            format!("{} brushes", library.total_count)
        };
        self.draw_text_clipped(
            pixmap,
            &count_label,
            content_x,
            y,
            if is_hero { 15.0 } else { 13.0 },
            self.color_from_hex(&self.palette.colors.text_secondary),
            false,
            clip_right,
        );
        y += 22.0;

        let box_w = (clip_right - content_x).max(40.0);
        let box_h = (ry + rh - 18.0 - y).max(40.0);
        if self
            .draw_card_viewport_frame(pixmap, content_x, y, box_w, box_h)
            .is_none()
        {
            return;
        }

        let fg = self.color_from_hex(&self.palette.colors.text_primary);
        let fg_rgb = [
            (fg.red() * 255.0).round() as u8,
            (fg.green() * 255.0).round() as u8,
            (fg.blue() * 255.0).round() as u8,
        ];
        let shown = library.brushes.len().clamp(1, if is_hero { 4 } else { 3 });
        let row_h = (box_h / shown as f32).max(24.0);
        for (idx, brush) in library.brushes.iter().take(shown).enumerate() {
            let row_y = y + idx as f32 * row_h;
            let stroke_h = (row_h - if shown > 1 { 16.0 } else { 8.0 }).max(16.0) as u32;
            let stroke_w = (box_w - 12.0).max(24.0) as u32;
            let thumb = little_clip_core::brushes::render::render_brush_preview(
                brush, stroke_w, stroke_h, fg_rgb, true,
            );
            if let Some(pixmap_ref) =
                PixmapRef::from_bytes(&thumb.premultiplied_rgba, thumb.width, thumb.height)
            {
                pixmap.draw_pixmap(
                    0,
                    0,
                    pixmap_ref,
                    &PixmapPaint::default(),
                    Transform::from_translate(content_x + 6.0, row_y + 4.0),
                    None,
                );
            }
            if shown > 1 {
                self.draw_text_clipped(
                    pixmap,
                    &brush.name,
                    content_x + 8.0,
                    row_y + row_h - 14.0,
                    11.0,
                    self.color_from_hex(&self.palette.colors.text_muted),
                    false,
                    clip_right - 6.0,
                );
            }
        }
    }
}

impl ScreenRenderer {
    pub(super) fn draw_scope_card(
        &self,
        pixmap: &mut Pixmap,
        scope: &little_clip_core::engineering::waveforms::Overview,
        [x, y, width, height]: [f32; 4],
    ) {
        use little_clip_core::engineering::waveforms::display_value;

        let title = format!(
            "{} · {} ch · {}{}",
            scope.model,
            scope.channels.len(),
            display_value(scope.duration_seconds(), "s"),
            if scope.sampled() { " · sampled" } else { "" },
        );
        let left = x + 14.0;
        let right = x + width - 14.0;
        self.draw_text_clipped(
            pixmap,
            &title,
            left,
            y + 126.0,
            15.0,
            self.color_from_hex(&self.palette.colors.text_primary),
            false,
            right,
        );
        let top = y + 150.0;
        let plot_height = (y + height - top - 21.0).max(32.0);
        if self
            .draw_card_viewport_frame(pixmap, left, top, right - left, plot_height)
            .is_none()
        {
            return;
        }
        let colors = [
            Color::from_rgba8(102, 207, 252, 255),
            Color::from_rgba8(249, 201, 100, 255),
            Color::from_rgba8(132, 227, 166, 255),
            Color::from_rgba8(239, 154, 205, 255),
        ];
        let visible_lanes = scope.envelopes.len().min(colors.len()).max(1);
        let lane = plot_height / visible_lanes as f32;
        let plot_left = left + (width * 0.25).clamp(48.0, 80.0);
        for (index, (channel, envelope)) in scope
            .channels
            .iter()
            .zip(&scope.envelopes)
            .take(visible_lanes)
            .enumerate()
        {
            let bounds = envelope.extrema();
            if !bounds.valid() {
                continue;
            }
            let mut path = tiny_skia::PathBuilder::new();
            let lane_top = top + index as f32 * lane + 4.0;
            self.draw_text_clipped(
                pixmap,
                &format!("{} {}", channel.name, channel.unit),
                left + 5.0,
                lane_top + (lane - 9.0) / 2.0,
                12.0,
                colors[index],
                false,
                plot_left - 4.0,
            );
            let y = |value: f32| {
                let scale = (bounds.max - bounds.min).max(f32::EPSILON);
                lane_top + (1.0 - (value - bounds.min) / scale) * (lane - 8.0).max(2.0)
            };
            let step = (right - plot_left - 4.0) / envelope.peaks.len().max(1) as f32;
            let mut previous = None;
            for (column, peak) in envelope.peaks.iter().copied().enumerate() {
                if peak.valid() {
                    let x = plot_left + (column as f32 + 0.5) * step;
                    let (top, bottom) = (y(peak.max), y(peak.min));
                    path.move_to(x, top);
                    path.line_to(x, bottom.max(top + 0.5));
                    if let Some((px, py)) = previous {
                        path.move_to(px, py);
                        path.line_to(x, (top + bottom) / 2.0);
                    }
                    previous = Some((x, (top + bottom) / 2.0));
                }
            }
            if let Some(path) = path.finish() {
                let mut paint = Paint::default();
                paint.set_color(colors[index]);
                pixmap.stroke_path(
                    &path,
                    &paint,
                    &tiny_skia::Stroke {
                        width: 1.4,
                        ..Default::default()
                    },
                    Transform::identity(),
                    None,
                );
            }
        }
    }
}
