use crate::document::Document;
use crate::filter::{
    CascadeFilter, Complex, FilterEngine, FilterType, FirWindow, NonLinearPlacement,
    NonLinearityKind, StimulusType, compute_fir_coeffs, eval_fir_frequency_response, ladder_poles,
    ladder_rate, ladder_response, pole_to_fc_q_ext, svf_params,
};

use egui::{Color32, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2, epaint::Mesh, pos2, vec2};
use std::f64::consts::PI;

#[derive(Debug, Clone)]
pub struct FilterDesignerState {
    pub engine: FilterEngine,
    pub filter_type: FilterType,
    pub stimulus: StimulusType,
    pub pole_count: usize,
    pub allow_self_oscillation: bool,

    pub fc: f64,
    pub q: f64,
    pub sample_rate: f64,
    pub live_preview: bool,

    pub fir_taps: usize,
    pub fir_window: FirWindow,
    pub non_linearity: NonLinearityKind,
    pub non_linear_placement: NonLinearPlacement,
    pub drive: f64,
}

impl Default for FilterDesignerState {
    fn default() -> Self {
        Self {
            engine: FilterEngine::BiquadDirectForm2,
            filter_type: FilterType::Lowpass,
            stimulus: StimulusType::Step,
            pole_count: 2,
            allow_self_oscillation: false,

            fc: 0.10,
            q: 2.5,
            sample_rate: 48000.0,
            live_preview: true,

            fir_taps: 31,
            fir_window: FirWindow::Hamming,
            non_linearity: NonLinearityKind::Clean,
            non_linear_placement: NonLinearPlacement::FeedbackLoop,
            drive: 1.0,
        }
    }
}

/// Returns whether the live-linked document needs updating.
pub fn render_filter_designer(ui: &mut Ui, state: &mut FilterDesignerState) -> bool {
    let mut changed = false;
    let width = (ui.available_width() * 0.31).clamp(325., 450.);
    egui::Panel::left("filter_controls")
        .exact_size(width)
        .resizable(false)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .min_scrolled_height(0.)
                .show(ui, |ui| {
                    ui.spacing_mut().slider_width = (width - 218.).max(96.);
                    ui.strong("Design");
                    changed |= design_controls(ui, state);
                    ui.separator();
                    ui.strong("Tuning");
                    changed |= tuning_controls(ui, state);
                    ui.separator();
                    ui.strong("Simulation");
                    changed |= simulation_controls(ui, state);
                });
        });
    let cascade = if state.engine == FilterEngine::ChamberlinSvf {
        CascadeFilter::svf(
            state.pole_count,
            state.fc,
            state.q,
            state.allow_self_oscillation,
        )
    } else {
        CascadeFilter::new(
            state.filter_type,
            state.pole_count,
            state.fc,
            state.q,
            state.allow_self_oscillation,
        )
    };
    let poles = match state.engine {
        FilterEngine::WindowedSincFir => Vec::new(),
        FilterEngine::MoogLadder => ladder_poles(state.fc, state.q / 25., state.drive).to_vec(),
        _ => cascade.all_poles(),
    };
    let radius = poles
        .iter()
        .flat_map(|(a, b)| [a.mag(), b.mag()])
        .fold(0., f64::max);
    let ladder = state.engine == FilterEngine::MoogLadder;
    let title = if ladder {
        "Small-signal gain · includes drive at zero input"
    } else if state.non_linearity != NonLinearityKind::Clean {
        "Linear reference · excludes distortion and drive"
    } else {
        "Magnitude response"
    };
    ui.horizontal_wrapped(|ui| {
        ui.strong(title);
        ui.weak(format!("{} Hz sample rate", state.sample_rate));
    });
    let h = ui.available_height();
    let size = vec2(ui.available_width(), (h * 0.54).max(150.));
    let picked = render_bode_plot_canvas(ui, size, state, &cascade, state.fc, state.sample_rate);
    ui.add_space(4.);
    ui.horizontal_top(|ui| {
        let side = ui
            .available_height()
            .min(ui.available_width() * 0.46)
            .max(115.);
        changed |= render_zplane_canvas(ui, vec2(side, side), state, &cascade, &poles, radius);
        ui.vertical(|ui| {
            ui.strong(match state.engine {
                FilterEngine::BiquadDirectForm2 => "Poles × and zeros ○",
                FilterEngine::WindowedSincFir => "Delay poles",
                FilterEngine::ChamberlinSvf => "Lowpass poles",
                FilterEngine::MoogLadder => "Small-signal poles",
            });
            if !poles.is_empty() {
                let (label, color) = if radius < 1. - 1e-10 {
                    ("Stable", ui.visuals().text_color())
                } else if radius > 1. + 1e-10 {
                    ("Unstable", ui.visuals().error_fg_color)
                } else {
                    ("On unit circle", ui.visuals().warn_fg_color)
                };
                ui.colored_label(color, format!("{label}  ·  max |z| = {radius:.5}"));
            }
            coefficients(ui, state, &cascade);
            if ladder || state.non_linearity != NonLinearityKind::Clean {
                ui.weak("Inspect the driven output in Equations → Phase & spectrum.");
            }
        });
    });
    if let Some(fc) = picked {
        state.fc = fc.clamp(state.range().0, state.range().1);
        changed = true;
    }
    changed && state.live_preview
}

