use super::*;
use engine::noise::{COLORS, FILTERS, Noise};
use little_clip_core::engineering::analysis::{FilterChain, FilterKind};

pub(super) fn controls(ui: &mut Ui, s: &mut Noise) {
    ui.horizontal_wrapped(|ui| {
        ui.weak("Source");
        egui::ComboBox::from_id_salt("noise-color")
            .width(108.)
            .selected_text(COLORS[s.color])
            .show_ui(ui, |ui| {
                for (i, name) in COLORS.iter().enumerate() {
                    ui.selectable_value(&mut s.color, i, *name);
                }
            });
        ui.separator();
        for (i, (_, name)) in FILTERS.iter().enumerate() {
            ui.selectable_value(&mut s.mode, i, *name);
        }
    });
    ui.add_enabled_ui(s.mode != 0, |ui| {
        ui.horizontal_wrapped(|ui| {
            let center = FILTERS[s.mode].0 == Some(FilterKind::BandPass);
            ui.label(if center { "Center" } else { "Cutoff" });
            ui.spacing_mut().slider_width = (ui.available_width() * 0.42).clamp(130., 580.);
            value_slider(
                ui,
                "88888.8 Hz",
                egui::Slider::new(&mut s.hz, 20.0..=20000.)
                    .logarithmic(true)
                    .suffix(" Hz")
                    .max_decimals(1),
            );
            ui.separator();
            ui.label("Q");
            ui.spacing_mut().slider_width = (ui.available_width() - 120.).clamp(110., 310.);
            let r = value_slider(
                ui,
                "88.888",
                egui::Slider::new(&mut s.q, 0.1..=25.)
                    .logarithmic(true)
                    .max_decimals(3),
            )
            .on_hover_text("Higher Q narrows the band or adds resonance. Double-click to reset.");
            if r.enabled() && clip_ui::sliders::slider_double_clicked(ui, &r) {
                s.q = Noise::default().q;
            }
        });
    });
}

pub(super) fn preview(ui: &mut Ui, s: &mut Noise, rate: u32, samples: &[[f32; 2]], height: f32) {
    let peak = samples.iter().map(|v| v[0].abs()).fold(0., f32::max);
    let mut plots = |ui: &mut Ui| {
        let section = s.stage();
        let edges = section.and_then(|s| s.band_edges(rate as f64));
        ui.horizontal_wrapped(|ui| {
            ui.strong("Filter response");
            if let Some([a, b]) = edges {
                ui.weak(format!("−3 dB at {a:.0} and {b:.0} Hz"));
            } else if let Some(s) = section {
                ui.weak(format!("{:+.1} dB at cutoff", 20. * s.q.log10()));
            }
        });
        if let Ok(chain) = FilterChain::new(rate as f64, section.as_slice()) {
            plot(ui, s, &chain, height);
        }
    };
    let wave = |ui: &mut Ui| {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Source after filter");
            ui.weak(format!("Peak {:+.1} dBFS", db(peak)));
            if peak > 1. {
                ui.colored_label(ui.visuals().warn_fg_color, "Above full scale");
            }
        });
        waveform(ui, samples, height);
    };
    if ui.available_width() >= 775. {
        ui.columns(2, |cols| {
            plots(&mut cols[0]);
            wave(&mut cols[1]);
        });
    } else {
        plots(ui);
        wave(ui);
    }
}

fn plot(ui: &mut Ui, s: &mut Noise, chain: &FilterChain, height: f32) {
    let (r, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
    let p = ui.painter_at(r);
    p.rect_filled(r, 6., plot_bg(ui));
    let rect = Rect::from_min_max(r.min + vec2(42., 10.), r.max - vec2(21., 23.));
    let ink = ui.visuals().text_color();
    let grid = plot_grid(ui);
    let active = trace_color(ui, AQUA);
    let freq = |t: f32| 20. * 1000_f32.powf(t);
    let x = |hz: f32| egui::lerp(rect.x_range(), (hz / 20.).log10() / 3.);
    let y = |db: f32| egui::remap_clamp(db, -48.0..=30., rect.bottom()..=rect.top());
    let font = FontId::monospace(11.);
    for (hz, name) in [
        (20., "20"),
        (100., "100"),
        (500., "500"),
        (1000., "1k"),
        (5000., "5k"),
        (20000., "20k Hz"),
    ] {
        p.vline(x(hz), rect.y_range(), (1., grid));
        p.text(
            pos2(x(hz), r.bottom() - 12.),
            Align2::CENTER_CENTER,
            name,
            font.clone(),
            ink,
        );
    }
    for level in [-48, -24, 0, 24] {
        let y = y(level as f32);
        p.hline(rect.x_range(), y, (if level == 0 { 1.8 } else { 1. }, grid));
        p.text(
            pos2(rect.left() - 5., y),
            Align2::RIGHT_CENTER,
            format!("{level}"),
            font.clone(),
            ink,
        );
    }
    p.text(
        pos2(r.left() + 6., r.top() + 6.),
        Align2::LEFT_TOP,
        "dB",
        font,
        ink,
    );
    let gain = |hz: f32| db(chain.gain_at(hz as f64).unwrap_or(0.) as f32);
    let mut samples: Vec<_> = (0..=460).map(|i| freq(i as f32 / 460.)).collect();
    samples.insert(samples.partition_point(|&f| f < s.hz), s.hz);
    let line = samples
        .into_iter()
        .map(|hz| pos2(x(hz), y(gain(hz))))
        .collect();
    p.add(egui::Shape::line(line, (2., active)));
    if s.mode == 0 {
        return;
    }
    let pos = pos2(x(s.hz), y(gain(s.hz)));
    p.vline(pos.x, rect.y_range(), (1., ink));
    p.circle(pos, 4., active, (1.5, plot_bg(ui)));
    if let Some(pointer) = response.interact_pointer_pos() {
        s.hz = freq(egui::remap_clamp(pointer.x, rect.x_range(), 0.0..=1.)).clamp(20., 20000.);
    }
    response
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
        .on_hover_text("Drag to tune the filter");
}
