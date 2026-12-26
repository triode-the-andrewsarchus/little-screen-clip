pub(super) mod glow;
use super::*;

fn spectral_palette(source: &Part, glow: bool, dark: bool) -> impl Iterator<Item = (f64, Color32)> {
    let active: Vec<_> = spectrum::integration_bands()
        .iter()
        .filter(|b| source.transmission(b.nm) * source.light.power > 0.015)
        .map(|b| b.nm)
        .collect();
    let gain = (3.0 / active.len().max(1) as f32).sqrt().clamp(0.28, 1.0);
    active.into_iter().map(move |nm| {
        let c = if glow {
            glow::balanced(nm)
        } else {
            spectrum::wavelength_to_srgb(nm)
        };
        let ink = if dark {
            Color32::from_rgb_additive(c.r(), c.g(), c.b())
        } else {
            c
        };
        (nm, ink.gamma_multiply(gain))
    })
}

#[derive(Clone, Copy)]
pub(super) enum DragMode {
    Translate {
        offset: V,
    },
    Rotate {
        start_pointer_angle: Option<f64>,
        start_part_angle: f64,
    },
    Aperture,
    Focal,
    ContourVertex {
        vertex: usize,
    },
    ContourBulge {
        edge: usize,
    },
    Measure {
        start: V,
        current: V,
    },
    Pan,
}

impl DragMode {
    fn edit(&mut self, part: &mut Part, s: &Surface, point: Pos2, free: bool) {
        let d = s.unmap(point) - part.pos;
        let local = V::new(d.dot(&part.axis()), d.dot(&part.tangent()));
        match self {
            Self::Rotate {
                start_pointer_angle,
                start_part_angle,
            } => {
                if point.distance(s.map(part.pos)) >= 8. {
                    let angle = d.y.atan2(d.x).to_degrees();
                    let base = *start_pointer_angle.get_or_insert(angle);
                    part.angle = snap_angle(*start_part_angle + (angle - base), free).0;
                }
            }
            Self::Aperture => {
                let r = local.y.abs();
                part.half = if free || r < 1. { r } else { r.round() }.clamp(part.min_half(), 500.);
            }
            Self::Focal if local.x.abs() >= 5. => {
                part.negative = local.x < 0.;
                let f = local.x.abs();
                part.focal = if free { f } else { (f / 5.).round() * 5. }.clamp(5., 2000.);
            }
            Self::ContourVertex { .. } | Self::ContourBulge { .. } => {
                self.reshape(part, local, free)
            }
            _ => {}
        }
    }

    fn reshape(self, part: &mut Part, local: V, free: bool) {
        let Some(custom_glass::CustomGlass::Contour { nodes }) = &mut part.custom_glass else {
            return;
        };
        match self {
            Self::ContourVertex { vertex } if vertex < nodes.len() => {
                let pos = local.map(|v| if free { v } else { v.round() }.clamp(-500., 500.));
                nodes[vertex].x = pos.x;
                nodes[vertex].y = pos.y;
            }
            Self::ContourBulge { edge } if nodes.len() >= 2 && edge < nodes.len() => {
                let (a, b) = contour_edge(nodes, edge);
                let bulge = custom_glass::bulge_from_point(a, b, local);
                nodes[edge].bulge = if !free && bulge.abs() < 0.03 {
                    0.
                } else {
                    bulge
                };
            }
            _ => {}
        }
    }
}

fn contour_edge(nodes: &[custom_glass::ContourNode], i: usize) -> (V, V) {
    let a = &nodes[i];
    let b = &nodes[(i + 1) % nodes.len()];
    (V::new(a.x, a.y), V::new(b.x, b.y))
}

pub(super) fn normalize_angle(deg: f64) -> f64 {
    let mut a = (deg + 180.).rem_euclid(360.) - 180.;
    if a <= -180. {
        a += 360.;
    }
    if a.abs() < 1e-9 { 0. } else { a }
}

pub(super) fn snap_angle(raw_deg: f64, bypass_snap: bool) -> (f64, bool) {
    let a = normalize_angle(raw_deg);
    if bypass_snap {
        return (a, false);
    }
    for special in [-135., -45., 45., 135.] {
        if (a - special).abs() <= 3.5 {
            return (special, true);
        }
    }
    (normalize_angle((a / 10.).round() * 10.), true)
}