impl FilterDesignerState {
    fn range(&self) -> (f64, f64) {
        match self.engine {
            FilterEngine::MoogLadder => (0.01, 0.85 / (2. * PI)),
            FilterEngine::ChamberlinSvf => (0.01, 0.45),
            FilterEngine::BiquadDirectForm2 => (0.005, 0.49),
            FilterEngine::WindowedSincFir => (0.01, 0.49),
        }
    }
}

fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    options: &[T],
    name: impl Fn(T) -> &'static str,
) -> bool {
    let before = *value;
    ui.horizontal(|ui| {
        ui.add_sized([85., ui.spacing().interact_size.y], egui::Label::new(label));
        egui::ComboBox::from_id_salt(label)
            .width(ui.available_width() - 12.)
            .selected_text(name(*value))
            .show_ui(ui, |ui| {
                for &item in options {
                    ui.selectable_value(value, item, name(item));
                }
            });
    });
    before != *value
}

fn design_controls(ui: &mut Ui, s: &mut FilterDesignerState) -> bool {
    use FilterEngine::*;
    let mut changed = choice(
        ui,
        "Engine",
        &mut s.engine,
        &FilterEngine::ALL,
        |e| match e {
            BiquadDirectForm2 => "Biquad",
            ChamberlinSvf => "Chamberlin SVF",
            WindowedSincFir => "Windowed FIR",
            MoogLadder => "Transistor Ladder",
        },
    );
    if changed {
        s.fc = s.fc.clamp(s.range().0, s.range().1);
    }
    if matches!(s.engine, BiquadDirectForm2 | WindowedSincFir) {
        changed |= choice(
            ui,
            "Response",
            &mut s.filter_type,
            &FilterType::ALL,
            FilterType::short_name,
        );
    }
    match s.engine {
        WindowedSincFir => {
            changed |= choice(
                ui,
                "Window",
                &mut s.fir_window,
                &FirWindow::ALL,
                FirWindow::name,
            );
        }
        MoogLadder => {
            ui.weak("Four-stage lowpass · tanh feedback");
        }
        BiquadDirectForm2 | ChamberlinSvf => {
            let max = if s.engine == ChamberlinSvf { 4 } else { 8 };
            s.pole_count = s.pole_count.min(max);
            ui.horizontal(|ui| {
                ui.label("Poles");
                for n in (2..=max).step_by(2) {
                    changed |= ui
                        .selectable_value(&mut s.pole_count, n, n.to_string())
                        .changed();
                }
            });
            changed |= ui
                .checkbox(&mut s.allow_self_oscillation, "Allow negative damping")
                .changed();
        }
    }
    changed
}