#[derive(Default)]
pub(super) struct Camera {
    center: V,
    span: V,
    zoom: f64,
}
impl Camera {
    fn pan(&mut self, ui: &Ui, response: &egui::Response, scale: f64) {
        let d = response.drag_delta();
        self.center = bounded(self.center - V::new(d.x as f64, d.y as f64) / scale);
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    pub(super) fn zoom_pct(&self) -> f64 {
        if self.zoom == 0. {
            100.
        } else {
            self.zoom * 100.
        }
    }
    fn zoom_step(&mut self, factor: f64) {
        if self.zoom == 0. {
            self.zoom = 1.;
        }
        self.zoom = (self.zoom * factor).clamp(0.025, 60.);
    }
    fn zoom_under_pointer(&mut self, ui: &Ui, response: &egui::Response, surface: &Surface) {
        if response.hovered()
            && let Some(at) = response.hover_pos()
        {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0. {
                let old = self.zoom;
                self.zoom = (old * (scroll as f64 * 0.004).exp()).clamp(0.025, 60.);
                let focus = surface.unmap(at);
                self.center = bounded(focus + (self.center - focus) * (old / self.zoom));
                ui.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
            }
        }
    }
    fn fit(&mut self, scene: &[Part]) {
        let mut lo = V::repeat(f64::INFINITY);
        let mut hi = -lo;
        for p in scene {
            let width = match p.kind {
                GlassShape => {
                    if let Some(shape) = &p.custom_glass {
                        let (a, b) = shape.bounds();
                        let mx = a.x.abs().max(b.x.abs());
                        let my = a.y.abs().max(b.y.abs());
                        let pad = p.tangent().abs() * my + p.axis().abs() * mx;
                        lo = lo.inf(&(p.pos - pad));
                        hi = hi.sup(&(p.pos + pad));
                    }
                    continue;
                }
                Prism => 2. * p.half * (p.apex.to_radians() / 2.).tan(),
                Slab | Thick | Grin | Fresnel => p.thick / 2. + p.sag(p.half).abs(),
                Mirror => p.sag(p.half).abs(),
                Retroreflector => p.half,
                _ => 0.,
            };
            let pad = p.tangent().abs() * p.half + p.axis().abs() * width;
            lo = lo.inf(&(p.pos - pad));
            hi = hi.sup(&(p.pos + pad));
        }
        if scene.is_empty() {
            lo = V::new(0., -50.);
            hi = V::new(320., 50.);
        }
        self.center = (lo + hi) / 2.;
        self.span = (hi - lo + V::new(35., 28.)).sup(&V::new(200., 100.));
        self.zoom = 1.;
    }
    pub fn placement(&self, scene: &[Part]) -> V {
        let center = if self.zoom == 0. {
            V::new(160., 0.)
        } else {
            self.center
        };
        let step = if self.zoom == 0. {
            20.
        } else {
            (self.span.x / self.zoom / 16.).clamp(8., 50.)
        };
        let mut best = center;
        let mut score = f64::NEG_INFINITY;
        for i in -6..=6 {
            let at = center + V::new(i as f64 * step, 0.);
            let clearance = scene
                .iter()
                .map(|p| (p.pos - at).norm())
                .fold(step * 1.5, f64::min);
            let value = clearance - (i as f64).abs() * step * 0.1;
            if value > score {
                score = value;
                best = at;
            }
        }
        bounded(best)
    }
}
fn bounded(p: V) -> V {
    p.map(|v| v.clamp(-10000., 10000.))
}
impl Bench {
    pub fn canvas(&mut self, ui: &mut Ui, h: f32, nm: f64) {
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click_and_drag());
        let studying = self.studying();
        let project = self.study.preview(&self.project, studying);
        if self.camera.zoom == 0. {
            self.camera.fit(&project.scene);
        }
        if studying {
            let before = Surface::new(ui, rect, &self.camera);
            if response.double_clicked() {
                self.camera.fit(&project.scene);
            } else if response.dragged() {
                self.camera.pan(ui, &response, before.scale);
            }
            self.camera.zoom_under_pointer(ui, &response, &before);
            let surface = self.background(ui, rect);
            for part in &project.scene {
                if !part.muted {
                    surface.draw_part(part, ui.visuals().text_color());
                }
            }
            let study_nm = project.nm;
            self.draw_beams(
                ui,
                &surface,
                study_nm,
                accent(ui),
                &mut polarization::Scan::new(None, surface.scale),
            );
            self.zoom_controls(ui, rect);
            ui.weak("Read-only · Drag to pan · Scroll to zoom · Double-click to fit");
            return;
        }
        let reference = if self.project.rgb { 546.1 } else { nm };
        let sys_focus = snap::system_focus(&self.project.traced_scene(), reference);
        let before = Surface::new(ui, rect, &self.camera);
        if response.secondary_clicked()
            && self.picker.placement.is_none()
            && let Some(p) = response.interact_pointer_pos()
            && let Some(i) = before.select(&self.project.scene, p)
        {
            self.selected = i;
        }
        if self.handle_placement(ui, &response, &before, sys_focus, reference) {
            self.snap_hud = None;
        } else {
            self.drag(ui, &response, &before, sys_focus, reference);
        }
        self.camera.zoom_under_pointer(ui, &response, &before);
        let surface = self.background(ui, rect);
        let color = accent(ui);
        let neutral = ui.visuals().text_color();
        let hovered_part = if self.grab.is_none() && self.picker.placement.is_none() {
            response
                .hover_pos()
                .and_then(|p| surface.select(&self.project.scene, p))
        } else {
            None
        };
        self.draw_focal_markers(ui, &surface, reference, color);
        let selected = self.selected;
        let ink_for = |i| {
            if selected == i {
                color
            } else if hovered_part == Some(i) {
                color.gamma_multiply(0.75)
            } else {
                neutral
            }
        };
        // Filters and probes also have intrinsic colors. Dim the whole drawing.
        let mut muted = surface.clone();
        muted.paint.multiply_opacity(0.32);
        for (i, part) in self.project.scene.iter().enumerate() {
            let layer = if part.muted { &muted } else { &surface };
            layer.draw_part(part, ink_for(i));
        }
        let hover_ray = self.inspect_beams(ui, &response, &surface, nm, color);
        self.image(ui, &surface, reference);
        let handles = surface.handles(&self.project.scene);
        for (i, &point) in handles.iter().enumerate() {
            let part = &self.project.scene[i];
            let center = surface.map(part.pos);
            if center != point {
                surface.paint.line_segment([center, point], (1., neutral));
            }
            let mut ink = ink_for(i);
            if part.muted {
                ink = ink.gamma_multiply(0.45);
            }
            surface
                .paint
                .circle(point, 10., view::plot_bg(ui), (1.5, ink));
            surface.paint.text(
                point,
                Align2::CENTER_CENTER,
                format!("{}", i + 1),
                FontId::monospace(13.),
                ink,
            );
            if part.muted {
                surface.paint.line_segment(
                    [point - vec2(7., -7.), point + vec2(7., -7.)],
                    (1.5, ui.visuals().warn_fg_color),
                );
            }
        }
        self.draw_probe_readouts(ui, &surface, nm, color);
        let mut grip_tip = None;
        self.draw_rotation_handle(ui, &response, &surface, color, &mut grip_tip);
        if let Some(part) = self.project.scene.get(self.selected) {
            self.draw_aperture_and_focal_handles(
                part,
                ui,
                &response,
                &surface,
                color,
                &mut grip_tip,
            );
            self.draw_contour_handles(part, ui, &response, &surface, color, &mut grip_tip);
        }
        self.draw_snap_hud(ui, &response, &surface, color);
        self.draw_measure_hud(ui, &surface, color);
        self.draw_placement_ghost(ui, &response, &surface, color, sys_focus, reference);
        self.draw_rotation_hud(ui, &response, &surface, color);
        if let Some(tip) = grip_tip {
            response.clone().on_hover_text(tip);
        } else if let Some(i) = hovered_part
            && let Some(p) = self.project.scene.get(i)
        {
            if self.grab.is_none() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
            response.clone().on_hover_text(part_tip(i, p));
        } else if matches!(self.grab, Some(DragMode::Translate { .. })) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if let Some((caption, stokes)) = hover_ray {
            response
                .clone()
                .on_hover_ui(|ui| polarization::draw_ray_hover(ui, &caption, stokes));
        }
        self.component_context_menu(&response, sys_focus);
        self.zoom_controls(ui, rect);
        let cursor_xy = response
            .hover_pos()
            .map(|p| surface.unmap(p))
            .map(|w| format!(" · ({:.1}, {:.1}) mm", w.x, w.y))
            .unwrap_or_default();
        ui.weak(format!(
            "Click ray · Ctrl-click surface · Drag move · Mid-drag pan · Shift rotate · Ctrl free · Alt ruler{cursor_xy}"
        ));
    }
    fn background(&self, ui: &Ui, rect: Rect) -> Surface {
        let mut surface = Surface::new(ui, rect, &self.camera);
        if self.glow {
            surface.glow = Some(glow::Glow::new(ui));
            surface
                .paint
                .rect_filled(rect, 5., Color32::from_rgb(6, 9, 14));
            surface.glow_axes(ui);
        } else {
            surface.grid(ui);
        }
        surface
    }
    fn zoom_controls(&mut self, ui: &mut Ui, rect: Rect) {
        if rect.width() > 260. && rect.height() > 140. {
            let hud_rect = Rect::from_min_max(
                egui::pos2(rect.right() - 156., rect.bottom() - 32.),
                egui::pos2(rect.right() - 6., rect.bottom() - 6.),
            );
            let mut hud = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("canvas-hud")
                    .max_rect(hud_rect),
            );
            egui::Frame::new()
                .fill(view::plot_bg(ui).gamma_multiply(0.88))
                .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                .corner_radius(5.)
                .inner_margin(egui::Margin::symmetric(5, 2))
                .show(&mut hud, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.;
                        if ui.small_button("−").on_hover_text("Zoom out").clicked() {
                            self.camera.zoom_step(1. / 1.25);
                        }
                        ui.weak(format!("{:.0}%", self.camera.zoom_pct()));
                        if ui.small_button("+").on_hover_text("Zoom in").clicked() {
                            self.camera.zoom_step(1.25);
                        }
                        if ui.small_button("Fit").on_hover_text("Fit bench").clicked() {
                            self.camera = Default::default();
                        }
                    });
                });
        }
    }

    fn inspect_beams(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        surface: &Surface,
        nm: f64,
        color: Color32,
    ) -> Option<(String, super::light::Stokes)> {
        let clicked = response.clicked() && self.picker.placement.is_none();
        let hit = response
            .hover_pos()
            .and_then(|pos| surface.select(&self.project.scene, pos));
        // Components own ordinary clicks, including when a ray passes through them.
        let trace_surface = ui.input(|i| i.modifiers.command || i.modifiers.ctrl);
        let hover = response
            .hover_pos()
            .filter(|_| hit.is_none() || trace_surface)
            .map(|pos| {
                let part = hit.filter(|&i| {
                    self.project.scene[i].refractive() || self.project.scene[i].kind == Plate
                });
                polarization::Target {
                    point: surface.unmap(pos),
                    part,
                }
            });
        let target = if clicked {
            hover
        } else {
            self.ray_inspector.target.or(hover)
        };
        let mut scan = polarization::Scan::new(target, surface.scale);
        self.draw_beams(ui, surface, nm, color, &mut scan);
        let hovered_sample = if !clicked
            && self.ray_inspector.target.is_none()
            && self.grab.is_none()
            && let Some(s) = scan.best()
            && hover.is_some_and(|t| t.part.is_none())
        {
            if let Some(&(_, at)) = s.path.first() {
                surface.paint.circle_filled(surface.map(at), 3., color);
            }
            Some(s.hover_preview())
        } else {
            None
        };
        if clicked {
            self.preview.unpin_detector();
        }
        self.ray_inspector.update(target, scan, clicked);
        if clicked && self.ray_inspector.target.is_some() {
            self.inspector_tab = InspectorTab::Trace;
        }
        self.highlight_path(ui, surface, color);
        hovered_sample
    }

    // Detector replay takes precedence over a pinned section sample.
    fn highlight_path(&self, ui: &Ui, surface: &Surface, color: Color32) {
        if let Some((path, i)) = self.preview.detector_path() {
            path.paint(&surface.paint, |v| surface.map(v.xy()), i, color);
        } else if let Some(s) = self.ray_inspector.selected() {
            for &(a, b) in &s.path {
                surface
                    .paint
                    .line_segment([surface.map(a), surface.map(b)], (2.5, color));
            }
            if let Some((at, dir)) = self.ray_inspector.exit_arrow() {
                let arrow = vec2(dir.x as f32, dir.y as f32) * 36.;
                surface.paint.arrow(surface.map(at), arrow, (2.5, color));
            }
            if let Some(&(_, at)) = s.path.first() {
                surface
                    .paint
                    .circle(surface.map(at), 4., color, (1., ui.visuals().text_color()));
            }
        }
    }
    fn draw_beams(
        &mut self,
        ui: &Ui,
        surface: &Surface,
        nm: f64,
        color: Color32,
        scan: &mut polarization::Scan,
    ) {
        if self.glow {
            let studying = self.studying();
            let spec = {
                let project = self.study.preview(&self.project, studying);
                let profile = project
                    .scene
                    .iter()
                    .any(|p| p.kind == Source && !p.muted && p.emission == Emission::Photo)
                    .then(|| self.capture.photo_row_profile())
                    .flatten();
                glow::engine::GlowSceneSpec::from_project(project, profile)
            };
            self.glow_state.sync(ui.ctx(), spec, self.grab.is_some());
            glow::paint_field(ui, surface, &mut self.glow_state, self.glow_exposure);
            if scan.has_target() {
                self.trace_scan_targets(ui, surface, nm, color, scan);
            }
            if let Some(shader) = &surface.glow {
                shader.flush(&surface.paint);
            }
            if self.glow_state.is_refining() {
                let fmt_rays = |n: usize| {
                    if n >= 1000 {
                        format!("{:.1}k", n as f64 / 1000.0)
                    } else {
                        n.to_string()
                    }
                };
                surface.pill(
                    ui,
                    surface.rect.left_top() + vec2(8., 8.),
                    format!(
                        "Glow · refining {} / {} rays",
                        fmt_rays(self.glow_state.total_samples),
                        fmt_rays(self.glow_state.target_samples),
                    ),
                    ui.visuals().weak_text_color(),
                );
            }
            return;
        }

        self.glow_state.suspend();
        self.trace_scan_targets(ui, surface, nm, color, scan);
        if let Some(shader) = &surface.glow {
            shader.flush(&surface.paint);
        }
    }

    fn trace_scan_targets(
        &self,
        ui: &Ui,
        surface: &Surface,
        nm: f64,
        color: Color32,
        scan: &mut polarization::Scan,
    ) {
        let project = self.study.preview(&self.project, self.studying());
        let traced = project.traced_scene();
        let sources = project
            .scene
            .iter()
            .filter(|p| p.kind == Source && !p.muted);
        let dispersion = glow::dispersion(project, self.glow);
        if dispersion == glow::Dispersion::Spectral {
            for source in sources {
                for (wavelength, ray_color) in
                    spectral_palette(source, self.glow, ui.visuals().dark_mode)
                {
                    self.draw_rays(&traced, surface, wavelength, ray_color, source, scan);
                }
            }
        } else {
            let wavelengths = if project.rgb {
                &plate::RGB[..]
            } else {
                std::slice::from_ref(&nm)
            };
            for (k, wavelength) in wavelengths.iter().enumerate() {
                let ray_color = if !project.rgb {
                    color
                } else if ui.visuals().dark_mode {
                    let [r, g, b, _] = CHANNELS[k].0.to_array();
                    Color32::from_rgb_additive(r, g, b)
                } else {
                    CHANNELS[k].0
                };
                for source in sources.clone() {
                    self.draw_rays(&traced, surface, *wavelength, ray_color, source, scan);
                }
            }
        }
    }
    fn draw_rays(
        &self,
        traced: &[Part],
        surface: &Surface,
        wavelength: f64,
        color: Color32,
        source: &Part,
        scan: &mut polarization::Scan,
    ) {
        let project = self.study.preview(&self.project, self.studying());
        let color = if !project.rgb {
            if source.light.spectral || self.glow {
                spectrum::wavelength_to_srgb(wavelength)
            } else {
                let [tr, tg, tb] = source.light.tint;
                Color32::from_rgb(
                    ((color.r() as u16 * tr as u16) / 255) as u8,
                    ((color.g() as u16 * tg as u16) / 255) as u8,
                    ((color.b() as u16 * tb as u16) / 255) as u8,
                )
            }
        } else {
            color
        };
        let single = source.emission == Emission::SingleRay;
        let photo = source.emission == Emission::Photo;
        let mut paint = |source: &Part, ray: trace::Ray, row: f64, sample: f64| {
            let mut path = trace::Path::launch(source, ray, row, wavelength);
            path.sample = sample;
            scan.trace(traced, path, wavelength, |a, b, power| {
                if self.glow {
                    return;
                }
                let (width, gain) = if single { (2., 0.75) } else { (1.2, 0.53) };
                let brightness = gain * (power.sqrt().min(1.) as f32).max(0.09);
                let (a, b) = (surface.map(a), surface.map(b));
                surface
                    .paint
                    .line_segment([a, b], (width, color.gamma_multiply(brightness)));
            });
        };
        if single {
            paint(source, source.launch(0.), 0., 0.5);
            return;
        }
        let count = project.count as i32;
        if source.emission == Emission::Point && source.half_angle >= 179.5 {
            let n = (2 * count + 1).max(3);
            for k in 0..n {
                let sample = k as f64 / n as f64;
                let theta = sample * std::f64::consts::TAU;
                let ray = trace::Ray {
                    p: source.pos,
                    d: source.axis() * theta.cos() + source.tangent() * theta.sin(),
                };
                paint(source, ray, theta, sample);
            }
            return;
        }
        let rows: &[f64] = match (photo, &self.preview.row) {
            (false, _) => &[0.],
            (true, Some(row)) => std::slice::from_ref(row),
            (true, None) => &[-0.9, 0., 0.9],
        };
        let channel = plate::RGB
            .iter()
            .position(|&nm| nm == wavelength)
            .filter(|_| project.rgb);
        for &row in rows {
            let source = self.capture.diagram_source(source.clone(), row, channel);
            let (lo, hi) = fan_slopes(&project.scene, &source, row);
            for i in -count..=count {
                let t = i as f64 / count as f64;
                let f = (t + 1.) * 0.5;
                let ray = if photo {
                    source.photo_ray(row, lo + (hi - lo) * f)
                } else {
                    source.launch(t)
                };
                paint(&source, ray, if photo { row } else { t }, f);
            }
        }
    }
    fn placement_pos(
        &self,
        ui: &Ui,
        s: &Surface,
        pointer: Pos2,
        kind: Kind,
        sys_focus: Option<(V, bool)>,
        nm: f64,
    ) -> (V, Option<snap::SnapGuide>, Option<String>) {
        let bypass = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
        let (snapped, guide, label) = snap::snap_new_part(
            s.unmap(pointer),
            kind,
            &self.project.scene,
            sys_focus,
            s.scale,
            nm,
            bypass,
        );
        (bounded(snapped), guide, label)
    }
    fn handle_placement(
        &mut self,
        ui: &Ui,
        r: &egui::Response,
        s: &Surface,
        sys_focus: Option<(V, bool)>,
        nm: f64,
    ) -> bool {
        let Some((kind, emission)) = self.picker.placement else {
            return false;
        };
        if r.secondary_clicked() {
            self.picker.placement = None;
            return true;
        }
        if r.clicked()
            && let Some(pointer) = r.interact_pointer_pos()
        {
            let (pos, _, _) = self.placement_pos(ui, s, pointer, kind, sys_focus, nm);
            self.place_kind(kind, emission, Some(pos));
            if !ui.input(|i| i.modifiers.shift) || self.project.scene.len() >= MAX_PARTS {
                self.picker.placement = None;
            }
        }
        true
    }
    fn draw_placement_ghost(
        &self,
        ui: &Ui,
        r: &egui::Response,
        s: &Surface,
        color: Color32,
        sys_focus: Option<(V, bool)>,
        nm: f64,
    ) {
        let Some((kind, emission)) = self.picker.placement else {
            return;
        };
        if r.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            if let Some(pointer) = r.hover_pos() {
                let (pos, guide, snap_label) =
                    self.placement_pos(ui, s, pointer, kind, sys_focus, nm);
                let mut ghost = Part::new(kind, 0.);
                if let Some(emission) = emission {
                    ghost.emission = emission;
                    if emission == Emission::Point {
                        ghost.half_angle = 45.;
                    }
                }
                ghost.pos = pos;
                s.draw_part(&ghost, color.gamma_multiply(0.65));
                if let Some(guide) = guide {
                    paint_snap_guide(ui, s, guide, snap_label.as_deref(), color, pointer);
                }
                s.pill(
                    ui,
                    pointer + vec2(12., -38.),
                    format!(
                        "Place {} ({:.0}, {:.0}) · Esc to cancel",
                        ghost.name(),
                        pos.x,
                        pos.y
                    ),
                    color,
                );
            }
        }
    }
    fn begin_drag(&mut self, r: &egui::Response, s: &Surface) -> Option<DragMode> {
        let p = r
            .ctx
            .input(|i| i.pointer.press_origin())
            .or_else(|| r.interact_pointer_pos())?;
        let at = s.unmap(p);
        let modifiers = r.ctx.input(|i| i.modifiers);
        if r.clicked() && (modifiers.ctrl || modifiers.command) {
            // Tracing a surface must never edit it, even on a double-click.
            return None;
        }
        if modifiers.alt && r.drag_started() {
            return Some(DragMode::Measure {
                start: at,
                current: at,
            });
        }
        if let Some(mode) = self.contour_handle_hit(s, p, r.double_clicked()) {
            return mode;
        }
        let scene = &mut self.project.scene;
        if r.double_clicked() {
            if let Some(i) = s.select(scene, p) {
                let part = &mut scene[i];
                part.angle = Part::new(part.kind, 0.).angle;
            } else {
                self.camera.fit(scene);
            }
            return None;
        }
        if let Some(grab) = scene
            .get(self.selected)
            .and_then(|part| s.handle_drag(part, p))
        {
            return Some(grab);
        }
        let Some(i) = s.select(scene, p) else {
            return r.drag_started().then_some(DragMode::Pan);
        };
        self.selected = i;
        self.inspector_tab = InspectorTab::Part;
        let part = &scene[i];
        Some(if modifiers.shift {
            s.start_rotation(part, p)
        } else {
            DragMode::Translate {
                offset: part.pos - at,
            }
        })
    }

    fn drag(
        &mut self,
        ui: &Ui,
        r: &egui::Response,
        s: &Surface,
        sys_focus: Option<(V, bool)>,
        nm: f64,
    ) {
        self.snap_hud = None;
        if r.dragged_by(egui::PointerButton::Middle) {
            self.camera.pan(ui, r, s.scale);
            return;
        }
        if r.drag_started_by(egui::PointerButton::Primary)
            || r.clicked_by(egui::PointerButton::Primary)
        {
            self.grab = self.begin_drag(r, s).filter(|_| r.drag_started());
        }
        if r.drag_stopped() {
            self.grab = None;
        }
        let Some(point) = r
            .interact_pointer_pos()
            .filter(|_| r.dragged_by(egui::PointerButton::Primary))
        else {
            return;
        };
        let free = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
        match &mut self.grab {
            Some(DragMode::Translate { offset }) => {
                let raw = bounded(s.unmap(point) + *offset);
                let (snapped, guide, label) = snap::snap_translation(
                    raw,
                    self.selected,
                    &self.project.scene,
                    sys_focus,
                    s.scale,
                    nm,
                    free,
                );
                self.project.move_component(self.selected, bounded(snapped));
                self.snap_hud = guide.zip(label);
            }
            Some(DragMode::Measure { current, .. }) => *current = s.unmap(point),
            Some(DragMode::Pan) | None => self.camera.pan(ui, r, s.scale),
            Some(mode) => {
                if let Some(part) = self.project.scene.get_mut(self.selected) {
                    mode.edit(part, s, point, free);
                }
            }
        }
    }

    fn draw_aperture_and_focal_handles(
        &self,
        part: &Part,
        ui: &Ui,
        r: &egui::Response,
        s: &Surface,
        color: Color32,
        tip: &mut Option<String>,
    ) {
        if let Some(grip) = s.aperture_handle(part) {
            let hovered = r.hover_pos().is_some_and(|p| p.distance(grip) <= 9.);
            let active = matches!(self.grab, Some(DragMode::Aperture));
            if hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
                *tip = Some(format!("Half height {:.1} mm · Drag to resize", part.half));
            } else if active {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            }
            let size = if hovered || active { 5. } else { 3.8 };
            s.paint.rect(
                Rect::from_center_size(grip, vec2(size * 2., size * 2.)),
                1.5,
                view::plot_bg(ui),
                Stroke::new(1.5, color),
                egui::StrokeKind::Inside,
            );
        }
        if let Some(grip) = s.focal_handle(part) {
            let hovered = r.hover_pos().is_some_and(|p| p.distance(grip) <= 10.);
            let active = matches!(self.grab, Some(DragMode::Focal));
            if hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                *tip = Some(format!(
                    "Focal length {}{} mm · Drag to adjust (Ctrl: free)",
                    if part.negative { "−" } else { "+" },
                    part.focal
                ));
            } else if active {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            s.paint.circle_stroke(
                grip,
                if hovered || active { 7.5 } else { 5.5 },
                Stroke::new(1.4, color),
            );
        }
    }
    fn contour_handle_hit(
        &mut self,
        s: &Surface,
        p: Pos2,
        double_clicked: bool,
    ) -> Option<Option<DragMode>> {
        let part = self.project.scene.get_mut(self.selected)?;
        if part.kind != GlassShape {
            return None;
        }
        let axis = part.axis();
        let tangent = part.tangent();
        let pos = part.pos;
        let to_world = |x: f64, y: f64| pos + axis * x + tangent * y;
        let super::custom_glass::CustomGlass::Contour { nodes } = part.custom_glass.as_mut()?
        else {
            return None;
        };
        for (i, node) in nodes.iter().enumerate() {
            if s.map(to_world(node.x, node.y)).distance(p) <= 9. {
                return Some(Some(DragMode::ContourVertex { vertex: i }));
            }
        }
        let n = nodes.len();
        for i in 0..n {
            let (a, b) = contour_edge(nodes, i);
            let mid = super::custom_glass::arc_midpoint(a, b, nodes[i].bulge);
            if s.map(to_world(mid.x, mid.y)).distance(p) <= 9. {
                if double_clicked {
                    nodes[i].bulge = 0.;
                    return Some(None);
                }
                return Some(Some(DragMode::ContourBulge { edge: i }));
            }
        }
        None
    }
    fn draw_contour_handles(
        &self,
        part: &Part,
        ui: &Ui,
        r: &egui::Response,
        s: &Surface,
        color: Color32,
        tip: &mut Option<String>,
    ) {
        if part.kind != GlassShape {
            return;
        }
        let Some(super::custom_glass::CustomGlass::Contour { nodes }) = &part.custom_glass else {
            return;
        };
        let n = nodes.len();
        for i in 0..n {
            let (a, b) = contour_edge(nodes, i);
            let mid = super::custom_glass::arc_midpoint(a, b, nodes[i].bulge);
            let gm = s.map(part.world(mid.x, mid.y));
            let mh = r.hover_pos().is_some_and(|p| p.distance(gm) <= 9.);
            if mh {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                *tip = Some(format!(
                    "Edge {} bulge {:.2} · Drag to curve, double-click to flatten",
                    i + 1,
                    nodes[i].bulge
                ));
            }
            let rad = if mh { 5.2 } else { 4. };
            let diamond = vec![
                gm + vec2(0., -rad),
                gm + vec2(rad, 0.),
                gm + vec2(0., rad),
                gm + vec2(-rad, 0.),
            ];
            s.paint.add(Shape::convex_polygon(
                diamond,
                view::plot_bg(ui),
                Stroke::new(1.3, color),
            ));

            let gv = s.map(part.world(nodes[i].x, nodes[i].y));
            let vh = r.hover_pos().is_some_and(|p| p.distance(gv) <= 9.);
            if vh {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                *tip = Some(format!(
                    "Vertex {} ({:.1}, {:.1}) mm · Drag to reshape",
                    i + 1,
                    nodes[i].x,
                    nodes[i].y
                ));
            }
            s.paint.circle(
                gv,
                if vh { 6. } else { 4.5 },
                view::plot_bg(ui),
                Stroke::new(1.5, color),
            );
        }
    }
    fn draw_measure_hud(&self, ui: &Ui, s: &Surface, color: Color32) {
        let Some(DragMode::Measure { start, current }) = self.grab else {
            return;
        };
        let a = s.map(start);
        let b = s.map(current);
        s.paint
            .extend(Shape::dashed_line(&[a, b], Stroke::new(1.8, color), 6., 4.));
        s.paint.circle_filled(a, 3.5, color);
        s.paint.circle_filled(b, 3.5, color);
        let d = current - start;
        let dist = d.norm();
        let angle = d.y.atan2(d.x).to_degrees();
        let text = format!(
            "{dist:.2} mm · Δx {:+.1} · Δy {:+.1} · {angle:.1}°",
            d.x, d.y
        );
        s.pill(ui, b + vec2(12., -16.), text, color);
    }
    fn component_context_menu(&mut self, r: &egui::Response, sys_focus: Option<(V, bool)>) {
        r.context_menu(|ui| {
            let Some(p) = self.project.scene.get(self.selected).cloned() else {
                ui.weak("No component selected");
                return;
            };
            ui.strong(format!("{} · {}", self.selected + 1, p.name()));
            ui.separator();
            if ui
                .add_enabled(
                    p.kind != Plate && self.project.scene.len() < MAX_PARTS,
                    egui::Button::new("Duplicate  (Ctrl+D)"),
                )
                .clicked()
            {
                self.insert(p.clone(), true);
                ui.close();
            }
            if ui
                .button(if p.muted {
                    "Enable  (M)"
                } else {
                    "Bypass / Mute  (M)"
                })
                .clicked()
            {
                self.project.scene[self.selected].muted = !p.muted;
                ui.close();
            }
            ui.separator();
            if ui.button("Align to optical axis (Y = 0)").clicked() {
                let target = V::new(p.pos.x, 0.);
                self.project.move_component(self.selected, target);
                ui.close();
            }
            let focus_target = sys_focus
                .filter(|(_, virt)| !virt)
                .map(|(pt, _)| pt)
                .filter(|pt| pt.abs().max() <= 10000.);
            if ui
                .add_enabled(
                    focus_target.is_some(),
                    egui::Button::new("Move to system focus"),
                )
                .clicked()
                && let Some(pt) = focus_target
            {
                self.project.move_component(self.selected, pt);
                ui.close();
            }
            ui.horizontal(|ui| {
                ui.weak("Tilt:");
                for deg in [0., 45., 90.] {
                    if ui.button(format!("{deg:.0}°")).clicked() {
                        self.project.scene[self.selected].angle = deg;
                        ui.close();
                    }
                }
            });
            if ui.button("Flip / invert").clicked() {
                let part = &mut self.project.scene[self.selected];
                if matches!(part.kind, Thin | Fresnel | Thick | Mirror | Slide)
                    || (part.kind == Source && part.emission == Emission::Photo)
                {
                    part.negative = !part.negative;
                } else {
                    part.angle = normalize_angle(part.angle + 180.);
                }
                ui.close();
            }
            ui.separator();
            if ui.button("Delete  (Del)").clicked() {
                self.remove();
                ui.close();
            }
        });
    }
    fn draw_rotation_handle(
        &self,
        ui: &Ui,
        r: &egui::Response,
        s: &Surface,
        color: Color32,
        tip_out: &mut Option<String>,
    ) {
        let Some(part) = self.project.scene.get(self.selected) else {
            return;
        };
        let tip = s.rotation_tip(part);
        let knob = s.rotation_handle(part);
        let hovered = r.hover_pos().is_some_and(|p| p.distance(knob) <= 10.);
        let active = matches!(self.grab, Some(DragMode::Rotate { .. }));
        if hovered && !active {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            *tip_out = Some(format!(
                "Tilt {:.1}° · Drag to rotate (Ctrl: free)",
                part.angle
            ));
        } else if active {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        let stem_color = color.gamma_multiply(if hovered || active { 0.9 } else { 0.5 });
        s.paint.line_segment([tip, knob], (1.2, stem_color));
        s.paint.circle(
            knob,
            if hovered || active { 6. } else { 4.8 },
            view::plot_bg(ui),
            Stroke::new(1.5, color),
        );
        // Inner rotate dot/arc hint
        s.paint.circle_filled(knob, 1.8, color);
    }
    fn draw_probe_readouts(&self, ui: &Ui, s: &Surface, nm: f64, color: Color32) {
        let probes: Vec<usize> = self
            .project
            .scene
            .iter()
            .enumerate()
            .filter_map(|(i, p)| (p.kind == Probe && !p.muted).then_some(i))
            .collect();
        if probes.is_empty() {
            return;
        }
        let traced = self.project.traced_scene();
        let probe_color = Color32::from_rgb(70, 215, 235);
        for i in probes {
            let p = &self.project.scene[i];
            let anchor = s.map(p.world(0., -p.half));
            if !s.rect.expand(40.).contains(anchor) {
                continue;
            }
            let text =
                match super::probe::measure(&traced, i, nm, self.project.rgb, self.project.count) {
                    Some(r) if r.hits > 0 => format!("W {:.1} mm · {:.0}%", r.width_mm, r.flux_pct),
                    _ => "No rays".to_owned(),
                };
            let knob = s.rotation_handle(p);
            let x = if knob.x + 170. <= s.rect.right() {
                knob.x + 15.
            } else {
                knob.x - 166.
            };
            s.pill(
                ui,
                egui::pos2(x, knob.y - 10.),
                text,
                if i == self.selected {
                    color
                } else {
                    probe_color
                },
            );
        }
    }
    fn draw_rotation_hud(&self, ui: &Ui, r: &egui::Response, s: &Surface, color: Color32) {
        if !matches!(self.grab, Some(DragMode::Rotate { .. })) {
            return;
        }
        let Some(part) = self.project.scene.get(self.selected) else {
            return;
        };
        let center = s.map(part.pos);
        let radius = 48.0_f32;
        let weak = ui.visuals().weak_text_color();
        // Faint protractor ring & 0-deg reference
        s.paint
            .circle_stroke(center, radius, Stroke::new(1., weak.gamma_multiply(0.45)));
        s.paint.line_segment(
            [
                center - vec2(radius + 8., 0.),
                center + vec2(radius + 8., 0.),
            ],
            (1., weak.gamma_multiply(0.45)),
        );
        for deg in (0..360).step_by(10) {
            let rad = (deg as f32).to_radians();
            let dir = vec2(rad.cos(), rad.sin());
            let inner = if deg % 90 == 0 {
                radius - 7.
            } else if deg % 45 == 0 {
                radius - 6.
            } else {
                radius - 3.5
            };
            s.paint.line_segment(
                [center + dir * inner, center + dir * radius],
                (1., weak.gamma_multiply(0.6)),
            );
        }
        let axis_rad = (part.angle as f32).to_radians();
        let axis_dir = vec2(axis_rad.cos(), axis_rad.sin());
        s.paint
            .line_segment([center, center + axis_dir * (radius + 6.)], (1.8, color));
        let bypass = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
        let mode = if bypass { "free" } else { "snap · Ctrl: free" };
        let label = format!("{:.1}°  ({mode})", part.angle);
        let pos = r
            .interact_pointer_pos()
            .unwrap_or(center + axis_dir * radius)
            + vec2(14., -16.);
        s.pill(ui, pos, label, color);
    }
    fn draw_focal_markers(&self, ui: &Ui, s: &Surface, nm: f64, color: Color32) {
        let weak = ui.visuals().weak_text_color();
        for (i, part) in self.project.scene.iter().enumerate() {
            if part.muted {
                continue;
            }
            let selected = i == self.selected;
            let ink = if selected {
                color.gamma_multiply(0.85)
            } else {
                weak.gamma_multiply(0.55)
            };
            for fp in snap::component_focals(part, nm) {
                let px = s.map(fp.pos);
                if !s.rect.expand(12.).contains(px) {
                    continue;
                }
                s.paint
                    .line_segment([px - vec2(4., 0.), px + vec2(4., 0.)], (1.2, ink));
                s.paint
                    .line_segment([px - vec2(0., 4.), px + vec2(0., 4.)], (1.2, ink));
                if (px - s.map(part.pos)).length() >= 18. {
                    s.paint.text(
                        px + vec2(0., -7.),
                        Align2::CENTER_BOTTOM,
                        if selected {
                            fp.label.to_owned()
                        } else {
                            format!("{}{}", i + 1, fp.label)
                        },
                        FontId::monospace(10.),
                        ink,
                    );
                }
            }
        }
    }
    fn draw_snap_hud(&self, ui: &Ui, r: &egui::Response, s: &Surface, color: Color32) {
        let Some((guide, label)) = &self.snap_hud else {
            return;
        };
        let pointer = r
            .interact_pointer_pos()
            .or_else(|| r.hover_pos())
            .unwrap_or_else(|| s.rect.center());
        paint_snap_guide(ui, s, *guide, Some(label.as_str()), color, pointer);
    }
    fn image(&mut self, ui: &mut Ui, s: &Surface, nm: f64) {
        // Continue beyond a detector only for the ideal focus readout.
        let optics: Vec<_> = self
            .project
            .traced_scene()
            .iter()
            .filter(|p| p.kind != Plate)
            .cloned()
            .collect();
        if optics.first().is_none_or(|p| p.kind != Source) {
            ui.weak("Choose a source to start tracing.");
            return;
        }
        if optics[0].emission == Emission::SingleRay {
            ui.weak("Single ray · Select a surface to compare outgoing light.");
            return;
        }
        let out = |t, lambda| {
            let input = optics[0].launch(t);
            // An untouched ray still intersects other rays at the source.
            // That is not a virtual image or a measure of aberration.
            trace(&optics, input, lambda).filter(|r| r.p != input.p)
        };
        let focus = |t: f64, lambda| crossing(out(-t, lambda)?, out(t, lambda)?);
        let Some((p, back)) = focus(0.01, nm) else {
            ui.strong("No focus · central rays parallel or blocked");
            return;
        };
        let ink = ui.visuals().text_color();
        if s.rect.contains(s.map(p)) {
            s.paint.circle_stroke(s.map(p), 7., (1.5, ink));
            if back {
                for t in [-0.2, 0.2] {
                    if let Some(ray) = out(t, nm) {
                        s.paint.extend(Shape::dashed_line(
                            &[s.map(p), s.map(ray.p)],
                            Stroke::new(1., ink),
                            4.,
                            5.,
                        ));
                    }
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            value(
                ui,
                if back { "Virtual image" } else { "Real image" },
                format!("({:.2}, {:.2}) mm", p.x, p.y),
            );
            if let Some((m, _)) = focus(1., nm) {
                ui.separator();
                value(ui, "Edge − center Δx", format!("{:+.3} mm", m.x - p.x));
            }
            if self.project.rgb
                && let (Some((r, _)), Some((b, _))) = (focus(0.01, 656.3), focus(0.01, 486.1))
            {
                ui.separator();
                value(ui, "Red − blue Δx", format!("{:+.3} mm", r.x - b.x));
            }
        });
        if optics[0].emission == Emission::Photo {
            self.focus_controls(ui, p, back);
        } else {
            ui.weak(
                "Central-ray intersection. Edge shift measures longitudinal aberration on axis.",
            );
        }
    }

    fn focus_controls(&mut self, ui: &mut Ui, focus: V, virtual_image: bool) {
        let Some(i) = self.project.scene.iter().position(|p| p.kind == Plate) else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            let plate = &self.project.scene[i];
            let offset = (plate.pos - focus).dot(&plate.axis());
            if !virtual_image {
                value(ui, "Plate offset", format!("{offset:+.2} mm"));
            }
            let reachable = !virtual_image && focus.abs().max() <= 10000.;
            if ui
                .add_enabled(reachable, egui::Button::new("Move plate to focus"))
                .clicked()
            {
                self.project.move_component(i, focus);
            }
            if self.project.imaging.active {
                ui.weak("3D pupil · Diagram shows the vertical section");
            } else {
                ui.weak("Each photo column follows the same vertical optics.");
            }
        });
    }
}