fn tuning_slider(ui: &mut Ui, name: &str, slider: egui::Slider<'_>) -> bool {
    ui.horizontal(|ui| {
        ui.allocate_ui(egui::vec2(89., ui.spacing().interact_size.y), |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(name);
        });
        ui.add(slider).changed()
    })
    .inner
}
fn tuning_controls(ui: &mut Ui, s: &mut FilterDesignerState) -> bool {
    let (lo, hi) = s.range();
    let mut hz = s.fc * s.sample_rate;
    let mut changed = tuning_slider(
        ui,
        "Cutoff",
        egui::Slider::new(&mut hz, lo * s.sample_rate..=hi * s.sample_rate)
            .suffix(" Hz")
            .max_decimals(0)
            .logarithmic(true),
    );
    if changed {
        s.fc = hz / s.sample_rate;
    }
    match s.engine {
        FilterEngine::WindowedSincFir => {
            let mut taps = s.fir_taps;
            if tuning_slider(ui, "Taps", egui::Slider::new(&mut taps, 7..=63)) {
                s.fir_taps = taps | 1;
                changed = true;
            }
        }
        FilterEngine::MoogLadder => {
            let mut r = (s.q / 25.).clamp(0., 1.25);
            changed |= tuning_slider(ui, "Feedback", egui::Slider::new(&mut r, 0.0..=1.25));
            s.q = r * 25.;
        }
        _ => {
            let max = if s.allow_self_oscillation { 60. } else { 25. };
            s.q = s.q.clamp(0.2, max);
            changed |= tuning_slider(
                ui,
                "Q",
                egui::Slider::new(&mut s.q, 0.2..=max).logarithmic(true),
            );
        }
    }
    changed
}

fn simulation_controls(ui: &mut Ui, s: &mut FilterDesignerState) -> bool {
    use NonLinearPlacement::*;
    let mut changed = choice(
        ui,
        "Input",
        &mut s.stimulus,
        &StimulusType::ALL,
        StimulusType::short_name,
    );
    let ladder = s.engine == FilterEngine::MoogLadder;
    if !ladder {
        changed |= choice(
            ui,
            "Distortion",
            &mut s.non_linearity,
            &NonLinearityKind::ALL,
            NonLinearityKind::name,
        );
    }
    if ladder || s.non_linearity != NonLinearityKind::Clean {
        if !ladder && s.engine != FilterEngine::WindowedSincFir {
            let options: &[_] = if s.pole_count > 2 && s.engine == FilterEngine::BiquadDirectForm2 {
                &[FeedbackLoop, BetweenStages, Output]
            } else {
                &[FeedbackLoop, Output]
            };
            if !options.contains(&s.non_linear_placement) {
                s.non_linear_placement = Output;
            }
            changed |= choice(
                ui,
                "Placement",
                &mut s.non_linear_placement,
                options,
                |p| match p {
                    FeedbackLoop => "Feedback",
                    BetweenStages => "Between stages",
                    Output if s.engine == FilterEngine::ChamberlinSvf => "State updates",
                    Output => "Final stage",
                },
            );
        }
        let max = if ladder { 4. } else { 5. };
        s.drive = s.drive.clamp(0.2, max);
        changed |= tuning_slider(ui, "Drive", egui::Slider::new(&mut s.drive, 0.2..=max));
    }
    changed |= ui
        .checkbox(&mut s.live_preview, "Live link to equations")
        .changed();
    changed
}

fn coefficients(ui: &mut Ui, s: &FilterDesignerState, cascade: &CascadeFilter) {
    match s.engine {
        FilterEngine::WindowedSincFir => {
            ui.label(format!(
                "{} taps · {} samples of delay",
                s.fir_taps,
                s.fir_taps / 2
            ));
        }
        FilterEngine::MoogLadder => {
            ui.monospace(format!(
                "f = {:.4}   r = {:.4}",
                ladder_rate(s.fc),
                s.q / 25.
            ));
        }
        FilterEngine::ChamberlinSvf => {
            let (f, d) = svf_params(s.fc, s.q, s.allow_self_oscillation);
            ui.monospace(format!("f = {f:.4}   damping = {d:.4}"));
            ui.weak("Response shown for lp. Equations also output bp and hp.");
        }
        FilterEngine::BiquadDirectForm2 => {
            for c in &cascade.stages {
                ui.monospace(format!(
                    "b  {:+.5}  {:+.5}  {:+.5}\na  {:+.5}  {:+.5}",
                    c.b0, c.b1, c.b2, c.a1, c.a2
                ));
            }
        }
    }
}

pub fn apply_filter_to_document(state: &FilterDesignerState, doc: &mut Document) {
    let new_doc_state = match state.engine {
        FilterEngine::BiquadDirectForm2 => crate::filter::create_cascade_biquad_doc_ext(
            state.filter_type,
            state.pole_count,
            state.fc,
            state.q,
            state.stimulus,
            state.allow_self_oscillation,
            state.non_linearity,
            state.drive,
            state.non_linear_placement,
        ),
        FilterEngine::ChamberlinSvf => crate::filter::create_cascade_svf_doc_ext(
            state.pole_count,
            state.fc,
            state.q,
            state.stimulus,
            state.allow_self_oscillation,
            state.non_linearity,
            state.drive,
            state.non_linear_placement,
        ),
        FilterEngine::WindowedSincFir => crate::filter::create_fir_filter_doc(
            state.filter_type,
            state.fir_taps,
            state.fc,
            state.fir_window,
            state.stimulus,
            state.non_linearity,
            state.drive,
        ),
        FilterEngine::MoogLadder => crate::filter::create_moog_ladder_doc(
            state.fc,
            (state.q / 25.0).clamp(0.0, 1.25),
            state.drive,
            state.stimulus,
        ),
    };

    doc.state.equations = new_doc_state.equations;
    doc.state.initial_conditions = new_doc_state.initial_conditions;
    doc.state.parameters = new_doc_state.parameters;
    doc.state.selection = None;
    doc.state.search_query.clear();
    doc.state.sweep_config = new_doc_state.sweep_config;
    let sweep = &mut doc.state.sweep_config;
    if let Some(p) = doc
        .state
        .parameters
        .iter()
        .find(|p| p.name == sweep.parameter_name)
    {
        sweep.min_val = sweep.min_val.min(p.value);
        sweep.max_val = sweep.max_val.max(p.value);
    }
}

fn filter_canvas(ui: &mut Ui, size: Vec2) -> (egui::Response, egui::Painter) {
    let (response, painter) = ui.allocate_painter(size, Sense::click_and_drag());
    let rect = response.rect;

    // Background
    painter.rect_filled(rect, 4.0, Color32::from_rgb(16, 20, 28));

    (response, painter)
}