// For the diagram, distribute the sample rays over the first pupil. The
// exposure always samples the full cone, including light that misses the pupil.
fn part_tip(i: usize, p: &Part) -> String {
    let status = if p.muted { " · bypassed" } else { "" };
    let detail = match p.kind {
        Thin | Fresnel => format!(
            " · f = {}{} mm",
            if p.negative { "−" } else { "+" },
            p.focal
        ),
        Mirror | Thick if p.lens.is_none() => {
            if p.kind == Mirror && p.mirror_conic != 0. {
                format!(" · R = {:.1} mm · k = {:.2}", p.curv(), p.mirror_conic)
            } else {
                format!(" · R = {:.1} mm", p.curv())
            }
        }
        Prism => format!(" · apex {:.1}°", p.apex),
        Grating => format!(
            " · {:.0}/mm{}",
            p.grating_lines,
            if p.grating_reflective { " · refl" } else { "" }
        ),
        Diffuser => format!(" · ±{:.0}°", p.diffuser_spread),
        SlitMask => format!(" · {} slits", p.slit_count),
        Grin => format!(" · {} · Δn {:+.2}", p.profile_label(), p.grin_delta),
        _ => String::new(),
    };
    format!(
        "{} · {}{detail}{status}\n({:.1}, {:.1}) mm · Tilt {:.1}° · Ctrl-click to trace · Right-click for actions",
        i + 1,
        p.name(),
        p.pos.x,
        p.pos.y,
        p.angle
    )
}
fn fan_slopes(scene: &[Part], src: &Part, row: f64) -> (f64, f64) {
    let origin = src.world(0., row * src.half);
    let limit = src.photo_slope();
    let depth = |p: &Part| (p.pos - origin).dot(&src.axis());
    let pupil = scene
        .iter()
        .filter(|p| p.kind != Source && depth(p) > 0.)
        .min_by(|a, b| depth(a).total_cmp(&depth(b)));
    if let Some(p) = pupil {
        let edge = |sign: f64| {
            let v = p.world(0., sign * p.half * 0.99) - origin;
            v.dot(&src.tangent()) / v.dot(&src.axis()).max(1e-6)
        };
        let (a, b) = (edge(-1.), edge(1.));
        let (lo, hi) = (a.min(b).max(-limit), a.max(b).min(limit));
        if lo < hi {
            return (lo, hi);
        }
    }
    (-limit, limit)
}