fn render_zplane_canvas(
    ui: &mut Ui,
    size: Vec2,
    state: &mut FilterDesignerState,
    cascade: &CascadeFilter,
    all_poles: &[(Complex, Complex)],
    radius: f64,
) -> bool {
    let (response, painter) = filter_canvas(ui, size);
    let rect = response.rect;
    // Coordinate mapping: center is at rect center, unit circle radius is r_pixels
    let center = rect.center();
    let max_radius_scale = 0.40 / radius.max(1.) as f32;
    let r_pixels = (rect.width().min(rect.height()) * max_radius_scale).max(35.0);

    let to_screen = |z: Complex| -> Pos2 {
        pos2(
            center.x + (z.re as f32) * r_pixels,
            center.y - (z.im as f32) * r_pixels,
        )
    };

    let from_screen = |pos: Pos2| -> Complex {
        Complex::new(
            ((pos.x - center.x) / r_pixels) as f64,
            ((center.y - pos.y) / r_pixels) as f64,
        )
    };

    // If self-oscillation is allowed, render outer unstable boundary zone
    if state.allow_self_oscillation {
        painter.circle_filled(
            center,
            r_pixels * 1.25,
            Color32::from_rgba_unmultiplied(70, 20, 30, 40),
        );
        painter.circle_stroke(
            center,
            r_pixels * 1.25,
            Stroke::new(1.0_f32, Color32::from_rgb(120, 45, 55)),
        );
    }

    // Shaded stable unit disc (|z| < 1)
    painter.circle_filled(
        center,
        r_pixels,
        Color32::from_rgba_unmultiplied(20, 50, 75, 50),
    );

    // Axes
    painter.line_segment(
        [
            pos2(rect.left() + 8.0, center.y),
            pos2(rect.right() - 8.0, center.y),
        ],
        Stroke::new(1.0_f32, Color32::from_rgb(50, 60, 80)),
    );
    painter.line_segment(
        [
            pos2(center.x, rect.top() + 8.0),
            pos2(center.x, rect.bottom() - 8.0),
        ],
        Stroke::new(1.0_f32, Color32::from_rgb(50, 60, 80)),
    );

    // Unit circle boundary (|z| = 1)
    let unit_circle_stroke = if state.allow_self_oscillation {
        Stroke::new(2.0_f32, Color32::from_rgb(255, 170, 70))
    } else {
        Stroke::new(1.5_f32, Color32::from_rgb(60, 140, 200))
    };
    painter.circle_stroke(center, r_pixels, unit_circle_stroke);

    // Half circle (|z| = 0.5)
    painter.circle_stroke(
        center,
        r_pixels * 0.5,
        Stroke::new(1.0_f32, Color32::from_rgb(35, 45, 60)),
    );

    // Axis coordinate labels
    let font_id = FontId::monospace(9.0);
    painter.text(
        pos2(center.x + r_pixels + 3.0, center.y + 2.0),
        egui::Align2::LEFT_TOP,
        "1",
        font_id.clone(),
        Color32::from_rgb(120, 140, 170),
    );
    painter.text(
        pos2(center.x - r_pixels - 3.0, center.y + 2.0),
        egui::Align2::RIGHT_TOP,
        "-1",
        font_id.clone(),
        Color32::from_rgb(120, 140, 170),
    );
    painter.text(
        pos2(center.x + 3.0, center.y - r_pixels - 2.0),
        egui::Align2::LEFT_BOTTOM,
        "j",
        font_id.clone(),
        Color32::from_rgb(120, 140, 170),
    );
    painter.text(
        pos2(center.x + 3.0, center.y + r_pixels + 2.0),
        egui::Align2::LEFT_TOP,
        "-j",
        font_id.clone(),
        Color32::from_rgb(120, 140, 170),
    );

    if state.allow_self_oscillation {
        painter.text(
            pos2(center.x, rect.top() + 6.0),
            egui::Align2::CENTER_TOP,
            "OSCILLATION ZONE (|z| >= 1.0)",
            FontId::monospace(8.0),
            Color32::from_rgb(255, 140, 90),
        );
    }

    // Draw Zeros as 'O' cyan circles (for IIR cascade)
    if state.engine == FilterEngine::BiquadDirectForm2 {
        let zero_color = Color32::from_rgb(70, 220, 240);
        for (z1, z2) in cascade.all_zeros() {
            for z in [z1, z2] {
                if z != Complex::ZERO {
                    let p = to_screen(z);
                    painter.circle_stroke(p, 5.0, Stroke::new(2.0_f32, zero_color));
                }
            }
        }
    }

    // Helper to draw pole 'X' mark with optional glowing halo for unstable poles
    let draw_x = |painter: &egui::Painter, pos: Pos2, color: Color32, is_unstable: bool| {
        if is_unstable {
            painter.circle_stroke(
                pos,
                9.0,
                Stroke::new(1.5_f32, Color32::from_rgb(255, 70, 70)),
            );
        }
        let d = 5.0;
        painter.line_segment(
            [pos2(pos.x - d, pos.y - d), pos2(pos.x + d, pos.y + d)],
            Stroke::new(2.5_f32, color),
        );
        painter.line_segment(
            [pos2(pos.x - d, pos.y + d), pos2(pos.x + d, pos.y - d)],
            Stroke::new(2.5_f32, color),
        );
    };

    let mut pole_screen_positions = Vec::new();

    if state.engine == FilterEngine::WindowedSincFir {
        let center_s = to_screen(Complex::ZERO);
        draw_x(&painter, center_s, Color32::from_rgb(140, 200, 255), false);
        painter.text(
            pos2(center_s.x + 8.0, center_s.y - 8.0),
            egui::Align2::LEFT_BOTTOM,
            format!("{} poles at origin", state.fir_taps.saturating_sub(1)),
            FontId::monospace(9.0),
            Color32::from_rgb(160, 200, 240),
        );
    }

    for (stage_idx, (p1, p2)) in all_poles.iter().enumerate() {
        let is_resonant = stage_idx == all_poles.len().saturating_sub(1);
        let is_unstable = p1.mag().max(p2.mag()) >= 1.0;
        let color = if is_unstable {
            Color32::from_rgb(255, 60, 60)
        } else if is_resonant {
            Color32::from_rgb(255, 110, 110)
        } else {
            Color32::from_rgb(220, 140, 140)
        };

        let p1_s = to_screen(*p1);
        let p2_s = to_screen(*p2);
        draw_x(&painter, p1_s, color, is_unstable);
        draw_x(&painter, p2_s, color, is_unstable);
        pole_screen_positions.push((p1_s, *p1, stage_idx));
        pole_screen_positions.push((p2_s, *p2, stage_idx));
    }

    // Direct manipulation interaction
    let mut param_changed = false;
    let pointer_pos = response.hover_pos().or(response.interact_pointer_pos());
    let draggable = state.engine == FilterEngine::BiquadDirectForm2;

    if draggable && response.dragged() {
        if let Some(pos) = pointer_pos {
            let z = from_screen(pos);
            (state.fc, state.q) = pole_to_fc_q_ext(z.re, z.im, state.allow_self_oscillation);
            param_changed = true;
        }
    }

    // Tooltip display on hover
    if let Some(pos) = pointer_pos {
        for (sp, p, stage_idx) in &pole_screen_positions {
            if pos.distance(*sp) < 16.0 {
                let mag = p.mag();
                let action = if draggable {
                    "\nDrag to retune the last stage"
                } else {
                    ""
                };
                response.on_hover_text(format!(
                    "Stage {} · {:.4} {:+.4}j\n|z| = {:.5}{action}",
                    stage_idx + 1,
                    p.re,
                    p.im,
                    mag
                ));
                break;
            }
        }
    }

    param_changed
}