#[derive(Clone)]
struct Surface {
    glow: Option<std::rc::Rc<glow::Glow>>,
    paint: Painter,
    rect: Rect,
    scale: f64,
    center: V,
}
impl Surface {
    fn new(ui: &Ui, rect: Rect, camera: &Camera) -> Self {
        let scale = (rect.width() as f64 / camera.span.x).min(rect.height() as f64 / camera.span.y)
            * camera.zoom;
        Self {
            glow: None,
            paint: ui.painter_at(rect),
            rect,
            scale,
            center: camera.center,
        }
    }
    // Coincident handles (e.g. an aperture beside a thin lens) stack
    // vertically. Use the same centers for hit testing as for drawing.
    fn handles(&self, scene: &[Part]) -> Vec<Pos2> {
        let mut points = Vec::<Pos2>::with_capacity(scene.len());
        for part in scene {
            let center = self.map(part.pos);
            let mut point = center;
            for offset in 1..=scene.len() {
                if points.iter().all(|p| p.distance_sq(point) >= 23. * 23.) {
                    break;
                }
                let sign = if offset % 2 == 0 { 1. } else { -1. };
                point.y = center.y + sign * offset.div_ceil(2) as f32 * 24.;
            }
            points.push(point);
        }
        points
    }
    fn select(&self, scene: &[Part], point: Pos2) -> Option<usize> {
        if let Some(i) = self
            .handles(scene)
            .iter()
            .position(|p| p.distance(point) <= 11.)
        {
            return Some(i);
        }
        let at = self.unmap(point);
        let distance = |p: &Part| {
            let v = at - p.pos;
            let y = v.dot(&p.tangent());
            let x = v.dot(&p.axis());
            if p.kind == GlassShape
                && let Some(shape) = &p.custom_glass
            {
                let (lo, hi) = shape.bounds();
                let dx = (lo.x - x).max(x - hi.x).max(0.);
                let dy = (lo.y - y).max(y - hi.y).max(0.);
                return dx.hypot(dy) * self.scale;
            }
            let edge = if p.kind == Source
                && matches!(p.emission, Emission::Point | Emission::SingleRay)
            {
                0.
            } else {
                p.half
            };
            x.abs().hypot((y.abs() - edge).max(0.)) * self.scale
        };
        scene
            .iter()
            .enumerate()
            .map(|(i, p)| (i, distance(p)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|(_, d)| *d < 16.)
            .map(|(i, _)| i)
    }
    fn glow_axes(&self, ui: &Ui) {
        let r = self.rect;
        let axis_y = self.map(V::zeros()).y;
        let axis_col = Color32::from_rgba_unmultiplied(120, 145, 175, 42);
        if r.y_range().contains(axis_y) {
            self.paint.hline(r.x_range(), axis_y, (1., axis_col));
        }
        let base = 10f64.powf((56. / self.scale).log10().floor());
        let step_mm = [1., 2., 5., 10.]
            .into_iter()
            .find(|n| n * base * self.scale >= 56.)
            .unwrap_or(10.)
            * base;
        let bar_px = (step_mm * self.scale) as f32;
        if bar_px >= 20. && bar_px <= r.width() * 0.4 {
            let p0 = egui::pos2(r.left() + 12., r.bottom() - 14.);
            let p1 = egui::pos2(p0.x + bar_px, p0.y);
            let ink = ui.visuals().weak_text_color().gamma_multiply(0.85);
            self.paint.line_segment([p0, p1], (1.5, ink));
            self.paint
                .line_segment([p0 - vec2(0., 3.), p0 + vec2(0., 3.)], (1.5, ink));
            self.paint
                .line_segment([p1 - vec2(0., 3.), p1 + vec2(0., 3.)], (1.5, ink));
            self.paint.text(
                egui::pos2(p0.x + bar_px * 0.5, p0.y - 4.),
                Align2::CENTER_BOTTOM,
                format!("{step_mm:.0} mm"),
                FontId::monospace(10.),
                ink,
            );
        }
    }

    fn grid(&self, ui: &Ui) {
        let r = self.rect;
        self.paint.rect_filled(r, 5., view::plot_bg(ui));
        let lo = self.unmap(r.min);
        let hi = self.unmap(r.max);
        let base = 10f64.powf((65. / self.scale).log10().floor());
        let step = [1., 2., 5., 10.]
            .into_iter()
            .find(|n| n * base * self.scale >= 65.)
            .unwrap_or(10.)
            * base;
        for dim in 0..2 {
            let mut v = (lo[dim] / step).ceil() * step;
            while v < hi[dim] {
                let point = self.map(V::repeat(v));
                let stroke = (
                    if v.abs() < step * 0.01 { 2. } else { 1. },
                    view::plot_grid(ui),
                );
                let label = if dim == 0 {
                    self.paint.vline(point.x, r.y_range(), stroke);
                    egui::pos2(point.x, r.bottom() - 4.)
                } else {
                    self.paint.hline(r.x_range(), point.y, stroke);
                    egui::pos2(r.left() + 6., point.y)
                };
                self.paint.text(
                    label,
                    if dim == 0 {
                        Align2::CENTER_BOTTOM
                    } else {
                        Align2::LEFT_CENTER
                    },
                    format!("{:.1}", v + 0.),
                    FontId::monospace(11.),
                    ui.visuals().weak_text_color(),
                );
                v += step;
            }
        }
    }
    fn map(&self, v: V) -> Pos2 {
        let delta = (v - self.center) * self.scale;
        self.rect.center() + vec2(delta.x as f32, delta.y as f32)
    }
    fn pill(&self, ui: &Ui, origin: Pos2, text: String, color: Color32) {
        let bounds = self.rect.shrink(3.);
        let galley = self.paint.layout(
            text,
            FontId::monospace(11.),
            color,
            (bounds.width() - 10.).max(1.),
        );
        let size = galley.size() + vec2(10., 6.);
        let pos = origin
            .max(bounds.min)
            .min((bounds.max - size).max(bounds.min));
        self.paint.rect(
            Rect::from_min_size(pos, size),
            4.,
            view::plot_bg(ui).gamma_multiply(0.94),
            Stroke::new(1., color.gamma_multiply(0.7)),
            egui::StrokeKind::Inside,
        );
        self.paint.galley(pos + vec2(5., 3.), galley, color);
    }
    fn rotation_tip(&self, p: &Part) -> Pos2 {
        let center = self.map(p.pos);
        if p.kind == Source && matches!(p.emission, Emission::Point | Emission::SingleRay) {
            center
        } else if p.kind == GlassShape
            && let Some(shape) = &p.custom_glass
        {
            let (lo, _) = shape.bounds();
            self.map(p.world(0., lo.y))
        } else {
            self.map(p.world(0., -p.half))
        }
    }
    fn start_rotation(&self, part: &Part, p: Pos2) -> DragMode {
        let d = self.unmap(p) - part.pos;
        let start_pointer_angle =
            (p.distance(self.map(part.pos)) >= 6.).then(|| d.y.atan2(d.x).to_degrees());
        DragMode::Rotate {
            start_pointer_angle,
            start_part_angle: part.angle,
        }
    }

    fn handle_drag(&self, part: &Part, p: Pos2) -> Option<DragMode> {
        if self.rotation_handle(part).distance(p) <= 10. {
            Some(self.start_rotation(part, p))
        } else if self
            .aperture_handle(part)
            .is_some_and(|g| g.distance(p) <= 9.)
        {
            Some(DragMode::Aperture)
        } else if self
            .focal_handle(part)
            .is_some_and(|g| g.distance(p) <= 10.)
        {
            Some(DragMode::Focal)
        } else {
            None
        }
    }

    fn rotation_handle(&self, p: &Part) -> Pos2 {
        let tip = self.rotation_tip(p);
        let up = self.map(p.world(0., -1.)) - self.map(p.pos);
        let dir = if up.length_sq() > 1e-6 {
            up.normalized()
        } else {
            vec2(0., -1.)
        };
        tip + dir * 22.
    }
    fn aperture_handle(&self, p: &Part) -> Option<Pos2> {
        if p.kind == GlassShape
            || (p.kind == Source && matches!(p.emission, Emission::Point | Emission::SingleRay))
        {
            return None;
        }
        Some(self.map(p.world(0., p.half)))
    }
    fn focal_handle(&self, p: &Part) -> Option<Pos2> {
        if p.kind != Thin {
            return None;
        }
        let f = p.signed_focal();
        Some(self.map(p.world(f, 0.)))
    }
    fn unmap(&self, p: Pos2) -> V {
        let d = p - self.rect.center();
        self.center + V::new(d.x as f64, d.y as f64) / self.scale
    }
    fn draw_filter(&self, p: &Part, stroke: Stroke) {
        let point = |x, y| self.map(p.world(x, y));
        let h = p.half;
        if p.kind == Filter && p.filter_grad {
            const STEPS: usize = 12;
            for k in 0..STEPS {
                let u0 = k as f64 / STEPS as f64;
                let u1 = (k + 1) as f64 / STEPS as f64;
                let um = 0.5 * (u0 + u1);
                let mix =
                    |a: u8, b: u8| (f64::from(a) * (1. - um) + f64::from(b) * um).round() as u8;
                let opacity =
                    (p.filter_density_a * (1. - um) + p.filter_density_b * um).clamp(0.15, 1.);
                let c = Color32::from_rgb(
                    mix(p.light.tint[0], p.filter_tint_b[0]),
                    mix(p.light.tint[1], p.filter_tint_b[1]),
                    mix(p.light.tint[2], p.filter_tint_b[2]),
                )
                .gamma_multiply(opacity as f32);
                let y0 = h * (2. * u0 - 1.);
                let y1 = h * (2. * u1 - 1.);
                self.paint
                    .line_segment([point(0., y0), point(0., y1)], (6., c));
            }
        } else {
            let tint = match p.kind {
                Filter => Color32::from_rgb(p.light.tint[0], p.light.tint[1], p.light.tint[2])
                    .gamma_multiply(p.filter_density_a.clamp(0.2, 1.) as f32),
                Slide => Color32::from_rgb(243, 174, 64),
                _ => Color32::from_rgb(180, 134, 245),
            };
            self.paint
                .line_segment([point(0., -h), point(0., h)], (6., tint));
        }
        for i in -4..=4 {
            let y = h * i as f64 / 4.;
            self.paint
                .line_segment([point(-0.03 * h, y), point(0.03 * h, y)], stroke);
        }
    }

    fn draw_part(&self, p: &Part, ink: Color32) {
        let point = |x, y| self.map(p.world(x, y));
        let stroke = Stroke::new(2., ink);
        let h = p.half;
        if let Some(plate) = p.crystal {
            let axis = plate.axis(p).xy() * (0.4 * p.thick.max(h).min(h * 2.));
            let ends = [self.map(p.pos - axis), self.map(p.pos + axis)];
            self.paint
                .add(Shape::dashed_line(&ends, Stroke::new(1.5, ink), 5., 3.));
        }
        let curve = |sign: f64| {
            (0..=48).map(move |i| {
                let y = sign * h * (i as f64 / 24. - 1.);
                let x = if p.kind == Mirror {
                    -p.sag(y)
                } else {
                    sign * (p.thick / 2. - p.sag(y))
                };
                point(x, y)
            })
        };
        let slab_corners = || {
            vec![
                point(-p.thick / 2., -h),
                point(p.thick / 2., -h),
                point(p.thick / 2., h),
                point(-p.thick / 2., h),
            ]
        };
        let shape = match p.kind {
            Slab => Shape::closed_line(slab_corners(), stroke),
            Grin => {
                self.paint.add(Shape::convex_polygon(
                    slab_corners(),
                    ink.gamma_multiply(0.06),
                    stroke,
                ));
                for k in -2..=2 {
                    let y = h * (k as f64 / 3.);
                    self.paint.line_segment(
                        [point(-p.thick / 2., y), point(p.thick / 2., y)],
                        (1.0, ink.gamma_multiply(0.28)),
                    );
                }
                return;
            }
            Filter | Slide | Retarder | Polarizer | Rotator | Depolarizer => {
                self.draw_filter(p, stroke);
                return;
            }
            Flat | CopyBeam | Splitter | PolarSplit | Dichroic => {
                let line = [point(0., -h), point(0., h)];
                self.paint
                    .line_segment(line, (4., ink.gamma_multiply(0.35)));
                if p.kind != Flat {
                    self.paint.extend(Shape::dashed_line(&line, stroke, 7., 5.));
                    return;
                }
                Shape::line_segment(line, stroke)
            }
            Thick if p.lens.is_some() => {
                let lens = p.lens.unwrap();
                let face = |i, sign: f64| {
                    (0..=64).filter_map(move |k| {
                        let y = h * sign * (k as f64 / 32. - 1.);
                        lens.section(p, i, y).map(|x| point(x, y))
                    })
                };
                for i in 1..lens.layers {
                    self.paint.add(Shape::line(
                        face(i, 1.).collect(),
                        Stroke::new(1.5, ink.gamma_multiply(0.75)),
                    ));
                }
                Shape::closed_line(face(0, 1.).chain(face(lens.layers, -1.)).collect(), stroke)
            }
            Thick => Shape::closed_line(curve(1.).chain(curve(-1.)).collect(), stroke),
            Fresnel => {
                let pts: Vec<Pos2> = p
                    .fresnel_outline()
                    .into_iter()
                    .map(|v| point(v.x, v.y))
                    .collect();
                if pts.len() >= 2 {
                    self.paint.add(Shape::closed_line(
                        pts.clone(),
                        Stroke::new(4.5, ink.gamma_multiply(0.14)),
                    ));
                    self.paint.add(Shape::closed_line(pts, stroke));
                }
                return;
            }
            Mirror => Shape::line(curve(1.).collect(), stroke),
            Retroreflector => {
                self.paint.add(Shape::line(
                    vec![point(0., -h), point(h, 0.), point(0., h)],
                    Stroke::new(2.4, ink),
                ));
                for k in 1..=3 {
                    let u = k as f64 / 4.;
                    let p1 = point(h * u, -h * (1. - u));
                    let p2 = point(h * u, h * (1. - u));
                    self.paint
                        .line_segment([p1, p1 + vec2(3., -3.)], (1.1, ink.gamma_multiply(0.55)));
                    self.paint
                        .line_segment([p2, p2 + vec2(3., 3.)], (1.1, ink.gamma_multiply(0.55)));
                }
                return;
            }
            Prism => Shape::convex_polygon(
                p.triangle().map(|v| self.map(v)).to_vec(),
                ink.gamma_multiply(0.08),
                stroke,
            ),
            GlassShape => {
                let Some(glass) = &p.custom_glass else { return };
                for outline in glass
                    .outlines()
                    .into_iter()
                    .filter(|points| points.len() >= 2)
                {
                    let pts: Vec<_> = outline.into_iter().map(|v| point(v.x, v.y)).collect();
                    self.paint.add(Shape::closed_line(
                        pts.clone(),
                        Stroke::new(5., ink.gamma_multiply(0.12)),
                    ));
                    self.paint.add(Shape::closed_line(pts, stroke));
                }
                return;
            }
            Stop => {
                for sign in [-1., 1.] {
                    self.paint.line_segment(
                        [point(0., sign * h), point(0., sign * 50000.)],
                        Stroke::new(5., ink),
                    );
                }
                return;
            }
            Blocker => {
                let pts = vec![
                    point(-1.6, -h),
                    point(1.6, -h),
                    point(1.6, h),
                    point(-1.6, h),
                ];
                self.paint
                    .add(Shape::convex_polygon(pts, ink.gamma_multiply(0.45), stroke));
                for k in -4..=4 {
                    let y = h * (k as f64 / 4.5);
                    self.paint.line_segment(
                        [point(-1.6, y - 0.04 * h), point(1.6, y + 0.04 * h)],
                        (1.2, ink),
                    );
                }
                return;
            }
            SlitMask => {
                self.paint
                    .line_segment([point(0., -h), point(0., h)], (1., ink.gamma_multiply(0.2)));
                let n = p.slit_count.clamp(1, 24) as usize;
                let cell = 2. * h / n as f64;
                let open_half = 0.5 * p.slit_duty.clamp(0.05, 0.95) * cell;
                let bar = Stroke::new(4., ink);
                for j in 0..n {
                    let y0 = -h + j as f64 * cell;
                    let y1 = y0 + cell;
                    let ym = 0.5 * (y0 + y1);
                    if p.slit_invert {
                        self.paint.line_segment(
                            [point(0., ym - open_half), point(0., ym + open_half)],
                            bar,
                        );
                    } else {
                        self.paint
                            .line_segment([point(0., y0), point(0., ym - open_half)], bar);
                        self.paint
                            .line_segment([point(0., ym + open_half), point(0., y1)], bar);
                    }
                }
                for sign in [-1., 1.] {
                    self.paint
                        .line_segment([point(-2., sign * h), point(2., sign * h)], (1.5, ink));
                }
                return;
            }
            Grating => {
                self.paint
                    .line_segment([point(0., -h), point(0., h)], (2.2, ink));
                let ticks = 12;
                for k in -ticks..=ticks {
                    let y = h * (k as f64 / ticks as f64);
                    let w = (0.045 * h).clamp(1.2, 4.);
                    self.paint
                        .line_segment([point(-w, y), point(w, y)], (1.2, ink));
                }
                if p.grating_reflective {
                    let back = (0.055 * h).clamp(1.8, 5.);
                    self.paint.line_segment(
                        [point(back, -h), point(back, h)],
                        (1.5, ink.gamma_multiply(0.65)),
                    );
                }
                return;
            }
            Diffuser => {
                self.paint.line_segment(
                    [point(0., -h), point(0., h)],
                    (5.5, ink.gamma_multiply(0.28)),
                );
                self.paint.extend(Shape::dashed_line(
                    &[point(0., -h), point(0., h)],
                    stroke,
                    3.,
                    3.,
                ));
                return;
            }
            Plate => {
                self.paint
                    .line_segment([point(0., -h), point(0., h)], Stroke::new(5., ink));
                for sign in [-1., 1.] {
                    self.paint
                        .line_segment([point(-2., sign * h), point(2., sign * h)], stroke);
                }
                return;
            }
            Probe => {
                let c = Color32::from_rgb(70, 215, 235);
                self.paint.extend(Shape::dashed_line(
                    &[point(0., -h), point(0., h)],
                    Stroke::new(2., c),
                    5.,
                    4.,
                ));
                for sign in [-1., 1.] {
                    self.paint
                        .line_segment([point(-3.5, sign * h), point(3.5, sign * h)], (1.6, ink));
                }
                return;
            }
            Source if p.emission == Emission::Point => Shape::circle_filled(point(0., 0.), 7., ink),
            Source if p.emission == Emission::SingleRay => {
                self.paint.circle_filled(point(0., 0.), 5., ink);
                self.paint
                    .line_segment([point(0., 0.), point(10., 0.)], stroke);
                return;
            }
            _ => Shape::line_segment([point(0., -h), point(0., h)], stroke),
        };
        if let Some(shader) = &self.glow
            && matches!(p.kind, Prism | Slab | Thick)
            && let Shape::Path(path) = &shape
        {
            shader.glass(&self.paint, &path.points, p.kind);
        } else {
            self.paint.add(shape);
        }
    }
}

fn paint_snap_guide(
    ui: &Ui,
    s: &Surface,
    guide: snap::SnapGuide,
    label: Option<&str>,
    color: Color32,
    pointer: Pos2,
) {
    match guide {
        snap::SnapGuide::Point(target) => {
            let p = s.map(target);
            s.paint.circle_stroke(p, 11., (1.8, color));
            s.paint.extend(Shape::dashed_line(
                &[
                    egui::pos2(p.x, s.rect.top()),
                    egui::pos2(p.x, s.rect.bottom()),
                ],
                Stroke::new(1., color.gamma_multiply(0.45)),
                5.,
                5.,
            ));
            s.paint.extend(Shape::dashed_line(
                &[
                    egui::pos2(s.rect.left(), p.y),
                    egui::pos2(s.rect.right(), p.y),
                ],
                Stroke::new(1., color.gamma_multiply(0.45)),
                5.,
                5.,
            ));
        }
        snap::SnapGuide::Axes { x, y } => {
            if let Some(wx) = x {
                let px = s.map(V::new(wx, 0.)).x;
                s.paint.extend(Shape::dashed_line(
                    &[
                        egui::pos2(px, s.rect.top()),
                        egui::pos2(px, s.rect.bottom()),
                    ],
                    Stroke::new(1.2, color.gamma_multiply(0.6)),
                    5.,
                    5.,
                ));
            }
            if let Some(wy) = y {
                let py = s.map(V::new(0., wy)).y;
                s.paint.extend(Shape::dashed_line(
                    &[
                        egui::pos2(s.rect.left(), py),
                        egui::pos2(s.rect.right(), py),
                    ],
                    Stroke::new(1.2, color.gamma_multiply(0.6)),
                    5.,
                    5.,
                ));
            }
        }
    }
    if let Some(text) = label {
        s.pill(
            ui,
            pointer + vec2(14., 16.),
            format!("Snap · {text}"),
            color,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lens_click_selects_part_and_study_drag_only_pans() {
        use egui::{Context, Event, Modifiers};
        let ctx = Context::default();
        let mut bench = Bench {
            selected: 0,
            inspector_tab: InspectorTab::Bench,
            ..Default::default()
        };
        bench.project.scene[1] = Part::new(Thick, 160.);
        bench.project.scene[1].angle = 3.;
        let mut point = Pos2::ZERO;
        let mut frame = |b: &mut Bench, events: Vec<Event>| {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1400., 920.))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                let area = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 490.));
                b.canvas(ui, 490., 550.);
                point = Surface::new(ui, area, &b.camera).map(b.project.scene[1].pos);
                b.inspector(ui);
            });
            out.textures_delta.clear();
            point
        };
        frame(&mut bench, vec![]);
        let lens = frame(&mut bench, vec![]);
        let button = |pos, pressed| primary_button(pos, pressed, Modifiers::NONE);
        frame(
            &mut bench,
            vec![Event::PointerMoved(lens), button(lens, true)],
        );
        frame(&mut bench, vec![button(lens, false)]);
        assert_eq!(bench.selected, 1);
        assert!(bench.inspector_tab == InspectorTab::Part);
        assert!(bench.grab.is_none() && bench.ray_inspector.target.is_none());
        frame(&mut bench, vec![Event::ModifiersChanged(Modifiers::CTRL)]);
        for pressed in [true, false] {
            frame(
                &mut bench,
                vec![primary_button(lens, pressed, Modifiers::CTRL)],
            );
        }
        frame(&mut bench, vec![Event::ModifiersChanged(Modifiers::NONE)]);
        assert_eq!(bench.project.scene[1].angle, 3.);
        assert!(bench.inspector_tab == InspectorTab::Trace);
        assert_eq!(bench.ray_inspector.target.and_then(|t| t.part), Some(1));
        bench.project.imaging.active = true;
        bench.page = imaging::Page::Optimize;
        bench.peek_bench = true;
        let project = bench.project.clone();
        let start = bench.camera.center.x;
        let end = lens + vec2(80., 0.);
        frame(&mut bench, vec![button(lens, true)]);
        frame(&mut bench, vec![Event::PointerMoved(end)]);
        frame(&mut bench, vec![button(end, false)]);
        assert!(bench.project == project);
        assert_ne!(start, bench.camera.center.x);
    }

    #[test]
    fn angle_snapping_uses_10_degree_steps_and_45_detents_unless_bypassed() {
        assert_eq!(snap_angle(14.0, false), (10., true));
        assert_eq!(snap_angle(16.0, false), (20., true));
        assert_eq!(snap_angle(44.0, false), (45., true));
        assert_eq!(snap_angle(-46.5, false), (-45., true));
        assert_eq!(snap_angle(134.0, false), (135., true));
        assert_eq!(snap_angle(-137.0, false), (-135., true));
        assert_eq!(snap_angle(359.0, false), (0., true));
        assert_eq!(snap_angle(-180.0, false), (180., true));
        assert_eq!(snap_angle(180.0, false), (180., true));

        let (free, snapped) = snap_angle(372.4, true);
        assert!(!snapped);
        assert!((free - 12.4).abs() < 1e-9);
    }

    #[test]
    fn rotated_lens_grips_follow_the_local_axes_and_flip_the_focal_sign() {
        let mut bench = Bench {
            selected: 1,
            ..Default::default()
        };
        let lens = &mut bench.project.scene[1];
        lens.angle = 30.;
        let start = lens.pos;
        let mut h = egui_kittest::Harness::builder()
            .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
            .with_size(vec2(940., 600.))
            .build_ui_state(
                |ui, (bench, points): &mut (Bench, [Pos2; 6])| {
                    let (r, response) =
                        ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
                    let surface = Surface {
                        glow: None,
                        paint: ui.painter_at(r),
                        rect: r,
                        scale: 3.,
                        center: bench.project.scene[1].pos,
                    };
                    bench.drag(ui, &response, &surface, None, 550.);
                    let p = &bench.project.scene[1];
                    *points = [
                        surface.aperture_handle(p).unwrap(),
                        surface.map(p.world(1.4, 14.83)),
                        surface.focal_handle(p).unwrap(),
                        surface.map(p.world(-58.9, -3.)),
                        surface.rotation_handle(p),
                        surface.map(p.world(10., 0.)),
                    ];
                },
                (bench, [Pos2::ZERO; 6]),
            );
        for grip in [0, 2, 4] {
            let positions = h.state().1;
            drag_between(&mut h, positions[grip], positions[grip + 1]);
            assert!(h.state().0.grab.is_none());
        }
        let p = &h.state().0.project.scene[1];
        assert_eq!(p.pos, start);
        assert_eq!(p.half, 15.);
        assert!(p.negative);
        assert_eq!(p.focal, 60.);
        assert_eq!(p.angle, 120.);
    }

    #[test]
    fn contour_midpoint_drag_and_bulge_recovery_agree() {
        let mut p = Part::new(GlassShape, 0.);
        p.custom_glass = Some(custom_glass::CustomGlass::d_lens());
        DragMode::ContourVertex { vertex: 0 }.reshape(&mut p, V::new(-14.6, -18.4), false);
        let target = V::new(-21.5, 6.25);
        DragMode::ContourBulge { edge: 0 }.reshape(&mut p, target, true);
        let Some(custom_glass::CustomGlass::Contour { nodes }) = p.custom_glass else {
            panic!("missing contour");
        };
        let (a, b) = contour_edge(&nodes, 0);
        assert_eq!(a, V::new(-15., -18.));
        assert!((nodes[0].bulge + 0.5).abs() < 1e-10);
        assert!((custom_glass::arc_midpoint(a, b, nodes[0].bulge) - target).norm() < 1e-10);
    }

    #[test]
    fn duplicate_offsets_along_x_and_muted_parts_bypass_full_field() {
        let mut bench = Bench::default();
        let original = bench.project.scene[1].clone();
        bench.insert(original.clone(), true);
        let dup = bench.project.scene.last().unwrap().clone();
        assert!(dup.pos.x > original.pos.x);
        assert_eq!(dup.pos.y, original.pos.y);

        // A bypassed mirror restores the sequential analysis path.
        let mut proj = Project::default();
        proj.scene.insert(1, Part::new(Mirror, 90.));
        assert!(!proj.imaging.sequential(&proj.scene));
        proj.scene[1].muted = true;
        assert!(proj.imaging.sequential(&proj.scene));
        let plate = proj.scene.iter().position(|p| p.kind == Plate).unwrap();
        proj.scene[plate].muted = true;
        assert_eq!(proj.check_image().unwrap_err().0, Some(plate));
    }
}