// A response curve can have multiple peaks. Join neighboring samples to
// the baseline so the translucent fill covers each frequency interval once.
fn response_fill(points: &[Pos2], baseline: f32) -> Mesh {
    let color = Color32::from_rgba_unmultiplied(40, 120, 200, 35);
    let mut mesh = Mesh::default();
    mesh.reserve_vertices(2 * points.len());
    mesh.reserve_triangles(2 * points.len().saturating_sub(1));
    for &point in points {
        let top = mesh.vertices.len() as u32;
        mesh.colored_vertex(point, color);
        mesh.colored_vertex(pos2(point.x, baseline), color);
        if top > 0 {
            mesh.add_triangle(top - 2, top, top - 1);
            mesh.add_triangle(top - 1, top, top + 1);
        }
    }
    mesh
}

fn bode_grid(
    painter: &egui::Painter,
    plot_rect: Rect,
    sample_rate: f64,
    db_to_y: impl Fn(f64) -> f32,
    norm_f_to_x: impl Fn(f64) -> f32,
) {
    // Horizontal dB grid lines
    let font_id = FontId::monospace(12.);
    for db in [-80.0, -60.0, -40.0, -20.0, -3.0, 0.0, 12.0] {
        let y = db_to_y(db);
        let stroke = if db == 0.0 {
            Stroke::new(1.2_f32, Color32::from_rgb(90, 110, 140))
        } else if db == -3.0 {
            Stroke::new(1.0_f32, Color32::from_rgb(160, 120, 50))
        } else {
            Stroke::new(0.8_f32, Color32::from_rgb(32, 40, 55))
        };

        painter.line_segment(
            [pos2(plot_rect.left(), y), pos2(plot_rect.right(), y)],
            stroke,
        );

        if db == -3.0 {
            continue;
        }
        painter.text(
            pos2(plot_rect.left() - 4.0, y),
            egui::Align2::RIGHT_CENTER,
            format!("{:>3.0} dB", db),
            font_id.clone(),
            Color32::from_rgb(110, 130, 160),
        );
    }

    // Vertical Frequency grid lines
    for f in [0.1, 0.2, 0.3, 0.4] {
        let x = norm_f_to_x(f);
        painter.line_segment(
            [pos2(x, plot_rect.top()), pos2(x, plot_rect.bottom())],
            Stroke::new(0.8_f32, Color32::from_rgb(32, 40, 55)),
        );

        let khz = (f * sample_rate) / 1000.0;
        painter.text(
            pos2(x, plot_rect.bottom() + 4.0),
            egui::Align2::CENTER_TOP,
            format!("{:.1}k", khz),
            font_id.clone(),
            Color32::from_rgb(110, 130, 160),
        );
    }
}

fn render_bode_plot_canvas(
    ui: &mut Ui,
    size: Vec2,
    state: &FilterDesignerState,
    cascade: &CascadeFilter,
    fc: f64,
    sample_rate: f64,
) -> Option<f64> {
    let (response, painter) = filter_canvas(ui, size);
    let rect = response.rect;
    let plot_rect = rect
        - egui::Margin {
            left: 62,
            right: 16,
            top: 16,
            bottom: 22,
        };
    let min_db = -80.0_f64;
    let max_db = 24.0_f64;

    let db_to_y = |db: f64| -> f32 {
        let t = ((db - min_db) / (max_db - min_db)).clamp(0.0, 1.0) as f32;
        plot_rect.bottom() - t * plot_rect.height()
    };

    let norm_f_to_x = |f: f64| -> f32 {
        let t = (f / 0.50).clamp(0.0, 1.0) as f32;
        plot_rect.left() + t * plot_rect.width()
    };

    bode_grid(&painter, plot_rect, sample_rate, db_to_y, norm_f_to_x);
    let fir_coeffs = if state.engine == FilterEngine::WindowedSincFir {
        compute_fir_coeffs(
            state.filter_type,
            state.fir_taps,
            state.fc,
            state.fir_window,
        )
    } else {
        Vec::new()
    };

    let eval_resp = |omega: f64| -> (f64, f64) {
        match state.engine {
            FilterEngine::WindowedSincFir => eval_fir_frequency_response(&fir_coeffs, omega),
            FilterEngine::MoogLadder => {
                let r = (state.q / 25.0).clamp(0.0, 1.25);
                ladder_response(state.fc, r, state.drive, omega)
            }
            _ => cascade.eval_frequency_response(omega),
        }
    };

    // Evaluate magnitude response across frequency spectrum
    let num_points = (plot_rect.width() as usize).clamp(512, 4096);
    let mut curve_points: Vec<Pos2> = Vec::with_capacity(num_points);

    for i in 0..num_points {
        let f_norm = (i as f64 / (num_points - 1) as f64) * 0.50;
        let omega = 2.0 * PI * f_norm;
        let (mag_db, _) = eval_resp(omega);

        let x = norm_f_to_x(f_norm);
        let y = db_to_y(mag_db);
        let pt = pos2(x, y);

        if curve_points
            .last()
            .is_some_and(|prev| prev.x < norm_f_to_x(fc))
            && f_norm >= fc
        {
            curve_points.push(pos2(norm_f_to_x(fc), db_to_y(eval_resp(2. * PI * fc).0)));
        }
        curve_points.push(pt);
    }

    painter.add(response_fill(&curve_points, plot_rect.bottom()));

    // Response Curve line
    for window in curve_points.windows(2) {
        painter.line_segment(
            [window[0], window[1]],
            Stroke::new(1.8_f32, Color32::from_rgb(90, 200, 255)),
        );
    }

    // Cutoff frequency indicator marker
    let fc_x = norm_f_to_x(fc);
    let (fc_db, _) = eval_resp(2.0 * PI * fc);
    let fc_y = db_to_y(fc_db);

    painter.line_segment(
        [pos2(fc_x, plot_rect.top()), pos2(fc_x, plot_rect.bottom())],
        Stroke::new(1.0_f32, Color32::from_rgb(255, 180, 60)),
    );

    painter.circle_filled(pos2(fc_x, fc_y), 4.0, Color32::from_rgb(255, 180, 60));

    // Interactive Hover read-out
    if let Some(pos) = response.hover_pos() {
        if plot_rect.contains(pos) {
            let t = ((pos.x - plot_rect.left()) / plot_rect.width()).clamp(0.0, 1.0) as f64;
            let hover_f = t * 0.50;
            let (hover_db, _) = eval_resp(2.0 * PI * hover_f);
            let hover_y = db_to_y(hover_db);

            // Crosshair
            painter.line_segment(
                [
                    pos2(pos.x, plot_rect.top()),
                    pos2(pos.x, plot_rect.bottom()),
                ],
                Stroke::new(0.8_f32, Color32::from_rgb(200, 210, 240)),
            );
            painter.circle_filled(pos2(pos.x, hover_y), 3.5, Color32::from_rgb(255, 255, 255));

            let desc = match state.engine {
                FilterEngine::WindowedSincFir => format!("{} Taps FIR", state.fir_taps),
                FilterEngine::MoogLadder => "4-Pole Transistor Ladder".to_string(),
                _ => format!("{} Poles", cascade.pole_count),
            };

            response.clone().on_hover_text(format!(
                "Click or drag to set cutoff\nFreq: {:.4} ({:.1} Hz)\nGain: {:+.2} dB ({})",
                hover_f,
                hover_f * sample_rate,
                hover_db,
                desc
            ));
        }
    }
    response
        .interact_pointer_pos()
        .filter(|_| response.clicked() || response.dragged())
        .map(|p| 0.5 * ((p.x - plot_rect.left()) / plot_rect.width()) as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_fill_follows_the_valley_between_peaks_without_overlap() {
        let curve = [pos2(0., 1.), pos2(1., 4.), pos2(2., 0.), pos2(3., 5.)];
        let mesh = response_fill(&curve, 5.);
        let mut area = [0.; 3];
        for triangle in mesh.indices.chunks_exact(3) {
            let [a, b, c] = [0, 1, 2].map(|i| mesh.vertices[triangle[i] as usize].pos);
            let left = a.x.min(b.x).min(c.x);
            assert_eq!(a.x.max(b.x).max(c.x), left + 1.);
            area[left as usize] +=
                ((b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y)).abs() * 0.5;
        }
        assert_eq!(area, [2.5, 3., 2.5]);
    }
}
